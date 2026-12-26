// UpdateChecker's state and its flows, as a gpui global the Settings pane, the tray and
// the app read. Everything that waits (curl, the unpack, a terminal start) runs on the
// background executor; the global changes on the UI thread only.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use gpui::{App, AppContext as _, Global, Subscription, Task};
use unisic_i18n::{arg, tr};
use unisic_kit::settings;

use crate::feed::{self, Asset, Release};
use crate::stage::{self, Install};
use crate::{DATED, VERSION, fetch, version};

/// Newest first, with drafts and, on the stable channel, prereleases among them. The
/// original asks for /releases/latest; the newest release with a file to install is
/// looked for in the list.
const FEED_URL: &str = "https://api.github.com/repos/unisic/unisic/releases?per_page=30";
/// The test builds, one release object with its signature in "<url>.minisig".
const TEST_FEED_URL: &str = "https://unisic.deandark.me/gpui/feed.json";
/// Points the whole flow at a feed of one's own, on every channel. On the test channel
/// that one must be signed as well.
pub const FEED_URL_ENV: &str = "UNISIC_UPDATE_FEED_URL";
/// Thirty releases with their files are under 1 MB.
const FEED_LIMIT: u64 = 4 << 20;
/// A minisign signature file is some 300 bytes.
const SIGNATURE_LIMIT: u64 = 4096;
const FIRST_CHECK: Duration = Duration::from_secs(10);
/// A staged version that still runs then has come up, see stage::given_up.
const CAME_UP: Duration = Duration::from_secs(5);
const CHECK_EVERY: Duration = Duration::from_secs(24 * 3600);

const RESTART: &str = "Update installed - restart to run version %1";
const NO_INSTALL_ASSET: &str = if cfg!(windows) {
    "This release has no Windows build - it can't be installed in place"
} else if cfg!(target_os = "macos") {
    "This release has no macOS build - it can't be installed in place"
} else {
    "This release has no AppImage - it can't be installed in place"
};

/// The original's signals: updateFound, installed.
pub enum Event {
    /// A newer version, announced once per version.
    Found(String),
    Installed(String),
}

/// One check's outcome, for a caller that asked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Checked {
    pub ok: bool,
    pub update_available: bool,
    pub latest_version: String,
    pub error: String,
}

pub struct Updater {
    pub install: Install,
    pub checking: bool,
    pub downloading: bool,
    pub progress: f32,
    pub status: String,
    pub available: bool,
    pub latest: String,
    pub restart_pending: bool,
    asset: Option<Asset>,
    // FEED_URL_ENV, over the channel's own address.
    feed: Option<String>,
    // The settings the automatic checks were last set up for.
    auto: bool,
    channel: String,
    periodic: Option<Task<()>>,
    handler: Rc<dyn Fn(&Event, &mut App)>,
    _settings: Option<Subscription>,
}

impl Global for Updater {}

impl Updater {
    pub fn busy(&self) -> bool {
        self.checking || self.downloading
    }

    /// True while the daily check is set up.
    pub fn automatic(&self) -> bool {
        self.periodic.is_some()
    }

    // The version last announced, beside the staging folder: one small file, so a
    // version is announced once ever and not at every start.
    fn notified(&self) -> PathBuf {
        self.install.staging.with_file_name("update-notified")
    }
}

fn state(cx: &mut App, change: impl FnOnce(&mut Updater)) {
    if cx.has_global::<Updater>() {
        change(cx.global_mut::<Updater>());
    }
}

fn emit(event: Event, cx: &mut App) {
    let handler = cx.global::<Updater>().handler.clone();
    handler(&event, cx);
}

/// startAutoCheck: sets the updater up for `install`, drops a staging area the install
/// caught up with, and starts the automatic checks when the settings ask for them.
pub fn init(install: Install, handler: impl Fn(&Event, &mut App) + 'static, cx: &mut App) {
    // Never by a staged copy (its own version reads as "not newer" and it runs from
    // there), and never by a dev build, whose data folder is a release install's.
    if !install.dev
        && std::env::var_os(stage::STAGED).is_none()
        && let Some(stale) = stage::clean_stale(&install.staging, DATED, &install.exe)
    {
        unisic_log::info(&format!("Removed stale staged update {stale} (running {VERSION})"));
    }
    let feed = std::env::var(FEED_URL_ENV).ok().filter(|v| !v.is_empty());
    let subscription = settings::observe(cx, settings_changed);
    cx.set_global(Updater {
        install,
        checking: false,
        downloading: false,
        progress: 0.,
        status: String::new(),
        available: false,
        latest: String::new(),
        restart_pending: false,
        asset: None,
        feed,
        auto: settings::get(cx).auto_check_updates(),
        channel: settings::get(cx).update_channel(),
        periodic: None,
        handler: Rc::new(handler),
        _settings: Some(subscription),
    });
    if std::env::var_os(stage::STAGED).is_some() {
        cx.spawn(async move |cx| {
            cx.background_executor().timer(CAME_UP).await;
            cx.background_spawn(async { stage::came_up() }).await
        })
        .detach();
    }
    apply_auto_policy(cx);
}

