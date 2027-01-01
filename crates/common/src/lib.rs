//! Shared by the loader and the launcher. Every setting is a file under Endcord's home that the loader watches, so
//! editing a file by hand works the same as flipping a switch in Discord.
//!
//! ```text
//! %APPDATA%\EndcordPhoenix\
//!   config.json          plugins on/off, updates                    (Discord's Endcord pages write, loader reads)
//!   plugins\<id>.js      plugins the user added                     (the user puts them there, loader reads)
//!   settings\<id>.json   each plugin's settings                     (both write)
//!   storage\<id>.json    each plugin's own data                     (loader writes)
//!   status.json          what the loader found, hooked and runs     (loader writes, launcher prints)
//!   crash.json           a fault inside a feature, until next start (loader writes, loader reads)
//!   guard.json           crash strikes per Discord build            (loader writes, Endcord page and launcher clear)
//!   logs\endcord.log     the loader's log                           (loader writes)
//!   cache\               locator results per Discord build          (loader)
//!   updates\             the last update check and a staged update  (launcher)
//! ```
//!
//! On Linux the home is `~/.local/share/EndcordPhoenix`, on macOS `~/Library/Application Support/EndcordPhoenix`.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub mod activity;
pub mod backup;
pub mod boot;
pub mod guard;
pub mod i18n;
pub mod p256;
pub mod page;
pub mod pe;
pub mod plugin_catalog;
pub mod plugin_ui;
pub mod privacy_data;
#[cfg(feature = "protected-data-experiment")]
pub mod protected_data;
pub mod sha256;
pub mod snapshot;
pub mod tab;
pub mod update;

/// Discord builds this Endcord was checked against with endcord-check before release (`scan::fingerprint`)
pub const TESTED_BUILDS: &[&str] =
    &["cd130163-21f0d000-21f0b8cc", "cd130163-21f0d000-21f07647", "489db426-23ca9000-23ca8379", "160c25f4dff7cc0a1971f87e", "b5402cd09db8769e8eb0cf02"];

/// The product's name, as people read it
pub const NAME: &str = "Endcord Phoenix";

/// Overrides where Endcord keeps its files; the launcher passes it on to Discord
pub const HOME_VARIABLE: &str = "ENDCORD_HOME";

/// The loader's file name on this platform
#[cfg(windows)]
pub const LOADER_FILE: &str = "endcord.dll";
#[cfg(target_vendor = "apple")]
pub const LOADER_FILE: &str = "libendcord.dylib";
#[cfg(not(any(windows, target_vendor = "apple")))]
pub const LOADER_FILE: &str = "libendcord.so";

/// The variable the dynamic loader preloads libraries from, and what separates them in it. ld.so also splits on spaces.
#[cfg(target_vendor = "apple")]
pub const PRELOAD: (&str, &[u8]) = ("DYLD_INSERT_LIBRARIES", b":");
#[cfg(not(target_vendor = "apple"))]
pub const PRELOAD: (&str, &[u8]) = ("LD_PRELOAD", b": ");

fn preload_entries(list: &[u8]) -> impl Iterator<Item = &[u8]> {
    list.split(|byte| PRELOAD.1.contains(byte)).filter(|entry| !entry.is_empty())
}

fn file_name(path: &[u8]) -> &[u8] {
    path.rsplit(|&byte| byte == b'/').next().unwrap_or(path)
}

/// A preload list with `library` last. Another library of the same file name is dropped, so only one loader runs.
pub fn preload_with(list: &[u8], library: &[u8]) -> Vec<u8> {
    let mut kept: Vec<&[u8]> = preload_entries(list).filter(|entry| file_name(entry) != file_name(library)).collect();
    kept.push(library);
    kept.join(&b':')
}

/// A preload list without the libraries named `file`, or None when it has none
pub fn preload_without(list: &[u8], file: &str) -> Option<Vec<u8>> {
    let kept: Vec<&[u8]> = preload_entries(list).filter(|entry| file_name(entry) != file.as_bytes()).collect();
    (kept.len() != preload_entries(list).count()).then(|| kept.join(&b':'))
}

/// Endcord's folder under `%APPDATA%`, and the one releases before the rename used
const HOME_FOLDER: &str = "EndcordPhoenix";
const OLD_HOME_FOLDER: &str = "EndcordNative";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub root: PathBuf,
}

impl Paths {
    /// `ENDCORD_HOME`, else `EndcordPhoenix` in the platform's [`data_folder`]. A pre-rename `EndcordNative` there is
    /// moved first so settings and plugins carry over.
    pub fn discover() -> Self {
        let root = std::env::var_os(HOME_VARIABLE).map(PathBuf::from).unwrap_or_else(|| {
            let appdata = data_folder(std::env::consts::OS, |name| std::env::var_os(name).map(PathBuf::from));
            let root = appdata.join(HOME_FOLDER);
            let old = appdata.join(OLD_HOME_FOLDER);
            if !root.exists() && old.is_dir() {
                _ = fs::rename(&old, &root);
            }
            root
        });
        Self { root }
    }

    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn config(&self) -> PathBuf {
        self.root.join("config.json")
    }

