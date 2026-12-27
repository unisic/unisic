//! Unisic's persisted settings: every setting of the original `src/Settings.h`, with
//! the same names, keys and defaults, kept in the original's own unisic.conf.
//!
//! ```no_run
//! use unisic_settings::Settings;
//! let mut s = Settings::load();          // <config>/unisic.conf
//! if s.capture_delay_ms() > 0 { /* ... */ }
//! s.set_auto_save(false);                // true when the value changed
//! s.save().ok();                         // also runs when a changed Settings is dropped
//! ```
//!
//! * A typed getter and setter per setting, named after the original property in
//!   snake_case (`autoSave` is `auto_save()` and `set_auto_save()`), in the original's
//!   order; the list is `defs.rs`. A getter gives the default until a value is set, a
//!   number setter clamps to the setting's range.
//! * By name, for a table of controls or an import: [`Settings::get`] and
//!   [`Settings::set`] with the property name, [`DEFS`] for the whole list.
//! * The file is `unisic.conf` in [`config_dir`], the original's QSettings INI file
//!   ([`ini`]): both apps read and write the one file. A save writes only the keys set
//!   here, each on its own line, and leaves every other line as it was.
//! * [`Settings::problem`] says why changes will not persist (the folder cannot be
//!   written, the file cannot be read). A file that cannot be read is never written.
//! * [`Settings::export`] and [`Settings::import`] use the JSON of the original's
//!   `--export-settings`: `{"app": "unisic", "version": 1, "settings": {..}, "destinations": [..]}`.
//!   The upload destinations are kept by unisic-upload, which this crate cannot see: the
//!   caller hands them to an export and takes them from an import ([`Servers`]).
//! * [`themes`] holds the palettes the theme setting names.
//!
//! Inside the app the settings are a gpui global: `unisic_kit::settings`.
mod lock;

/// Whether a process with this pid runs, on any platform.
pub use lock::alive;
use serde_json::Map;
use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
};
use unisic_i18n::{arg, tr};

mod defs;
pub mod filename;
pub mod foreign;
pub mod ini;
pub mod icons;
pub mod themes;
pub use defs::DEFS;
pub use serde_json::Value;

/// The setting `imageNote` as unisic-kit last saw it, for the encoders, which run on any
/// thread and are handed no settings.
pub static IMAGE_NOTE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// The one line of metadata a file of ours carries, for whoever goes looking for more.
pub const NOTE: &str = "Searching for metadata? No chance thanks to unisic.app";

/// `NOTE` as a GIF's comment block and the byte that ends the file: it goes in place of that byte.
pub fn gif_note() -> Vec<u8> {
    [&[0x21, 0xFE, NOTE.len() as u8], NOTE.as_bytes(), &[0, 0x3B]].concat()
}

/// The flag in a WebP's VP8X header that says an EXIF chunk follows.
pub const WEBP_EXIF: u8 = 0x08;

/// `NOTE` as the EXIF chunk that ends a WebP.
pub fn webp_note() -> Vec<u8> {
    // Little-endian TIFF, one directory at 8 with one entry: ImageDescription, ASCII, the
    // text at 26 and its closing zero.
    let mut exif = b"II*\0\x08\0\0\0\x01\0\x0E\x01\x02\0".to_vec();
    exif.extend((NOTE.len() as u32 + 1).to_le_bytes());
    exif.extend(26u32.to_le_bytes());
    exif.extend([0; 4]);
    exif.extend(NOTE.as_bytes());
    exif.push(0);
    let mut chunk = [&b"EXIF"[..], &(exif.len() as u32).to_le_bytes(), &exif].concat();
    if exif.len() % 2 == 1 {
        chunk.push(0);
    }
    chunk
}

/// What a setting holds, with its default.
pub enum Kind {
    Bool(bool),
    /// Default, then the lowest and highest value a setter keeps.
    Int(i32, i32, i32),
    /// The default is computed: some are folders of this machine.
    Str(fn() -> String),
    /// A list of strings, empty by default.
    List,
}

pub struct Def {
    /// The original's property name, and the key in a settings file.
    pub name: &'static str,
    /// The original's QSettings key, which an old export may use instead.
    pub key: &'static str,
    pub kind: Kind,
}

impl Def {
    pub fn default(&self) -> Value {
        match self.kind {
            Kind::Bool(b) => b.into(),
            Kind::Int(n, ..) => n.into(),
            Kind::Str(f) => f().into(),
            Kind::List => Value::Array(vec![]),
        }
    }