fn settings_changed(cx: &mut App) {
    let (auto, channel) = (settings::get(cx).auto_check_updates(), settings::get(cx).update_channel());
    let Some(up) = cx.try_global::<Updater>() else { return };
    let (auto_changed, channel_changed) = (up.auto != auto, up.channel != channel);
    if !auto_changed && !channel_changed {
        return;
    }
    state(cx, |up| {
        (up.auto, up.channel) = (auto, channel);
        // What the old channel offers is not the new one's to install.
        if channel_changed && !up.downloading && !up.restart_pending {
            (up.available, up.asset) = (false, None);
            up.latest.clear();
            up.status.clear();
        }
    });
    if auto_changed {
        apply_auto_policy(cx);
    }
    // A channel switch changes the answer: ask again now, or the status line says
    // "up to date" for the old channel until tomorrow's check.
    if channel_changed && cx.global::<Updater>().automatic() {
        check(false, |_, _| {}, cx);
    }
}

fn apply_auto_policy(cx: &mut App) {
    let up = cx.global::<Updater>();
    let (dev, external) = (up.install.dev, up.install.external());
    if dev || external || !up.auto {
        let why = if dev {
            "dev build".to_owned()
        } else if external {
            format!("updates managed by the {} channel", up.install.kind.name())
        } else {
            "disabled in settings".to_owned()
        };
        unisic_log::info(&format!("Automatic update checks off: {why}"));
        state(cx, |up| up.periodic = None);
        return;
    }
    if up.periodic.is_some() {
        return;
    }
    // The first check shortly after the start (or after the setting came back on),
    // late enough that a toast has a window to appear in. Dropping the task ends it.
    let periodic = cx.spawn(async move |cx| {
        cx.background_executor().timer(FIRST_CHECK).await;
        loop {
            cx.update(|cx| check(false, |_, _| {}, cx));
            cx.background_executor().timer(CHECK_EVERY).await;
        }
    });
    state(cx, |up| up.periodic = Some(periodic));
}

/// The list of test builds, only with a signature that holds: without one it is an
/// error, whatever the list says. A server's refusal is passed on as it is.
fn signed(url: &str) -> Result<(u16, Vec<u8>), String> {
    let (status, list) = fetch::get(url, None, FEED_LIMIT)?;
    if (200..300).contains(&status) {
        let (found, signature) = fetch::get(&format!("{url}.minisig"), None, SIGNATURE_LIMIT)?;
        feed::verify(&list, if found == 200 { &signature } else { b"" })?;
    }
    Ok((status, list))
}

/// What the feed's answer means. Ok(None): nothing of this port is published, or no
/// release at all (404), which is "up to date" and not an error.
fn read_reply(reply: Result<(u16, Vec<u8>), String>, beta: bool, test: bool) -> Result<Option<Release>, String> {
    match reply? {
        (404, _) => Ok(None),
        (403 | 429, _) if !test => Err("GitHub rate limit reached - try again later".into()),
        (status, _) if !(200..300).contains(&status) => Err(arg(tr("the server answered HTTP %1"), &[&status])),
        (_, body) => feed::parse(&body, beta || test, std::env::consts::OS).map_err(str::to_owned),
    }
}

/// What the test channel offers: a public release counts there too, once it is newer than
/// the signed list's build and this platform can install it. A tie stays with the list.
/// Without the list the failure is what to show, unless GitHub has something for `current`.
fn newest(list: Result<Option<Release>, String>, github: Result<Option<Release>, String>, current: &str) -> Result<Option<Release>, String> {
    let Ok(Some(public)) = github else { return list };
    let than = match &list {
        Ok(Some(build)) => &build.version,
        _ => current,
    };
    if public.asset.is_some() && version::is_newer(&public.dated(), than) { Ok(Some(public)) } else { list }
}