    pub fn status(&self) -> PathBuf {
        self.root.join("status.json")
    }

    pub fn plugins(&self) -> PathBuf {
        self.root.join("plugins")
    }

    pub fn settings(&self, plugin: &str) -> PathBuf {
        self.root.join("settings").join(format!("{plugin}.json"))
    }

    pub fn storage(&self, plugin: &str) -> PathBuf {
        self.root.join("storage").join(format!("{plugin}.json"))
    }

    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }

    pub fn log(&self) -> PathBuf {
        self.logs().join("endcord.log")
    }

    pub fn cache(&self) -> PathBuf {
        self.root.join("cache")
    }

    pub fn crash(&self) -> PathBuf {
        self.root.join("crash.json")
    }

    pub fn guard(&self) -> PathBuf {
        self.root.join("guard.json")
    }

    /// Present while a start hasn't proved good: see [`boot`]
    pub fn starting(&self) -> PathBuf {
        self.root.join("starting.json")
    }

    /// The plugins running at the last start that stayed up
    pub fn last_good(&self) -> PathBuf {
        self.root.join("last-good.json")
    }
}

/// Where `os` keeps per-user app data: `%APPDATA%`, `~/Library/Application Support`, or `$XDG_DATA_HOME` falling back
/// to `~/.local/share`. The current folder when the variable it needs is missing.
pub fn data_folder(os: &str, var: impl Fn(&str) -> Option<PathBuf>) -> PathBuf {
    let folder = match os {
        "windows" => var("APPDATA"),
        "macos" | "ios" => var("HOME").map(|home| home.join("Library").join("Application Support")),
        _ => var("XDG_DATA_HOME").filter(|path| path.has_root()).or_else(|| var("HOME").map(|home| home.join(".local").join("share"))),
    };
    folder.unwrap_or_else(|| PathBuf::from("."))
}

/// The newest official versioned Windows Phoenix executable under `local_appdata`, preferring Stable, then Canary,
/// then PTB, then Development, and falling back to the older standalone `DiscordPhoenix\app\Discord.exe`.
pub fn windows_phoenix_exe(local_appdata: &Path) -> Option<PathBuf> {
    for (folder, exe) in
        [("Discord", "Discord.exe"), ("DiscordCanary", "DiscordCanary.exe"), ("DiscordPTB", "DiscordPTB.exe"), ("DiscordDevelopment", "DiscordDevelopment.exe")]
    {
        let Ok(entries) = fs::read_dir(local_appdata.join(folder)) else { continue };
        let mut versions: Vec<(update::Version, String, PathBuf)> = entries
            .flatten()
            .filter_map(|entry| {
                let dir = entry.path();
                let name = dir.file_name()?.to_str()?.to_owned();
                let version = update::Version::parse(name.strip_prefix("phoenix-")?)?;
                let candidate = dir.join(exe);
                candidate.is_file().then_some((version, name, candidate))
            })
            .collect();
        versions.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        if let Some((_, _, newest)) = versions.pop() {
            return Some(newest);
        }
    }
    let legacy = local_appdata.join("DiscordPhoenix").join("app").join("Discord.exe");
    legacy.is_file().then_some(legacy)
}

/// Writes through a temporary file and a rename so readers never see half a file. Each write gets its own temporary
/// file so two threads can't rename each other's half-written one into place.
pub fn write_atomic(path: &Path, contents: &[u8]) -> io::Result<()> {
    static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
        restrict_dir(parent);
    }
    let write = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let temporary = path.with_extension(format!("{}.{write}.tmp", std::process::id()));
    // Set owner-only permissions at creation, not after writing potentially sensitive bytes.
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary)?;
    use std::io::Write;
    if let Err(error) = file.write_all(contents) {
        drop(file);
        _ = fs::remove_file(&temporary);
        return Err(error);
    }
    drop(file);
    restrict_file(&temporary);
    fs::rename(&temporary, path).inspect_err(|_| _ = fs::remove_file(&temporary))
}

/// Restricts an Endcord data directory to owner-only (`0700`) on Unix
#[cfg(unix)]
pub fn restrict_dir(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink()) {
        _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
    }
}

#[cfg(not(unix))]
pub fn restrict_dir(_path: &Path) {}

/// Restricts an Endcord data file (config, storage, logs, status) to owner-only (`0600`) on Unix
#[cfg(unix)]
pub fn restrict_file(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file() && !meta.file_type().is_symlink()) {
        _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
}

#[cfg(not(unix))]
pub fn restrict_file(_path: &Path) {}

/// Approved generic HTTPS endpoint for each built-in that uses the network bridge.
pub fn plugin_fetch_host(id: &str) -> Option<&'static str> {
    match id {
        "clear-urls" | "custom-profile" => Some("raw.githubusercontent.com"),
        "translate" => Some("translate.googleapis.com"),
        "global-badges" => Some("badges.equicord.org"),
        _ => None,
    }
}