    /// `v` as this setting stores it, or None when it is not a value of its kind.
    /// Lenient the way QVariant is, since an import may carry "true" or "30".
    fn coerce(&self, v: &Value) -> Option<Value> {
        Some(match self.kind {
            Kind::Bool(_) => match v {
                Value::Bool(b) => *b,
                Value::Number(n) => n.as_f64()? != 0.,
                Value::String(s) if s == "true" || s == "1" => true,
                Value::String(s) if s == "false" || s == "0" => false,
                _ => return None,
            }
            .into(),
            Kind::Int(_, lo, hi) => {
                let n = match v {
                    Value::Number(n) => n.as_f64()?,
                    Value::String(s) => s.trim().parse().ok()?,
                    Value::Bool(b) => *b as i32 as f64,
                    _ => return None,
                };
                (n.round() as i64).clamp(lo as i64, hi as i64).into()
            }
            Kind::Str(_) => match v {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                _ => return None,
            }
            .into(),
            Kind::List => match v {
                Value::Array(a) => a.iter().filter_map(|s| s.as_str().map(Value::from)).collect(),
                Value::String(s) if s.is_empty() => vec![],
                Value::String(s) => vec![s.clone().into()],
                _ => return None,
            }
            .into(),
        })
    }
}

fn def(name: &str) -> Option<&'static Def> {
    DEFS.iter().find(|d| d.name == name)
}

macro_rules! settings {
    ($($kind:ident $get:ident $set:ident $name:literal $key:literal $(= $def:expr $(, $range:expr)?)?;)*) => {
        pub static DEFS: &[Def] = &[$(Def { name: $name, key: $key, kind: kind!($kind $($def $(, $range)?)?) }),*];
        impl Settings {
            $(accessor!($kind $get $set $name $key);)*
        }
    };
}

macro_rules! kind {
    (bool $d:expr) => {
        Kind::Bool($d)
    };
    (int $d:expr, $r:expr) => {
        Kind::Int($d, *$r.start(), *$r.end())
    };
    (str $d:expr) => {
        Kind::Str(|| $d.into())
    };
    (list) => {
        Kind::List
    };
}

macro_rules! accessor {
    (bool $get:ident $set:ident $name:literal $key:literal) => {
        #[doc = concat!("`", $name, "`, the original's `", $key, "`.")]
        pub fn $get(&self) -> bool {
            self.value($name).as_bool().unwrap_or_default()
        }
        pub fn $set(&mut self, v: bool) -> bool {
            self.set($name, v.into())
        }
    };
    (int $get:ident $set:ident $name:literal $key:literal) => {
        #[doc = concat!("`", $name, "`, the original's `", $key, "`.")]
        pub fn $get(&self) -> i32 {
            self.value($name).as_i64().unwrap_or_default() as i32
        }
        pub fn $set(&mut self, v: i32) -> bool {
            self.set($name, v.into())
        }
    };
    (str $get:ident $set:ident $name:literal $key:literal) => {
        #[doc = concat!("`", $name, "`, the original's `", $key, "`.")]
        pub fn $get(&self) -> String {
            self.value($name).as_str().unwrap_or_default().to_owned()
        }
        pub fn $set(&mut self, v: &str) -> bool {
            self.set($name, v.into())
        }
    };
    (list $get:ident $set:ident $name:literal $key:literal) => {
        #[doc = concat!("`", $name, "`, the original's `", $key, "`.")]
        pub fn $get(&self) -> Vec<String> {
            self.value($name).as_array().into_iter().flatten().filter_map(|s| s.as_str().map(String::from)).collect()
        }
        pub fn $set(&mut self, v: Vec<String>) -> bool {
            self.set($name, v.into())
        }
    };
}
pub(crate) use {accessor, kind, settings};

pub const OCR_DEFAULT_ENGINE: &str = "paddle";

/// ExternalActionRunner's bounds for `externalActionTimeoutSec`.
pub const EXTERNAL_ACTION_TIMEOUT_MIN_SEC: i32 = 10;
pub const EXTERNAL_ACTION_TIMEOUT_MAX_SEC: i32 = 3600;

fn user_dir(env: &str, dir: Option<PathBuf>, fallback: &str) -> String {
    let dir = match std::env::var_os(env) {
        Some(dir) => dir.into(),
        None => dir.or_else(|| dirs::home_dir().map(|h| h.join(fallback))).unwrap_or_default().join("Unisic"),
    };
    dir.to_string_lossy().into_owned()
}

/// ~/Pictures/Unisic, as the original's; UNISIC_PICTURES when set.
pub fn default_save_dir() -> String {
    user_dir("UNISIC_PICTURES", dirs::picture_dir(), "Pictures")
}