/// `release` as this copy sees it (`own` and `dated` are its VERSION and DATED). The date
/// joins the version only where it alone makes the release newer: a beta over a test build
/// made before it. The release this copy is a build of is never one to install.
fn offered(mut release: Release, own: &str, dated: &str) -> Release {
    if release.version != own && !version::is_newer(&release.version, dated) && version::is_newer(&release.dated(), dated) {
        release.version = release.dated();
    }
    release
}

/// Asks the feed. `manual` is the user's own check, or a test's: it announces nothing
/// and does not use up the once-per-version announcement. `done` gets the outcome
/// before an automatic download starts.
pub fn check(manual: bool, done: impl FnOnce(&Checked, &mut App) + 'static, cx: &mut App) {
    let Some(up) = cx.try_global::<Updater>() else { return };
    if up.busy() {
        done(&Checked { error: tr("a check is already running").into(), ..Default::default() }, cx);
        return;
    }
    let channel = up.channel.clone();
    let [beta, test] = ["beta", "test"].map(|id| channel.eq_ignore_ascii_case(id));
    let own = up.feed.clone();
    state(cx, |up| {
        up.checking = true;
        up.status = tr("Checking for updates…").into();
    });
    let found = cx.background_spawn(async move {
        let github = |url: &str| read_reply(fetch::get(url, Some("application/vnd.github+json"), FEED_LIMIT), beta || test, false);
        let list = |url: &str| read_reply(signed(url), true, true);
        let found = match own {
            Some(url) if test => list(&url),
            Some(url) => github(&url),
            None if test => newest(list(TEST_FEED_URL), github(FEED_URL), DATED),
            None => github(FEED_URL),
        };
        found.map(|release| release.map(|release| offered(release, VERSION, DATED)))
    });
    cx.spawn(async move |cx| {
        let found = found.await;
        cx.update(|cx| {
            // The channel changed meanwhile: this is the old one's answer.
            if cx.global::<Updater>().channel != channel {
                state(cx, |up| up.checking = false);
                return check(manual, done, cx);
            }
            checked(found, manual, done, cx)
        });
    })
    .detach();
}

fn checked(found: Result<Option<Release>, String>, manual: bool, done: impl FnOnce(&Checked, &mut App), cx: &mut App) {
    let at = jiff::Zoned::now().strftime("%H:%M").to_string();
    let mut result = Checked::default();
    state(cx, |up| {
        up.checking = false;
        match found {
            // An automatic check fails in the log and the status line only.
            Err(error) => {
                unisic_log::warn(&format!("Update check failed: {error}"));
                // The log above keeps the English.
                result.error = unisic_i18n::translation("", "", &error).map_or(error, str::to_owned);
                up.status = arg(tr("Update check failed: %1"), &[&result.error]);
            }
            Ok(release) => {
                result.ok = true;
                // The version that waits for the restart is the one the labels name; a
                // newer one is found again after it.
                if up.restart_pending && release.as_ref().is_none_or(|r| r.version != up.latest) {
                    result.latest_version = up.latest.clone();
                    up.status = arg(tr(RESTART), &[&up.latest]);
                    return;
                }
                if let Some(release) = release {
                    result.update_available = version::is_newer(&release.version, DATED);
                    result.latest_version = release.version.clone();
                    up.latest = release.version;
                    up.asset = release.asset;
                }
                up.available = result.update_available;
                up.status = if up.available { arg(tr("Checked at %1 - version %2 is available"), &[&at, &up.latest]) } else { arg(tr("Checked at %1 - up to date"), &[&at]) };
            }
        }
    });
    if !result.update_available {
        return done(&result, cx);
    }
    let up = cx.global::<Updater>();
    let file = up.notified();
    // A tray app checks daily and at every start: one version is announced once, and
    // not as one that installs itself when the release has no file for this system.
    let ours = up.asset.is_some() || !up.install.can_self_update();
    if !manual && ours && std::fs::read_to_string(&file).ok().as_deref().map(str::trim) != Some(&result.latest_version) {
        let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file)).and_then(|()| std::fs::write(&file, &result.latest_version));
        emit(Event::Found(result.latest_version.clone()), cx);
    }
    done(&result, cx);
    // Fully automatic where the install can update itself: only the restart is left
    // to the user. A failed download is tried again at the next check.
    let up = cx.global::<Updater>();
    if !up.restart_pending && up.install.can_self_update() && !stage::given_up(&up.install.staging, &up.latest) {
        download_and_install(cx);
    }
}