/// Restrict URL schemes given to the OS shell. Game launcher schemes are explicitly supported by HopOn.
pub fn link_allowed(url: &str) -> bool {
    if url.len() > 2000 || url.chars().any(|c| c.is_control() || c.is_whitespace() || c == '\\') {
        return false;
    }
    let Some((scheme, rest)) = url.split_once("://") else { return false };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    !authority.is_empty()
        && !authority.contains('@')
        && ["https", "http", "steam", "com.epicgames.launcher"].iter().any(|allowed| scheme.eq_ignore_ascii_case(allowed))
}

/// Strips common tracking query parameters (`utm_*`, `fbclid`, `gclid`, `si`, `igsh`, etc.) from an HTTP(S) URL
/// while keeping non-tracking parameters and any `#fragment` intact.
pub fn strip_url_tracking(url: &str) -> String {
    let lower = url.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return url.to_owned();
    }
    let (before_frag, frag) = match url.split_once('#') {
        Some((b, f)) => (b, Some(f)),
        None => (url, None),
    };
    let Some((base, query)) = before_frag.split_once('?') else {
        return url.to_owned();
    };
    let kept: Vec<&str> = query
        .split('&')
        .filter(|pair| {
            if pair.is_empty() {
                return false;
            }
            let key = pair.split('=').next().unwrap_or("").to_ascii_lowercase();
            !(key.starts_with("utm_")
                || matches!(
                    key.as_str(),
                    "fbclid"
                        | "gclid"
                        | "dclid"
                        | "msclkid"
                        | "yclid"
                        | "si"
                        | "igsh"
                        | "igshid"
                        | "mc_cid"
                        | "mc_eid"
                        | "ref_src"
                        | "ref_url"
                        | "spm"
                        | "_hsenc"
                        | "_hsmi"
                        | "mkt_tok"
                        | "s_cid"
                        | "vero_id"
                        | "oly_enc_id"
                        | "oly_anon_id"
                ))
        })
        .collect();
    let mut out = base.to_owned();
    if !kept.is_empty() {
        out.push('?');
        out.push_str(&kept.join("&"));
    }
    if let Some(frag) = frag {
        out.push('#');
        out.push_str(frag);
    }
    out
}

/// A JSON file's bytes without the byte-order mark Notepad may put first, which serde_json doesn't take
pub fn without_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)
}

/// Keeps a file that isn't a JSON object (broken by hand editing) as `<name>.unreadable` before defaults are written
/// over it
pub fn keep_unreadable(path: &Path) {
    let Ok(bytes) = fs::read(path) else { return };
    if !matches!(serde_json::from_slice::<serde_json::Value>(without_bom(&bytes)), Ok(serde_json::Value::Object(_))) {
        keep_copy(path);
    }
}

/// `T` from a JSON object, keeping every field that reads as its type and the default for the rest. A field that is an
/// object (the plugins that are on) keeps the entries that parse. None unless it's an object.
fn field_by_field<T: Default + Serialize + serde::de::DeserializeOwned>(bytes: &[u8]) -> Option<T> {
    use serde_json::{Map, Value};

    let reads = |kept: &Map<String, Value>, key: &str, value: Value| {
        let mut tried = kept.clone();
        tried.insert(key.to_owned(), value);
        serde_json::from_value::<T>(Value::Object(tried)).is_ok()
    };
    let Value::Object(read) = serde_json::from_slice(bytes).ok()? else { return None };
    let Value::Object(mut kept) = serde_json::to_value(T::default()).ok()? else { return None };
    for (key, value) in read {
        if reads(&kept, &key, value.clone()) {
            kept.insert(key, value);
        } else if let Value::Object(entries) = value {
            let mut good = Map::new();
            for (name, entry) in entries {
                let mut with = good.clone();
                with.insert(name.clone(), entry.clone());
                if reads(&kept, &key, Value::Object(with)) {
                    good.insert(name, entry);
                }
            }
            if reads(&kept, &key, Value::Object(good.clone())) {
                kept.insert(key, Value::Object(good));
            }
        }
    }
    serde_json::from_value(Value::Object(kept)).ok()
}

/// Copies a file to `<name>.unreadable`, over an older copy
fn keep_copy(path: &Path) {
    let mut kept = path.as_os_str().to_owned();
    kept.push(".unreadable");
    if let Ok(bytes) = fs::read(path) {
        _ = write_atomic(&PathBuf::from(kept), &bytes);
    }
}

