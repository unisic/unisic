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
use crate::{VERSION, fetch, installer, version};

/// Newest first, with drafts and, on the stable channel, prereleases among them. The
/// original asks for /releases/latest, which here may be a release of the C++ app
/// alone; the newest release with a file of this port is looked for in the list.
const FEED_URL: &str = "https://api.github.com/repos/unisic/unisic/releases?per_page=30";
/// Lets a dev build and the tests point the whole flow at a feed of their own.
pub const FEED_URL_ENV: &str = "UNISIC_GPUI_UPDATE_FEED_URL";
/// Thirty releases with their files are under 1 MB.
const FEED_LIMIT: u64 = 4 << 20;
const FIRST_CHECK: Duration = Duration::from_secs(10);
const CHECK_EVERY: Duration = Duration::from_secs(24 * 3600);

const NO_INSTALL_ASSET: &str = if cfg!(windows) {
    "This release has no Windows build - it can't be installed in place"
} else {
    "This release has no AppImage - it can't be installed in place"
};

/// The original's signals: updateFound, installed, installerLaunched.
pub enum Event {
    /// A newer version, announced once per version.
    Found(String),
    Installed(String),
    /// The terminal's name, or why none opened.
    Installer(Result<String, String>),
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
    pub installer_busy: bool,
    pub progress: f32,
    pub status: String,
    pub available: bool,
    pub latest: String,
    pub restart_pending: bool,
    asset: Option<Asset>,
    feed: String,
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

fn beta(cx: &App) -> bool {
    settings::get(cx).update_channel().eq_ignore_ascii_case("beta")
}

/// startAutoCheck: sets the updater up for `install`, drops a staging area the install
/// caught up with, and starts the automatic checks when the settings ask for them.
pub fn init(install: Install, handler: impl Fn(&Event, &mut App) + 'static, cx: &mut App) {
    // Never by a staged copy (its own version reads as "not newer" and it runs from
    // there), and never by a dev build, whose data folder is a release install's.
    if !install.dev
        && std::env::var_os(stage::STAGED).is_none()
        && let Some(stale) = stage::clean_stale(&install.staging, VERSION, &install.exe)
    {
        unisic_log::info(&format!("Removed stale staged update {stale} (running {VERSION})"));
    }
    let feed = std::env::var(FEED_URL_ENV).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| FEED_URL.to_owned());
    let subscription = settings::observe(cx, settings_changed);
    cx.set_global(Updater {
        install,
        checking: false,
        downloading: false,
        installer_busy: false,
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
    apply_auto_policy(cx);
}

fn settings_changed(cx: &mut App) {
    let (auto, channel) = (settings::get(cx).auto_check_updates(), settings::get(cx).update_channel());
    let Some(up) = cx.try_global::<Updater>() else { return };
    let (auto_changed, channel_changed) = (up.auto != auto, up.channel != channel);
    if !auto_changed && !channel_changed {
        return;
    }
    state(cx, |up| (up.auto, up.channel) = (auto, channel));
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

/// What the feed's answer means. Ok(None): nothing of this port is published, or no
/// release at all (404), which is "up to date" and not an error.
fn read_reply(reply: Result<(u16, Vec<u8>), String>, beta: bool) -> Result<Option<Release>, String> {
    match reply? {
        (404, _) => Ok(None),
        (403 | 429, _) => Err("GitHub rate limit reached - try again later".into()),
        (status, _) if !(200..300).contains(&status) => Err(arg(tr("the server answered HTTP %1"), &[&status])),
        // No macOS build is published: the AppImage would match otherwise.
        _ if cfg!(target_os = "macos") => Ok(None),
        (_, body) => feed::parse(&body, beta, cfg!(windows)).map_err(str::to_owned),
    }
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
    let (url, beta) = (up.feed.clone(), beta(cx));
    state(cx, |up| {
        up.checking = true;
        up.status = tr("Checking for updates…").into();
    });
    let reply = cx.background_spawn(async move { fetch::get(&url, Some("application/vnd.github+json"), FEED_LIMIT) });
    cx.spawn(async move |cx| {
        let found = read_reply(reply.await, beta);
        cx.update(|cx| checked(found, manual, done, cx));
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
                if let Some(release) = release {
                    result.update_available = version::is_newer(&release.version, VERSION);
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
    // A tray app checks daily and at every start: one version is announced once.
    if !manual && std::fs::read_to_string(&file).ok().as_deref().map(str::trim) != Some(&result.latest_version) {
        let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file)).and_then(|()| std::fs::write(&file, &result.latest_version));
        emit(Event::Found(result.latest_version.clone()), cx);
    }
    done(&result, cx);
    // Fully automatic where the install can update itself: only the restart is left
    // to the user. A failed download is tried again at the next check.
    let up = cx.global::<Updater>();
    if !up.restart_pending && up.install.can_self_update() {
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
            match &install.appimage {
                Some(target) => stage::replace(&part, target).map(|()| None::<PathBuf>),
                None => Ok(Some(part)),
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
                        up.status = arg(tr("Update installed - restart to run version %1"), &[&version]);
                    }
                    Err(why) => up.status = why,
                }
            });
            if installed {
                emit(Event::Installed(version), cx);
            }
        });
    })
    .detach();
}