/// Downloads the found version and installs it: over the AppImage, or staged.
pub fn download_and_install(cx: &mut App) {
    let Some(up) = cx.try_global::<Updater>() else { return };
    if up.busy() || !up.available || up.restart_pending {
        return;
    }
    let (install, version) = (up.install.clone(), up.latest.clone());
    let Some(asset) = up.asset.clone().filter(|_| install.can_self_update()) else {
        let status = if up.asset.is_none() { tr(NO_INSTALL_ASSET) } else { tr("This install can't update itself") };
        return state(cx, |up| up.status = status.into());
    };
    state(cx, |up| {
        up.downloading = true;
        up.progress = 0.;
        up.status = arg(tr("Downloading version %1…"), &[&version]);
    });
    let progress = Arc::new(AtomicU32::new(0));
    let download = cx.background_spawn({
        let (install, asset, progress) = (install.clone(), asset.clone(), progress.clone());
        async move {
            let part = stage::download(&install, &asset, &progress)?;
            match (&install.appimage, &install.bundle) {
                (Some(target), _) => stage::replace(&part, target).map(|()| None::<PathBuf>),
                (_, Some(bundle)) => stage::swap_bundle(&part, bundle, &asset.name).map(|()| None::<PathBuf>),
                _ => Ok(Some(part)),
            }
        }
    });
    cx.spawn(async move |cx| {
        // The bar moves four times a second while the download lasts.
        let tick = cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(250)).await;
                cx.update(|cx| state(cx, |up| up.progress = f32::from_bits(progress.load(Ordering::Relaxed))));
            }
        });
        let downloaded = download.await;
        drop(tick);
        let done = match downloaded {
            Ok(Some(part)) => {
                let installing = arg(tr("Installing version %1…"), &[&version]);
                cx.update(|cx| state(cx, |up| up.status = installing));
                let version = version.clone();
                cx.background_spawn(async move { stage::stage(&install, &part, &asset.name, &version) }).await
            }
            Ok(None) => Ok(()),
            Err(why) => Err(why),
        };
        cx.update(|cx| {
            let installed = done.is_ok();
            state(cx, |up| {
                up.downloading = false;
                match done {
                    Ok(()) => {
                        up.progress = 1.;
                        up.restart_pending = true;
                        up.status = arg(tr(RESTART), &[&version]);
                    }
                    Err(why) => up.status = why,
                }
            });
            if installed {
                // The default channel of a test build is not that of the release it may
                // have become: a tester stays where they were.
                if !unisic_log::BUILD.is_empty() {
                    settings::update(cx, |s| s.pin("updateChannel"));
                }
                emit(Event::Installed(version), cx);
            }
        });
    })
    .detach();
}

/// The Developer page's "Simulate update": the toast, the tray entry and the Settings
/// card without a newer release. It skips the once-per-version gate on purpose.
pub fn simulate_available(version: &str, cx: &mut App) {
    if !cx.has_global::<Updater>() {
        return;
    }
    state(cx, |up| {
        up.latest = version.to_owned();
        up.restart_pending = false;
        up.status = arg(tr("Simulated: version %1 is available"), &[&version]);
        up.available = true;
    });
    emit(Event::Found(version.to_owned()), cx);
}

/// The dry run of a staged update, in a scratch folder of the staging folder.
pub fn verify_staging(cx: &mut App) -> Task<Result<String, String>> {
    let staging = cx.try_global::<Updater>().map_or_else(stage::staging_dir, |up| up.install.staging.clone());
    cx.background_spawn(async move { stage::verify(&staging) })
}