/// A plugin id is a file name: lowercase letters, digits and dashes
pub fn valid_plugin_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') && !id.starts_with('-')
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub language: i18n::Language,
    /// Plugin id to on/off. A plugin not listed is off.
    pub plugins: BTreeMap<String, bool>,
    /// The Discord.exe to start, if not the usual Phoenix install
    pub discord: Option<String>,
    /// Where to look for updates, `owner/name` on GitHub; none means `update::DEFAULT_REPOSITORY`
    pub update_repository: Option<String>,
    /// Offer pre-releases as updates too
    pub prerelease_updates: bool,
    /// Look for an update, and install it, each time `endcord-launch` starts Discord
    pub auto_update: bool,
    /// Start Discord with Endcord at Windows sign-in, through a Run entry for `endcord-launch` that the loader keeps
    pub start_on_login: bool,
    /// Minimize the window when started that way
    pub start_minimized: bool,
    /// Where the Endcord Settings group sits in Discord's settings sidebar
    pub settings_location: SettingsLocation,
    /// Write event metadata and request decisions to the log
    pub debug_log: bool,
    /// Optional maximum age for retained log lines.
    pub log_retention: LogRetention,
    /// Keep plugin storage in memory for the entire next client session, leaving saved files alone.
    pub session_only_storage: bool,
    /// Log where Discord crashes, from the next start (`ENDCORD_CRASH_PROBE` does the same)
    pub crash_probe: bool,
    /// A version gone back from, never offered again (a newer one is)
    pub skip_version: Option<String>,
    /// Plugins installed from a link, by id, to update from it
    pub plugin_links: BTreeMap<String, String>,
    /// User-approved SHA-256 by third-party plugin id; exact bytes only.
    pub plugin_approvals: BTreeMap<String, String>,
    /// User-confirmed capabilities for the exact approved third-party source.
    pub plugin_permission_approvals: BTreeMap<String, Vec<String>>,
    pub plugin_network_approvals: BTreeMap<String, Vec<String>>,
    /// Block Discord's native `/science`, `/metrics`, `/track`, and crash-report telemetry requests
    pub block_telemetry: bool,
    /// Strip tracking parameters (`utm_*`, `fbclid`, `si`, etc.) from links opened in the browser
    pub clean_links: bool,
    /// Block all external network requests made by Endcord itself (updates, plugin `net.fetch`, remote sounds)
    pub offline_mode: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            plugins: BTreeMap::new(),
            discord: None,
            update_repository: None,
            prerelease_updates: false,
            auto_update: false,
            start_on_login: false,
            language: i18n::Language::default(),
            start_minimized: false,
            settings_location: SettingsLocation::default(),
            debug_log: false,
            log_retention: LogRetention::default(),
            session_only_storage: false,
            crash_probe: false,
            skip_version: None,
            plugin_links: BTreeMap::new(),
            plugin_approvals: BTreeMap::new(),
            plugin_permission_approvals: BTreeMap::new(),
            plugin_network_approvals: BTreeMap::new(),
            block_telemetry: true,
            clean_links: true,
            offline_mode: false,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LogRetention {
    #[default]
    SizeOnly,
    Day,
    Week,
    Month,
}

impl LogRetention {
    pub const ALL: [Self; 4] = [Self::SizeOnly, Self::Day, Self::Week, Self::Month];

    pub fn label(self) -> &'static str {
        match self {
            Self::SizeOnly => "Size limit only",
            Self::Day => "1 day",
            Self::Week => "7 days",
            Self::Month => "30 days",
        }
    }

    pub fn age(self) -> Option<std::time::Duration> {
        let days = match self {
            Self::SizeOnly => return None,
            Self::Day => 1,
            Self::Week => 7,
            Self::Month => 30,
        };
        Some(std::time::Duration::from_secs(days * 86_400))
    }
}

/// Where the Endcord Settings group goes among the sidebar groups (General, Billing with Nitro, Experience, Games & Apps,
/// then the unheaded one with Developer and Log Out). The choices are Endcord's own. On Phoenix "Below Activity
/// Settings" and "At the very bottom" land in the same place since nothing sits between them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SettingsLocation {
    /// Before every group
    Top,
    #[default]
    #[serde(alias = "aboveBilling")]
    AboveNitro,
    #[serde(alias = "aboveExperience")]
    BelowNitro,
    #[serde(alias = "aboveGames")]
    AboveActivity,
    BelowActivity,
    /// After the other groups, before the last one (Developer, Log Out)
    Bottom,
}

impl SettingsLocation {
    pub const ALL: [SettingsLocation; 6] = [
        SettingsLocation::Top,
        SettingsLocation::AboveNitro,
        SettingsLocation::BelowNitro,
        SettingsLocation::AboveActivity,
        SettingsLocation::BelowActivity,
        SettingsLocation::Bottom,
    ];

    /// The label in the drop-down
    pub fn label(self) -> &'static str {
        match self {
            SettingsLocation::Top => "At the very top",
            SettingsLocation::AboveNitro => "Above the Nitro section",
            SettingsLocation::BelowNitro => "Below the Nitro section",
            SettingsLocation::AboveActivity => "Above Activity Settings",
            SettingsLocation::BelowActivity => "Below Activity Settings",
            SettingsLocation::Bottom => "At the very bottom",
        }
    }

    /// The Discord section ids that mark the group ours goes next to, and whether it goes after that group rather than
    /// before it. No ids means the first place; a group that isn't found means the end.
    pub fn anchor(self) -> (&'static [u8], bool) {
        // Nitro, Billing
        const NITRO: &[u8] = &[0x19, 0x1d];
        // Registered Games, Connected Apps: Phoenix's Games & Apps, where Activity Settings went
        const ACTIVITY: &[u8] = &[0x13, 0x12];
        match self {
            SettingsLocation::Top => (&[], false),
            SettingsLocation::AboveNitro => (NITRO, false),
            SettingsLocation::BelowNitro => (NITRO, true),
            SettingsLocation::AboveActivity => (ACTIVITY, false),
            SettingsLocation::BelowActivity => (ACTIVITY, true),
            // Developer, Log Out
            SettingsLocation::Bottom => (&[0x10, 0x18], false),
        }
    }
}