/// QStandardPaths::PicturesLocation, the home folder where there is none: where the
/// original's picture dialogs start.
pub fn pictures_dir() -> PathBuf {
    dirs::picture_dir().or_else(dirs::home_dir).unwrap_or_default()
}

/// ~/Videos/Unisic; UNISIC_VIDEOS when set.
pub fn default_video_save_dir() -> String {
    user_dir("UNISIC_VIDEOS", dirs::video_dir(), "Videos")
}

/// Where the settings file, the upload servers and the themes folder live: the original
/// app's config folder (unisic_log::paths).
pub fn config_dir() -> PathBuf {
    unisic_log::paths::config_dir()
}

/// What the original's Settings constructor does to `conf` before anything reads it,
/// for a file this build opens first: an empty one takes the settings of the old
/// `Unisic` folder, and the welcome flow is decided once, off for anyone who used the
/// app before, on for a new one.
// ponytail: its fold of "app/" and "%General" groups and the themesSeeded flag are
// left out; no file has them unless an old dev build of the original wrote it and no
// later original ran since. Add them here if one turns up.
pub fn adopt_original(conf: &Path) {
    let keys = || fs::read_to_string(conf).map(|text| ini::read(&text)).unwrap_or_default();
    // Elsewhere the old folder's name differs only in case, so it is the same folder.
    #[cfg(target_os = "linux")]
    if let Some(legacy) = conf.parent().and_then(Path::parent).map(|c| c.join("Unisic").join("unisic.conf"))
        && legacy.is_file()
        && keys().is_empty()
    {
        let _lock = lock::take(conf);
        let copied = conf.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| fs::copy(&legacy, conf));
        if let Err(e) = copied {
            eprintln!("unisic: {}: {e}", legacy.display());
        }
    }
    let keys = keys();
    if keys.contains_key("General/showWelcome") {
        return;
    }
    // Written either way: a new user's first session writes other settings, and the
    // next start would take them for someone who used the app before. 0.7.4 dev builds
    // of the original wrote it inverted, as welcomeSeen.
    let seen = !keys.is_empty() && keys.get("General/welcomeSeen").is_none_or(|v| v != "false");
    // Straight into the file: a setting equal to its default is never saved.
    let _lock = lock::take(conf);
    let written = conf.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| {
        let text = fs::read_to_string(conf).or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(String::new()) } else { Err(e) })?;
        write_private(conf, &ini::set(&text, "showWelcome", &ini::value(&(!seen).into())))
    });
    if let Err(e) = written {
        eprintln!("unisic: {}: {e}", conf.display());
    }
}

/// VideoQuality.h percentFromCrf: old exports carry the raw CRF as `video/quality`.
pub fn percent_from_crf(crf: i64) -> i64 {
    const WORST: i64 = 40;
    ((WORST - crf.clamp(0, WORST)) * 100 + WORST / 2) / WORST
}

pub struct Settings {
    path: PathBuf,
    // Only what was set; a getter falls back to the default. Keys this build does not
    // know are never read: they stay in the file as they are.
    values: Map<String, Value>,
    // The names set since the file was read or written: all that a save puts over it.
    changed: BTreeSet<String>,
    problem: Option<String>,
    // The file on disk could not be read: never write over it.
    locked: bool,
}

/// What an import did.
#[derive(Debug, Default, PartialEq)]
pub struct Imported {
    pub applied: usize,
    /// Keys of the file that name no setting, or carry a value of the wrong kind.
    pub skipped: Vec<String>,
    /// The file switched the after-capture command on or changed it, so it was
    /// switched off again: a command from somebody else's file must be reviewed first.
    pub action_disarmed: bool,
    /// The file's upload servers, for the uploads store to take in place of its own.
    pub destinations: Option<Vec<Value>>,
}

impl Settings {
    /// The settings of `unisic.conf` in [`config_dir`].
    pub fn load() -> Self {
        Self::open(config_dir().join("unisic.conf"))
    }

    /// The defaults, kept nowhere: for code that runs with no settings file at hand.
    pub fn defaults() -> Self {
        let problem = Some("no settings file is in use".into());
        Self { path: PathBuf::new(), values: Map::new(), changed: BTreeSet::new(), problem, locked: true }
    }