/// Starts the new version and quits this one. When nothing could be started the app
/// stays up: the tray still offers "Restart to update".
pub fn restart_now(tray_only: bool, cx: &mut App) {
    let Some(up) = cx.try_global::<Updater>() else { return };
    // A dev build installs nothing, so it has nothing to restart into.
    if up.install.dev {
        return;
    }
    if !stage::restart(&up.install, tray_only) {
        return unisic_log::warn("Update restart aborted - could not spawn the replacement process");
    }
    unisic_log::set_quit_reason("update restart");
    cx.quit();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::tests::{SIGNATURE, SIGNED};
    use crate::fetch::tests::{serve, serve_each};
    use crate::stage::Kind;
    use crate::stage::tests::scratch;
    use gpui::TestAppContext;
    use std::cell::RefCell;

    const CPP_ONLY: &str = include_str!("testdata/cpp-only-release.json");

    #[cfg(not(target_os = "macos"))]
    fn feed_with(name: &str, body: &[u8]) -> String {
        use sha2::Digest;
        let sha: String = sha2::Sha256::digest(body).iter().map(|b| format!("{b:02x}")).collect();
        let url = serve("200 OK", body.to_vec(), Some(body.len()));
        let file = format!(r#"{{"name":"{name}","size":{},"digest":"sha256:{sha}","browser_download_url":"{url}"}}"#, body.len());
        format!(r#"[{{"tag_name":"v10.0.0","assets":[{file}]}},{CPP_ONLY}]"#)
    }

    type Events = Rc<RefCell<Vec<String>>>;

    fn start(install: Install, feed: String, cx: &mut TestAppContext) -> Events {
        let events = Events::default();
        let seen = events.clone();
        cx.update(|cx| {
            let handler = move |event: &Event, _: &mut App| {
                seen.borrow_mut().push(match event {
                    Event::Found(v) => format!("found {v}"),
                    Event::Installed(v) => format!("installed {v}"),
                })
            };
            init(install, handler, cx);
            state(cx, |up| (up.feed, up.channel) = (Some(serve("200 OK", feed.into_bytes(), None)), "stable".into()));
        });
        events
    }

    fn check_now(manual: bool, cx: &mut TestAppContext) -> Checked {
        let result = Rc::new(RefCell::new(None));
        let got = result.clone();
        cx.update(|cx| check(manual, move |r, _| *got.borrow_mut() = Some(r.clone()), cx));
        cx.run_until_parked();
        result.take().expect("the check answered")
    }

    fn install(dir: &std::path::Path, dev: bool) -> Install {
        Install { kind: Kind::System, exe: "/home/u/apps/unisic".into(), appimage: None, bundle: None, dev, staging: dir.join("updates") }
    }

    fn read<T>(cx: &mut TestAppContext, f: impl FnOnce(&Updater) -> T) -> T {
        cx.update(|cx| f(cx.global::<Updater>()))
    }

    #[gpui::test]
    fn a_feed_with_only_the_cpp_app_is_up_to_date(cx: &mut TestAppContext) {
        let dir = scratch("uptodate");
        let events = start(install(&dir, false), format!("[{CPP_ONLY}]"), cx);
        let result = check_now(false, cx);
        assert_eq!(result, Checked { ok: true, latest_version: "0.8.11".into(), ..Default::default() });
        let (status, available, latest) = read(cx, |up| (up.status.clone(), up.available, up.latest.clone()));
        assert!(status.starts_with("Checked at ") && status.ends_with(" - up to date"), "{status}");
        assert_eq!((available, latest.as_str()), (false, "0.8.11"));
        assert!(events.borrow().is_empty() && !dir.join("updates").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    #[cfg_attr(target_os = "macos", ignore = "macOS has no published build: every reply reads as none")]
    fn the_feeds_answer_reads_as_the_original_does() {
        assert_eq!(read_reply(Ok((404, vec![])), false, false), Ok(None));
        assert_eq!(read_reply(Ok((200, b"[]".to_vec())), true, false), Ok(None));
        for limited in [403, 429] {
            assert_eq!(read_reply(Ok((limited, vec![])), false, false).unwrap_err(), "GitHub rate limit reached - try again later");
        }
        assert_eq!(read_reply(Ok((500, vec![])), false, false).unwrap_err(), "the server answered HTTP 500");
        assert_eq!(read_reply(Ok((200, b"{}".to_vec())), false, false).unwrap_err(), "malformed release feed");
        // Translated where they are shown, by these words.
        assert!(["GitHub rate limit reached - try again later", feed::MALFORMED, feed::UNSIGNED].iter().all(|e| unisic_i18n::known("", "", e)));
        assert_eq!(read_reply(Err("Could not resolve host: api.github.com".into()), false, false).unwrap_err(), "Could not resolve host: api.github.com");
    }

    #[test]
    fn on_the_test_channel_a_public_release_wins_only_when_newer_and_installable() {
        let offer = |version: &str, installable: bool| {
            let asset = installable.then(|| Asset { name: "x".into(), url: "https://x".into(), size: 1, sha256: "0".repeat(64) });
            Ok(Some(Release { version: version.into(), asset, ..Default::default() }))
        };
        let (build, current) = ("0.9.0-beta-202612230037", "0.9.0-beta-202612220000");
        let list = || offer(build, true);
        let gone = || Err::<Option<Release>, _>("Could not resolve host".to_owned());
        let version = |found: Result<Option<Release>, String>| found.unwrap().unwrap().version;
        assert_eq!(version(newest(list(), offer("0.9.0", true), current)), "0.9.0");
        assert_eq!(version(newest(list(), offer("0.8.9", true), current)), build);
        assert_eq!(version(newest(list(), offer("0.9.0", false), current)), build);
        assert_eq!(version(newest(list(), gone(), current)), build);
        assert_eq!(version(newest(list(), Ok(None), current)), build);
        // The same version in both: the signed one.
        assert_eq!(newest(list(), Ok(Some(Release { version: build.into(), stamp: String::new(), asset: Some(Asset { name: "y".into(), url: "https://y".into(), size: 1, sha256: "0".repeat(64) }) })), current), list());
        assert_eq!(version(newest(gone(), offer("0.9.0", true), current)), "0.9.0");
        assert_eq!(newest(gone(), offer("0.8.9", true), current), gone());
        assert_eq!(newest(gone(), gone(), current), gone());
        assert_eq!(version(newest(Ok(None), offer("0.9.0", true), current)), "0.9.0");
    }

    #[test]
    fn a_beta_replaces_the_test_builds_made_before_it_and_is_replaced_by_later_ones() {
        let asset = || Some(Asset { name: "x".into(), url: "https://x".into(), size: 1, sha256: "0".repeat(64) });
        let release = |version: &str, stamp: &str| Release { version: version.into(), stamp: stamp.into(), asset: asset() };
        let (old, beta, late) = ("0.9.0-beta-202612251437", "0.9.0-beta-202612251859", "0.9.0-beta-202612260116");
        // What a copy that is `own`, compared as `dated`, is offered; None is "up to date".
        let ask = |list: &str, public: Release, own: &str, dated: &str| {
            let found = offered(newest(Ok(Some(release(list, ""))), Ok(Some(public)), dated).unwrap().unwrap(), own, dated);
            version::is_newer(&found.version, dated).then_some(found.version)
        };
        let public = || release("0.9.0-beta", "202612251859");
        assert_eq!(ask(old, public(), old, old).as_deref(), Some(beta));
        assert_eq!(ask(late, public(), old, old).as_deref(), Some(late));
        assert_eq!(ask(late, public(), late, late), None);
        // The beta itself: no way back to an older build, nor to itself, on to a later one.
        assert_eq!(ask(old, public(), "0.9.0-beta", beta), None);
        assert_eq!(ask(late, public(), "0.9.0-beta", beta).as_deref(), Some(late));
        // A build of the same version by hand has no date.
        assert_eq!(ask("0.8.9-beta-202601010000", public(), "0.9.0-beta", "0.9.0-beta"), None);
        // A version that is higher by itself is named as it was released.
        assert_eq!(ask(late, release("0.9.0-beta2", "202701010000"), late, late).as_deref(), Some("0.9.0-beta2"));
        assert_eq!(ask(late, release("0.9.0", "202701010000"), late, late).as_deref(), Some("0.9.0"));
        assert_eq!(ask(late, release("0.9.0", "202701010000"), "0.9.0-beta", beta).as_deref(), Some("0.9.0"));
    }

    #[gpui::test]
    fn the_test_channel_reads_a_signed_list_only(cx: &mut TestAppContext) {
        let dir = scratch("signed");
        let events = start(install(&dir, false), String::new(), cx);
        let mut ask = |list: (&'static str, Vec<u8>), signature: (&'static str, Vec<u8>)| {
            let url = serve_each(None, move |path| if path.ends_with(".minisig") { signature.clone() } else { list.clone() });
            cx.update(|cx| state(cx, |up| (up.feed, up.channel) = (Some(url), "test".into())));
            let result = check_now(false, cx);
            assert!(!result.update_available && !read(cx, |up| up.available));
            (result.ok, result.latest_version, result.error)
        };
        let (good, none) = (("200 OK", SIGNED.to_vec()), ("404 Not Found", vec![]));
        let signature = ("200 OK", SIGNATURE.to_vec());
        let refused = (false, String::new(), feed::UNSIGNED.to_owned());
        let newer = String::from_utf8(SIGNED.to_vec()).unwrap().replace("0.0.1", "99.0.1").into_bytes();
        assert_eq!(ask(("200 OK", newer.clone()), signature.clone()), refused);
        assert_eq!(ask(("206 Partial Content", newer), signature.clone()), refused);
        assert_eq!(ask(good.clone(), none.clone()), refused);
        assert_eq!(ask(good.clone(), ("404 Not Found", SIGNATURE.to_vec())), refused);
        // Its files have the names of the builds up to 0.9.0-beta: read, and nothing in it to install.
        assert_eq!(ask(good, signature.clone()), (true, String::new(), String::new()));
        // Nothing published yet, and a server that says no: not GitHub's words.
        assert_eq!(ask(none.clone(), none), (true, String::new(), String::new()));
        assert_eq!(ask(("429 Too Many Requests", vec![]), signature).2, "the server answered HTTP 429");
        assert!(events.borrow().is_empty() && !dir.join("updates").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[gpui::test]
    fn another_channel_drops_the_old_ones_offer_and_its_late_answer(cx: &mut TestAppContext) {
        let dir = scratch("channel");
        let channel = |id: &str, cx: &mut TestAppContext| cx.update(|cx| settings::update(cx, |s| s.set_update_channel(id)));
        cx.update(|cx| settings::init_with(cx, unisic_settings::Settings::open(dir.join("unisic.conf"))));
        channel("stable", cx);
        let list = r#"{"tag_name":"x","assets":[{"name":"Unisic-99.0.0-x86_64.rpm"}]}"#;
        start(install(&dir, false), list.into(), cx);
        assert!(check_now(true, cx).update_available);
        let shown = |cx: &mut TestAppContext| read(cx, |up| (up.available, up.latest.clone(), up.status.clone()));

        // The same address, whose ".minisig" is no signature.
        let refused = (false, String::new(), format!("Update check failed: {}", feed::UNSIGNED));
        channel("test", cx);
        assert_eq!(shown(cx), (false, String::new(), "Checking for updates…".into()));
        cx.run_until_parked();
        assert_eq!(shown(cx), refused);

        // Back and forth while the answer of "stable" is still on its way.
        channel("stable", cx);
        assert!(read(cx, |up| up.checking));
        channel("test", cx);
        cx.run_until_parked();
        assert_eq!(shown(cx), refused);
        let _ = std::fs::remove_dir_all(dir);
    }

    // macOS installs only over its app bundle (stage::swap_bundle), never staged.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[gpui::test]
    fn a_found_version_is_announced_once_then_downloaded_checked_and_staged(cx: &mut TestAppContext) {
        let dir = scratch("flow");
        let body = b"#!/bin/sh\n[ \"$1\" = --appimage-extract ] || exit 2\nmkdir -p squashfs-root && echo '#!/bin/sh' > squashfs-root/AppRun && chmod 755 squashfs-root/AppRun\n";
        let events = start(install(&dir, false), feed_with("Unisic-10.0.0-x86_64.AppImage", body), cx);

        // The user's own check announces nothing, but the install is automatic.
        let result = check_now(true, cx);
        assert_eq!(result, Checked { ok: true, update_available: true, latest_version: "10.0.0".into(), error: String::new() });
        let (status, pending, progress, busy) = read(cx, |up| (up.status.clone(), up.restart_pending, up.progress, up.busy()));
        assert_eq!((status.as_str(), pending, progress, busy), ("Update installed - restart to run version 10.0.0", true, 1., false));
        assert_eq!(*events.borrow(), ["installed 10.0.0"]);
        assert_eq!(stage::staged_target(&dir.join("updates"), VERSION), Some(dir.join("updates/10.0.0/squashfs-root/AppRun")));

        // An automatic check announces the version, once; nothing is downloaded twice.
        events.borrow_mut().clear();
        check_now(false, cx);
        check_now(false, cx);
        assert_eq!(*events.borrow(), ["found 10.0.0"]);
        assert_eq!(std::fs::read_to_string(dir.join("update-notified")).unwrap(), "10.0.0");
        cx.update(|cx| download_and_install(cx));
        assert!(!read(cx, |up| up.downloading));

        // What the feed offers by the time of the restart changes nothing the labels say.
        let newer = feed_with("Unisic-11.0.0-x86_64.AppImage", body);
        cx.update(|cx| state(cx, |up| up.feed = Some(serve("200 OK", newer.into_bytes(), None))));
        events.borrow_mut().clear();
        assert!(!check_now(false, cx).update_available);
        assert_eq!(read(cx, |up| (up.latest.clone(), up.available, up.status.clone())), ("10.0.0".into(), true, "Update installed - restart to run version 10.0.0".into()));
        assert!(events.borrow().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    // macOS installs only over its app bundle (stage::swap_bundle), never staged.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[gpui::test]
    fn a_download_that_does_not_match_installs_nothing_and_a_dev_build_downloads_nothing(cx: &mut TestAppContext) {
        let dir = scratch("mismatch");
        let feed = feed_with("Unisic-10.0.0-x86_64.AppImage", b"what the release published");
        let feed = feed.replacen("\"digest\":\"sha256:", "\"digest\":\"sha256:0000", 1);
        let events = start(install(&dir, false), feed.clone(), cx);
        assert!(check_now(false, cx).update_available);
        let (status, pending, downloading) = read(cx, |up| (up.status.clone(), up.restart_pending, up.downloading));
        assert_eq!((status.as_str(), pending, downloading), ("Update failed: the release publishes no size or checksum to check the download against - nothing was installed", false, false));
        assert_eq!(*events.borrow(), ["found 10.0.0"]);
        assert!(stage::read_pointer(&dir.join("updates")).is_none());

        let events = start(install(&dir, true), feed, cx);
        assert!(check_now(true, cx).update_available);
        cx.update(|cx| download_and_install(cx));
        cx.run_until_parked();
        assert_eq!(read(cx, |up| up.status.clone()), "This install can't update itself");
        assert!(events.borrow().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(not(target_os = "macos"))]
    #[gpui::test]
    fn a_release_without_this_platforms_file_and_a_simulated_one_only_say_so(cx: &mut TestAppContext) {
        let dir = scratch("noasset");
        // A release with packages but no AppImage.
        let feed = feed_with("Unisic-10.0.0-x86_64.rpm", b"rpm");
        let events = start(install(&dir, false), feed, cx);
        assert_eq!(check_now(false, cx).latest_version, "10.0.0");
        assert_eq!(read(cx, |up| up.status.clone()), NO_INSTALL_ASSET);
        assert!(events.borrow().is_empty());
        assert!(unisic_i18n::known("", "", NO_INSTALL_ASSET));

        cx.update(|cx| simulate_available("99.0", cx));
        cx.update(|cx| simulate_available("99.0", cx));
        let (status, available, latest, pending) = read(cx, |up| (up.status.clone(), up.available, up.latest.clone(), up.restart_pending));
        assert_eq!((status.as_str(), available, latest.as_str(), pending), ("Simulated: version 99.0 is available", true, "99.0", false));
        assert_eq!(*events.borrow(), ["found 99.0", "found 99.0"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[gpui::test]
    fn the_automatic_check_runs_ten_seconds_after_the_start_and_daily_and_never_in_a_dev_build(cx: &mut TestAppContext) {
        let dir = scratch("auto");
        start(install(&dir, true), "[]".into(), cx);
        assert!(!read(cx, |up| up.automatic()));
        for external in [Kind::Flatpak, Kind::Aur, Kind::Store] {
            start(Install { kind: external, ..install(&dir, false) }, "[]".into(), cx);
            assert!(!read(cx, |up| up.automatic()));
        }

        start(install(&dir, false), "[]".into(), cx);
        assert!(read(cx, |up| up.automatic()));
        cx.executor().advance_clock(Duration::from_secs(9));
        cx.run_until_parked();
        assert_eq!(read(cx, |up| up.status.clone()), "");
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        assert!(read(cx, |up| up.status.ends_with(" - up to date")));
        cx.update(|cx| state(cx, |up| up.status.clear()));
        cx.executor().advance_clock(CHECK_EVERY - Duration::from_secs(1));
        cx.run_until_parked();
        assert_eq!(read(cx, |up| up.status.clone()), "");
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        assert!(read(cx, |up| up.status.ends_with(" - up to date")));
        let _ = std::fs::remove_dir_all(dir);
    }
}