impl Config {
    /// The config on disk, or the default when there is none. A field of the wrong type (a hand edit, an older
    /// Endcord's format) falls back to its default alone, so one bad value doesn't turn every plugin off.
    pub fn load(paths: &Paths) -> Self {
        let Ok(bytes) = fs::read(paths.config()) else { return Self::default() };
        let bytes = without_bom(&bytes);
        let mut config: Self = serde_json::from_slice(bytes).ok().or_else(|| field_by_field(bytes)).unwrap_or_default();
        config.plugin_links.retain(|_, link| tab::persistable_link(link));
        config
    }

    /// Writes the config; one on disk that doesn't parse is kept as `config.json.unreadable` first
    pub fn save(&self, paths: &Paths) -> io::Result<()> {
        let mut safe = self.clone();
        safe.plugin_links.retain(|_, link| tab::persistable_link(link));
        let json = serde_json::to_vec_pretty(&safe).map_err(io::Error::other)?;
        if fs::read(paths.config()).is_ok_and(|bytes| serde_json::from_slice::<Config>(without_bom(&bytes)).is_err()) {
            keep_copy(&paths.config());
        }
        write_atomic(&paths.config(), &json)
    }

    pub fn enabled(&self, plugin: &str) -> bool {
        self.plugins.get(plugin).copied().unwrap_or(false)
    }

    /// Only run third-party code whose exact bytes the user approved.
    pub fn source_enabled(&self, plugin: &str, source: &str, builtin: bool) -> bool {
        self.enabled(plugin) && (builtin || self.plugin_approvals.get(plugin).is_some_and(|approved| *approved == sha256::hex(source.as_bytes())))
    }

    /// Third-party plugins with declared capabilities need a second, explicit permission review before start.
    pub fn permissions_approved(&self, plugin: &str, permissions: &[String]) -> bool {
        permissions.is_empty()
            || self
                .plugin_permission_approvals
                .get(plugin)
                .is_some_and(|approved| approved.len() == permissions.len() && permissions.iter().all(|permission| approved.contains(permission)))
    }

    pub fn network_hosts_approved(&self, plugin: &str, hosts: &[String]) -> bool {
        tab::valid_network_hosts(hosts)
            && self
                .plugin_network_approvals
                .get(plugin)
                .map_or(hosts.is_empty(), |approved| approved.len() == hosts.len() && hosts.iter().all(|host| approved.contains(host)))
    }

    /// Writes a config with every built-in off when none exists. Returns whether it wrote one.
    pub fn seed_if_missing(paths: &Paths) -> io::Result<bool> {
        if paths.config().exists() {
            return Ok(false);
        }
        let mut config = Config::default();
        for builtin in BUILTIN {
            config.plugins.insert(builtin.id.to_owned(), false);
        }
        config.save(paths)?;
        Ok(true)
    }

    /// Adds new built-ins (off) and moves a renamed built-in's switch to its new id. Returns whether anything changed.
    /// The launcher calls it on every start.
    pub fn sync_builtins(&mut self) -> bool {
        let mut changed = false;
        for (old, new) in RENAMED {
            if let Some(on) = self.plugins.remove(*old) {
                self.plugins.entry((*new).to_owned()).or_insert(on);
                changed = true;
            }
        }
        for builtin in BUILTIN {
            if !self.plugins.contains_key(builtin.id) {
                self.plugins.insert(builtin.id.to_owned(), false);
                changed = true;
            }
        }
        changed
    }
}

/// The state when `ENDCORD_REPORT_ONLY` is set, or where the loader can't hook this platform yet
pub const REPORT_ONLY: &str = "report-only";

/// What the loader reports about itself. The launcher and the Endcord page show it. Nothing decides anything from it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Status {
    /// Discord's process id; the app checks it is still alive before trusting the rest
    pub pid: u32,
    pub loader_version: String,
    /// Unix milliseconds
    pub started_at: u64,
    pub updated_at: u64,
    pub discord: DiscordBuild,
    /// "running", "refused" when the gate kept Endcord out of a build it doesn't know, or [`REPORT_ONLY`]
    pub state: String,
    pub problem: Option<String>,
    pub scan_ms: u64,
    pub from_cache: bool,
    pub locators: Vec<LocatorStatus>,
    pub hooks: Vec<HookStatus>,
    pub plugins: Vec<PluginStatus>,
    pub counters: Counters,
    /// What the crash guard keeps off on this build
    pub tripped: Vec<guard::Tripped>,
    /// Set when this start runs with plugins off after starts that ended early
    pub held: Option<Held>,
}