    pub fn open(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let mut s = Self { path, values: Map::new(), changed: BTreeSet::new(), problem: None, locked: false };
        match fs::read_to_string(&s.path) {
            Ok(text) => {
                s.take(&ini::read(&text));
                s.changed.clear();
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            // The original's file too: whatever is wrong with it, it stays as it is.
            Err(e) => {
                s.locked = true;
                s.problem = Some(format!("cannot read {}: {e}", s.path.display()));
            }
        }
        if s.problem.is_none() {
            // QSettings reports an unwritable file only on a write; ask now, so the
            // page can say that changes will be lost before any are made.
            let probe = s.path.with_extension("probe");
            let wrote = s.path.parent().map_or(Ok(()), fs::create_dir_all).and_then(|_| fs::write(&probe, "1"));
            let _ = fs::remove_file(&probe);
            if let Err(e) = wrote {
                s.problem = Some(format!("cannot write {}: {e}", s.path.display()));
            }
        }
        if let Some(p) = &s.problem {
            eprintln!("settings are not persisting: {p}");
        }
        s
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Why changes will not survive this run, if they will not.
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// Whether a change waits for [`Settings::save`].
    pub fn dirty(&self) -> bool {
        !self.changed.is_empty()
    }

    /// The value of the setting named `name` (a property name of the original), the
    /// default when none was set; None when there is no such setting.
    pub fn get(&self, name: &str) -> Option<Value> {
        let d = def(name)?;
        let v = self.values.get(name).and_then(|v| d.coerce(v)).unwrap_or_else(|| d.default());
        // The original on Windows keeps a folder or file with forward slashes; a URL and
        // a resource (":/resources/icons/...") stay.
        let path = ["Directory", "Path", "Folder"].iter().any(|end| name.ends_with(end));
        Some(match v {
            Value::String(p) if cfg!(windows) && path && !p.contains("://") && !p.starts_with(':') => Value::String(p.replace('/', "\\")),
            v => v,
        })
    }

    fn value(&self, name: &str) -> Value {
        self.get(name).unwrap_or_default()
    }

    /// Sets the setting named `name`, a number clamped to its range. False when the
    /// value is what it already was, the name is unknown or `v` is of another kind.
    pub fn set(&mut self, name: &str, v: Value) -> bool {
        let Some(v) = def(name).and_then(|d| d.coerce(&v)) else { return false };
        if self.get(name).as_ref() == Some(&v) {
            return false;
        }
        self.values.insert(name.to_owned(), v);
        self.changed.insert(name.to_owned());
        true
    }

    /// Stores the value in force, so that a build with another default keeps it.
    pub fn pin(&mut self, name: &str) -> bool {
        if self.values.contains_key(name) {
            return false;
        }
        let Some(v) = self.get(name) else { return false };
        self.values.insert(name.to_owned(), v);
        self.changed.insert(name.to_owned())
    }

    /// Writes the file, through a temporary one so a crash leaves the old file whole.
    /// As QSettings::sync does, only what was set here goes over what the file holds:
    /// another process may have written it since (the original app, `--import-settings`
    /// beside a running app), and its values are in force after a restart.
    pub fn save(&mut self) -> io::Result<()> {
        if self.locked {
            return Err(io::Error::other(self.problem.clone().unwrap_or_default()));
        }
        // ponytail: after 3 s of a lock that is not stale, written regardless, as before.
        let _lock = lock::take(&self.path);
        let mut text = match fs::read_to_string(&self.path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            read => read?,
        };
        for name in &self.changed {
            let (Some(d), Some(v)) = (def(name), self.values.get(name)) else { continue };
            text = ini::set(&text, d.key, &ini::value(v));
        }
        let done = write_private(&self.path, &text);
        self.problem = done.as_ref().err().map(|e| format!("cannot write {}: {e}", self.path.display()));
        if done.is_ok() {
            self.changed.clear();
        }
        done
    }

    /// Writes every setting with its value in force, defaults included, so the file
    /// gives this setup on any machine, and `destinations`, the upload servers (left
    /// out when Null). `.json` is added to a path without it. Returns the path written.
    pub fn export(&self, path: &Path, destinations: Value) -> Result<PathBuf, String> {
        if path.as_os_str().is_empty() {
            return Err(tr("No file selected").into());
        }
        let mut path = path.to_owned();
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) {
            path.as_mut_os_string().push(".json");
        }
        let mut all: Map<String, Value> = DEFS.iter().map(|d| (d.name.to_owned(), self.value(d.name))).collect();
        // The top server is the active one; the import moves the one this names up.
        if let Some(top) = destinations.get(0).and_then(|d| d.get("name")).filter(|n| n.is_string()) {
            all.insert("activeDestination".into(), top.clone());
        }
        match write_private(&path, &document(all, destinations)) {
            Ok(()) => Ok(path),
            Err(e) => Err(format!("{}: {e}", arg(tr("Cannot write %1"), &[&path.display()]))),
        }
    }

    /// Takes the settings a file names and leaves the rest. The caller saves.
    pub fn import(&mut self, path: &Path) -> Result<Imported, String> {
        let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", arg(tr("Cannot read %1"), &[&path.display()])))?;
        let (file, destinations) = parse(&text).map_err(|_| tr("Not a Unisic settings file").to_owned())?;
        Ok(Imported { destinations, ..self.import_values(&file) })
    }

    /// `import` of settings already read: names, or the original's QSettings keys.
    pub fn import_values(&mut self, file: &Map<String, Value>) -> Imported {
        let (armed, command) = (self.external_action_enabled(), self.external_action_command());
        let mut done = self.take(file);
        if self.external_action_enabled() && (!armed || self.external_action_command() != command) {
            self.set_external_action_enabled(false);
            done.action_disarmed = true;
        }
        done
    }

    // The settings `file` names, by name or QSettings key, with the original's own
    // conversions of older keys.
    fn take(&mut self, file: &Map<String, Value>) -> Imported {
        let mut done = Imported::default();
        for (k, v) in file {
            // Old exports name a setting by its QSettings key, the General ones under
            // a "general" group the original has since folded to the top level.
            let raw = k.strip_prefix("general/").or_else(|| k.strip_prefix("General/")).unwrap_or(k);
            let (name, v) = match DEFS.iter().find(|d| d.name == k || (k.contains('/') && d.key == raw)) {
                Some(d) => (d.name, v.clone()),
                None if raw == "video/quality" && !file.contains_key("video/qualityPercent") => {
                    ("videoQualityPercent", v.as_i64().or_else(|| v.as_str()?.trim().parse().ok()).map(percent_from_crf).into())
                }
                None => {
                    done.skipped.push(k.clone());
                    continue;
                }
            };
            match def(name).and_then(|d| d.coerce(&v)) {
                Some(v) => {
                    self.set(name, v);
                    done.applied += 1;
                }
                None => done.skipped.push(k.clone()),
            }
        }
        // As the original's first run over an old config: languages picked by hand
        // mean automatic detection was never on.
        let has = |a: &str, b: &str| file.contains_key(a) || file.contains_key(b);
        if has("ocr/languages", "ocrLanguages") && !has("ocr/autoLanguage", "ocrAutoLanguage") {
            self.set_ocr_auto_language(false);
        }
        done
    }

    /// The settings of an export file's text, by name; None when it is not one.
    pub fn exported(text: &str) -> Option<Map<String, Value>> {
        parse(text).ok().map(|(values, _)| values)
    }
}

impl Drop for Settings {
    fn drop(&mut self) {
        if self.dirty()
            && let Err(e) = self.save()
        {
            unisic_log::error(format_args!("settings were not saved: {e}"));
        }
    }
}

fn document(settings: Map<String, Value>, destinations: Value) -> String {
    let mut root = serde_json::json!({ "app": "unisic", "version": 1, "settings": settings });
    if !destinations.is_null() {
        root["destinations"] = destinations;
    }
    serde_json::to_string_pretty(&root).unwrap_or_default() + "\n"
}

type Parsed = (Map<String, Value>, Option<Vec<Value>>);

fn parse(text: &str) -> Result<Parsed, String> {
    let mut root: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if root["app"] != "unisic" {
        return Err("no \"app\": \"unisic\"".into());
    }
    let destinations = match root["destinations"].take() {
        Value::Array(list) => Some(list),
        _ => None,
    };
    match root["settings"].take() {
        Value::Object(s) => Ok((s, destinations)),
        Value::Null => Ok((Map::new(), destinations)),
        _ => Err("\"settings\" is not an object".into()),
    }
}

// Owner-only: the file can hold an API key. A short write (disk full) must not pass
// for a saved file, so the bytes go to a temporary file that then takes the name.
fn write_private(path: &Path, text: &str) -> io::Result<()> {
    use io::Write;
    // A link (a dotfiles checkout) is written through, as QSaveFile does: renaming over
    // it would put a plain file where the link was.
    let resolved = fs::canonicalize(path);
    let path = resolved.as_deref().unwrap_or(path);
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dir)?;
    }
    // Per process: the app and its command line may save at the same moment.
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    // The mode applies only to a file made now: a leftover keeps whatever mode it has.
    let _ = fs::remove_file(&tmp);
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = options.open(&tmp).and_then(|mut f| {
        f.write_all(text.as_bytes())?;
        f.sync_all()
    });
    let done = written.and_then(|_| fs::rename(&tmp, path));
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done
}

#[cfg(test)]
mod tests;