/// The native "Install now": install.sh in a terminal, for a package under /usr.
pub fn install_via_script(cx: &mut App) {
    let Some(up) = cx.try_global::<Updater>() else { return };
    if !up.install.can_install_via_script() {
        return emit(Event::Installer(Err(tr("this install can't be updated this way").into())), cx);
    }
    if up.installer_busy {
        return;
    }
    let beta = beta(cx);
    state(cx, |up| {
        up.installer_busy = true;
        up.status = tr("Fetching the installer…").into();
    });
    let launched = cx.background_spawn(async move { installer::install(beta) });
    cx.spawn(async move |cx| {
        let launched = launched.await;
        cx.update(|cx| {
            state(cx, |up| {
                up.installer_busy = false;
                up.status = match &launched {
                    Ok(_) => tr("A terminal opened to install the update - restart Unisic when it finishes.").into(),
                    Err((status, _)) => status.clone(),
                };
            });
            emit(Event::Installer(launched.map_err(|(_, detail)| detail)), cx);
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

/// The dry run of "Install now": the real fetch and terminal detection, nothing started.
pub fn verify_installer(cx: &mut App) -> Task<Result<String, String>> {
    cx.background_spawn(async { installer::verify() })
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
    use crate::fetch::tests::serve;
    use crate::stage::Kind;
    use crate::stage::tests::scratch;
    use gpui::TestAppContext;
    use std::cell::RefCell;

    const CPP_ONLY: &str = include_str!("testdata/cpp-only-release.json");

    fn feed_with(name: &str, body: &[u8]) -> String {
        use sha2::Digest;
        let sha: String = sha2::Sha256::digest(body).iter().map(|b| format!("{b:02x}")).collect();
        let url = serve("200 OK", body.to_vec(), Some(body.len()));
        let file = format!(r#"{{"name":"{name}","size":{},"digest":"sha256:{sha}","browser_download_url":"{url}"}}"#, body.len());
        format!("[{CPP_ONLY},{}]", CPP_ONLY.replacen("\"assets\": [", &format!("\"assets\": [{file},"), 1))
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
                    Event::Installer(done) => format!("installer {done:?}"),
                })
            };
            init(install, handler, cx);
            state(cx, |up| up.feed = serve("200 OK", feed.into_bytes(), None));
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
        Install { kind: Kind::System, exe: "/home/u/apps/unisic-gpui".into(), appimage: None, dev, staging: dir.join("updates") }
    }

    fn read<T>(cx: &mut TestAppContext, f: impl FnOnce(&Updater) -> T) -> T {
        cx.update(|cx| f(cx.global::<Updater>()))
    }

    #[gpui::test]
    fn a_feed_with_only_the_cpp_app_is_up_to_date(cx: &mut TestAppContext) {
        let dir = scratch("uptodate");
        let events = start(install(&dir, false), format!("[{CPP_ONLY}]"), cx);
        let result = check_now(false, cx);
        assert_eq!(result, Checked { ok: true, ..Default::default() });
        let (status, available, latest) = read(cx, |up| (up.status.clone(), up.available, up.latest.clone()));
        assert!(status.starts_with("Checked at ") && status.ends_with(" - up to date"), "{status}");
        assert_eq!((available, latest.as_str()), (false, ""));
        assert!(events.borrow().is_empty() && !dir.join("updates").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    #[cfg_attr(target_os = "macos", ignore = "macOS has no published build: every reply reads as none")]
    fn the_feeds_answer_reads_as_the_original_does() {
        assert_eq!(read_reply(Ok((404, vec![])), false), Ok(None));
        assert_eq!(read_reply(Ok((200, b"[]".to_vec())), true), Ok(None));
        for limited in [403, 429] {
            assert_eq!(read_reply(Ok((limited, vec![])), false).unwrap_err(), "GitHub rate limit reached - try again later");
        }
        assert_eq!(read_reply(Ok((500, vec![])), false).unwrap_err(), "the server answered HTTP 500");
        assert_eq!(read_reply(Ok((200, b"{}".to_vec())), false).unwrap_err(), "malformed release feed");
        // Translated where they are shown, by these words.
        assert!(["GitHub rate limit reached - try again later", feed::MALFORMED].iter().all(|e| unisic_i18n::known("", "", e)));
        assert_eq!(read_reply(Err("Could not resolve host: api.github.com".into()), false).unwrap_err(), "Could not resolve host: api.github.com");
    }

    // macOS has no published build: its check finds nothing (read_reply).
    #[cfg(all(unix, not(target_os = "macos")))]
    #[gpui::test]
    fn a_found_version_is_announced_once_then_downloaded_checked_and_staged(cx: &mut TestAppContext) {
        let dir = scratch("flow");
        let body = b"#!/bin/sh\n[ \"$1\" = --appimage-extract ] || exit 2\nmkdir -p squashfs-root && echo '#!/bin/sh' > squashfs-root/AppRun && chmod 755 squashfs-root/AppRun\n";
        let events = start(install(&dir, false), feed_with("unisic-gpui-10.0.0-x86_64.AppImage", body), cx);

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
        let _ = std::fs::remove_dir_all(dir);
    }

    // macOS has no published build: its check finds nothing (read_reply).
    #[cfg(all(unix, not(target_os = "macos")))]
    #[gpui::test]
    fn a_download_that_does_not_match_installs_nothing_and_a_dev_build_downloads_nothing(cx: &mut TestAppContext) {
        let dir = scratch("mismatch");
        let feed = feed_with("unisic-gpui-10.0.0-x86_64.AppImage", b"what the release published");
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
        cx.update(|cx| install_via_script(cx));
        assert_eq!(*events.borrow(), ["installer Err(\"this install can't be updated this way\")"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(not(target_os = "macos"))]
    #[gpui::test]
    fn a_release_without_this_platforms_file_and_a_simulated_one_only_say_so(cx: &mut TestAppContext) {
        let dir = scratch("noasset");
        // A release of the port with packages but no AppImage.
        let feed = feed_with("unisic-gpui-10.0.0-x86_64.rpm", b"rpm");
        let events = start(install(&dir, false), feed, cx);
        assert_eq!(check_now(true, cx).latest_version, "10.0.0");
        assert_eq!(read(cx, |up| up.status.clone()), NO_INSTALL_ASSET);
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
        for external in [Kind::Flatpak, Kind::Aur] {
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