/// Why plugins are off for this start: see [`boot`]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Held {
    /// Starts in a row that ended early
    pub failed: u32,
    /// Names of the plugins turned on since the last good start
    pub suspects: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DiscordBuild {
    pub path: String,
    /// The PE header's link time, size of image and checksum: what tells two builds apart
    pub fingerprint: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LocatorStatus {
    pub name: String,
    pub found: Option<String>,
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HookStatus {
    pub name: String,
    pub active: bool,
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PluginStatus {
    pub id: String,
    pub name: String,
    pub running: bool,
    pub error: Option<String>,
    /// Errors it logged since Discord started
    pub errors: u32,
    /// How long its last load and start took, in milliseconds
    pub millis: u32,
    /// What its JavaScript runtime holds, in KiB, sampled every half minute
    pub memory_kb: u32,
    /// How long its code has run since it started, in milliseconds, sampled with `memory_kb`
    pub busy_ms: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Counters {
    /// Every gateway frame Discord received
    pub frames: u64,
    /// Events handed to plugins
    pub events: u64,
    pub replaced: u64,
    pub dropped: u64,
}

impl Status {
    pub fn load(paths: &Paths) -> Option<Self> {
        fs::read(paths.status()).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok())
    }

    pub fn save(&self, paths: &Paths) -> io::Result<()> {
        let json = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        write_atomic(&paths.status(), &json)
    }
}

/// A plugin that ships inside Endcord
#[derive(Debug, Clone, Copy)]
pub struct Builtin {
    pub id: &'static str,
    pub source: &'static str,
}

macro_rules! builtin {
    ($($id:literal),* $(,)?) => {
        &[$(Builtin { id: $id, source: include_str!(concat!("../../../plugins/", $id, ".js")) }),*]
    };
}

/// The plugins every install has. A user plugin cannot replace a built-in ID.
#[rustfmt::skip]
pub const BUILTIN: &[Builtin] = builtin![
    "anonymise-file-names",
    "anti-snitch",
    "at-someone",
    "attachment-facts",
    "auto-vaporwave",
    "block-keywords",
    "blur-nsfw",
    "bold-text",
    "bypass-status",
    "calculator",
    "category-directory",
    "channel-details",
    "clap-text",
    "clear-urls",
    "client-side-block",
    "color-blend",
    "color-contrast",
    "color-convert",
    "color-swatch",
    "copy-ids",
    "color-text",
    "copy-message-link",
    "csv-table",
    "custom-commands",
    "custom-profile",
    "decode-base64",
    "dm-directory",
    "embedded-urls",
    "encode-base64",
    "encrypted-message",
    "fake-mute",
    "fake-nitro",
    "fake-profile-themes",
    "friend-finder",
    "friend-status",
    "global-badges",
    "google-that",
    "hex-codec",
    "hide-endcord",
    "hop-on",
    "i-love-spam",
    "id-translater",
    "image-crop",
    "image-format",
    "image-palette",
    "image-probe",
    "image-resize",
    "image-transform",
    "json-format",
    "json-keys",
    "keyword-notify",
    "leet-text",
    "line-dedupe",
    "line-diff",
    "line-number",
    "line-sort",
    "markdown-escape",
    "markdown-quote",
    "member-finder",
    "message-logger",
    "message-notifier",
    "more-commands",
    "moyai",
    "my-roles",
    "my-voice-status",
    "no-blocked-messages",
    "no-dm-while-streaming",
    "no-f1",
    "no-profile-themes",
    "normalize-message-links",
    "one-ping-per-dm",
    "oneko",
    "palette-library",
    "ping-notifications",
    "pixel-sample",
    "place-finder",
    "polish-wording",
    "presence-breakdown",
    "query-inspector",
    "relationship-notifier",
    "remind-me",
    "reply-ping-control",
    "reverse-text",
    "role-finder",
    "role-hierarchy",
    "secret-guard",
    "send-timestamps",
    "server-info",
    "server-inventory",
    "session-bookmarks",
    "ship-calc",
    "show-me-your-name",
    "signature",
    "silence-users",
    "silent-edit",
    "silent-message",
    "silent-typing",
    "slowmode-directory",
    "snowflake-inspector",
    "space-out",
    "stage-overview",
    "starify",
    "state-health",
    "sticker-blocker",
    "streamer-shield",
    "suspicious-links",
    "text-replace",
    "title",
    "tone-indicators",
    "translate",
    "unicode-inspect",
    "unindent",
    "unit-converter",
    "unix-time",
    "url-codec",
    "vibe-check",
    "voice-join-messages",
    "voice-overview",
    "webcam-start-notifier",
    "whos-watching",
    "word-count",
    "write-upper-case",
    "zero-width-sanitizer",
];

/// Built-ins that went by another id in an earlier release: (old, new)
pub const RENAMED: &[(&str, &str)] = &[("hide-typing", "silent-typing")];

/// Every plugin the loader should know. A local file never shadows a built-in.
/// Unreadable files and invalid ids are skipped.
pub fn plugin_sources(paths: &Paths) -> Vec<(String, String, bool)> {
    let mut sources: BTreeMap<String, (String, bool)> = BUILTIN.iter().map(|b| (b.id.to_owned(), (b.source.to_owned(), true))).collect();
    if let Ok(entries) = fs::read_dir(paths.plugins()) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|extension| extension != "js") {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|stem| stem.to_str()).map(str::to_owned) else { continue };
            if !valid_plugin_id(&id) || sources.contains_key(&id) || RENAMED.iter().any(|(old, _)| *old == id) {
                continue;
            }
            if let Ok(source) = fs::read_to_string(&path) {
                sources.insert(id, (source, false));
            }
        }
    }
    sources.into_iter().map(|(id, (source, builtin))| (id, source, builtin)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> Paths {
        let root = std::env::temp_dir().join(format!("endcord-common-{name}-{}", std::process::id()));
        _ = fs::remove_dir_all(&root);
        Paths::at(root)
    }

    #[test]
    fn a_config_with_a_bad_value_keeps_everything_else() {
        let paths = scratch("lenient");
        fs::create_dir_all(&paths.root).unwrap();
        let text = r#"{"plugins": {"a": true, "b": "yes", "c": true}, "debug_log": "on", "start_on_login": true, "new_field": 1}"#;
        fs::write(paths.config(), text).unwrap();
        let config = Config::load(&paths);
        assert!(config.enabled("a") && config.enabled("c") && !config.enabled("b"));
        assert!(config.start_on_login);
        assert_eq!(config.debug_log, Config::default().debug_log);
        config.save(&paths).unwrap();
        assert!(paths.root.join("config.json.unreadable").exists(), "the hand-edited file is kept before it's rewritten");
        fs::write(paths.config(), "not json").unwrap();
        assert_eq!(Config::load(&paths), Config::default());
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn the_loader_goes_last_in_the_preload_list_and_comes_out_again() {
        let ours = format!("/opt/endcord/{LOADER_FILE}");
        assert_eq!(preload_with(b"", ours.as_bytes()), ours.as_bytes());
        assert_eq!(preload_with(b"/a/libx.so", ours.as_bytes()), format!("/a/libx.so:{ours}").into_bytes());
        let old = format!("/old/{LOADER_FILE}:/a/libx.so");
        assert_eq!(preload_with(old.as_bytes(), ours.as_bytes()), format!("/a/libx.so:{ours}").into_bytes());
        assert_eq!(preload_without(format!("/a/libx.so:{ours}").as_bytes(), LOADER_FILE), Some(b"/a/libx.so".to_vec()));
        assert_eq!(preload_without(ours.as_bytes(), LOADER_FILE), Some(Vec::new()));
        assert_eq!(preload_without(b"/a/libx.so", LOADER_FILE), None);
    }

    #[test]
    fn each_platform_has_its_data_folder() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| pairs.iter().find(|(key, _)| *key == name).map(|(_, value)| PathBuf::from(value))
        };
        let home = env(&[("HOME", "/home/a"), ("APPDATA", "C:/Users/a/AppData/Roaming")]);
        assert_eq!(data_folder("windows", home), PathBuf::from("C:/Users/a/AppData/Roaming"));
        assert_eq!(data_folder("linux", home), Path::new("/home/a").join(".local").join("share"));
        assert_eq!(data_folder("macos", home), Path::new("/home/a").join("Library").join("Application Support"));
        assert_eq!(data_folder("linux", env(&[("HOME", "/home/a"), ("XDG_DATA_HOME", "/data")])), PathBuf::from("/data"));
        assert_eq!(data_folder("linux", env(&[("HOME", "/home/a"), ("XDG_DATA_HOME", "relative")])), Path::new("/home/a").join(".local").join("share"));
        assert_eq!(data_folder("freebsd", env(&[])), PathBuf::from("."));
    }

    #[test]
    fn windows_phoenix_prefers_versioned_channels_over_legacy() {
        let root = std::env::temp_dir().join(format!("endcord-common-phoenix-{}", std::process::id()));
        _ = fs::remove_dir_all(&root);
        let touch = |path: &Path| {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"MZ").unwrap();
        };
        let legacy = root.join("DiscordPhoenix/app/Discord.exe");
        let electron = root.join("Discord/app-1.0.9273/Discord.exe");
        let stable_old = root.join("Discord/phoenix-2.0.9/Discord.exe");
        let stable_new = root.join("Discord/phoenix-2.0.10/Discord.exe");
        let canary = root.join("DiscordCanary/phoenix-2.0.0/DiscordCanary.exe");
        let ptb = root.join("DiscordPTB/phoenix-2.0.1/DiscordPTB.exe");
        let development = root.join("DiscordDevelopment/phoenix-2.0.2/DiscordDevelopment.exe");
        touch(&legacy);
        touch(&electron);
        touch(&root.join("Discord/phoenix-nightly/Discord.exe"));
        assert_eq!(windows_phoenix_exe(&root), Some(legacy.clone()));
        touch(&stable_old);
        touch(&stable_new);
        touch(&canary);
        touch(&ptb);
        touch(&development);
        assert_eq!(windows_phoenix_exe(&root), Some(stable_new.clone()));
        fs::remove_dir_all(root.join("Discord")).unwrap();
        assert_eq!(windows_phoenix_exe(&root), Some(canary.clone()));
        fs::remove_dir_all(root.join("DiscordCanary")).unwrap();
        assert_eq!(windows_phoenix_exe(&root), Some(ptb.clone()));
        fs::remove_dir_all(root.join("DiscordPTB")).unwrap();
        assert_eq!(windows_phoenix_exe(&root), Some(development));
        fs::remove_dir_all(root.join("DiscordDevelopment")).unwrap();
        assert_eq!(windows_phoenix_exe(&root), Some(legacy));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn config_round_trips_and_defaults_when_missing_or_broken() {
        let paths = scratch("config");
        assert_eq!(Config::load(&paths), Config::default());
        let mut config = Config::default();
        config.plugins.insert("silent-typing".into(), true);
        config.save(&paths).unwrap();
        assert!(Config::load(&paths).enabled("silent-typing"));
        assert!(!Config::load(&paths).enabled("message-logger"));
        fs::write(paths.config(), b"{ not json").unwrap();
        assert_eq!(Config::load(&paths), Config::default());
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn settings_locations_read_endcords_names_and_the_old_ones() {
        let read = |name: &str| serde_json::from_str::<SettingsLocation>(&format!("\"{name}\"")).unwrap();
        assert_eq!(read("aboveNitro"), SettingsLocation::AboveNitro);
        assert_eq!(read("belowActivity"), SettingsLocation::BelowActivity);
        assert_eq!(read("aboveBilling"), SettingsLocation::AboveNitro, "saved by the first version");
        assert_eq!(read("aboveExperience"), SettingsLocation::BelowNitro, "Experience follows Billing");
        assert_eq!(read("aboveGames"), SettingsLocation::AboveActivity);
        assert_eq!(serde_json::to_string(&SettingsLocation::BelowNitro).unwrap(), "\"belowNitro\"");
        assert_eq!(SettingsLocation::default().label(), "Above the Nitro section");
        assert_eq!(SettingsLocation::BelowNitro.anchor(), (SettingsLocation::AboveNitro.anchor().0, true), "below is after the same group");
    }

    #[test]
    fn accepts_only_explicitly_supported_link_schemes() {
        assert!(link_allowed("https://discord.com/channels/@me"));
        assert!(link_allowed("steam://rungameid/730"));
        assert!(link_allowed("com.epicgames.launcher://apps/foo?action=launch"));
        for url in [
            "file:///etc/passwd",
            "smb://server/share",
            "ftp://host/file",
            "mailto://x@example.com",
            "https://user@host/path",
            "blob://example.com",
            "https://",
            "https://some host/a",
        ] {
            assert!(!link_allowed(url), "{url}");
        }
        assert!(!Config::default().auto_update, "network updates require opt-in");
    }

    #[test]
    fn strips_tracking_query_params_and_keeps_real_ones() {
        assert_eq!(strip_url_tracking("https://youtu.be/abc123?si=trackme&t=42#top"), "https://youtu.be/abc123?t=42#top");
        assert_eq!(strip_url_tracking("https://example.com/post?utm_source=x&fbclid=y"), "https://example.com/post");
        assert_eq!(strip_url_tracking("steam://rungameid/730?si=1"), "steam://rungameid/730?si=1");
    }

    #[test]
    fn seeds_a_default_config_once() {
        let paths = scratch("seed");
        assert!(Config::seed_if_missing(&paths).unwrap(), "writes one when none exists");
        let seeded = Config::load(&paths);
        assert_eq!(seeded.plugins.len(), BUILTIN.len());
        assert!(seeded.plugins.values().all(|&on| !on), "every built-in starts off");
        assert!(seeded.plugins.contains_key("silent-typing"));
        assert!(!Config::seed_if_missing(&paths).unwrap(), "never overwrites an existing config");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn a_renamed_builtin_keeps_its_switch() {
        let mut config = Config::default();
        config.plugins.insert("hide-typing".into(), true);
        assert!(config.sync_builtins());
        assert!(config.enabled("silent-typing") && !config.plugins.contains_key("hide-typing"), "Hide Typing is Silent Typing now");
        assert!(config.plugins.contains_key("oneko") && !config.enabled("oneko"), "new built-ins come in off");
        assert!(!config.sync_builtins(), "nothing more to do");
    }

    #[test]
    fn plugin_ids_are_file_names() {
        assert!(valid_plugin_id("message-logger"));
        assert!(!valid_plugin_id("../evil"));
        assert!(!valid_plugin_id("Upper"));
        assert!(!valid_plugin_id(""));
        assert!(!valid_plugin_id("-x"));
    }

    #[test]
    fn user_plugins_join_but_never_override_the_builtins() {
        let paths = scratch("sources");
        fs::create_dir_all(paths.plugins()).unwrap();
        fs::write(paths.plugins().join("mine.js"), "// mine").unwrap();
        fs::write(paths.plugins().join("silent-typing.js"), "// replaced").unwrap();
        fs::write(paths.plugins().join("Bad Name.js"), "// skipped").unwrap();
        let sources = plugin_sources(&paths);
        let find = |id: &str| sources.iter().find(|(found, _, _)| found == id).cloned();
        assert_eq!(find("mine"), Some(("mine".into(), "// mine".into(), false)));
        assert_eq!(find("silent-typing").unwrap().1, BUILTIN.iter().find(|b| b.id == "silent-typing").unwrap().source);
        assert!(find("silent-typing").unwrap().2);
        assert!(find("message-logger").unwrap().2);
        assert_eq!(sources.len(), BUILTIN.len() + 1);
        _ = fs::remove_dir_all(&paths.root);
    }
}
