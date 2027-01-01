//! The plugin engine's host on Phoenix: plugin files, the log, the signed-in user, notifications and pets.

use std::collections::HashMap;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, RwLock};
use std::{fs, io};

use endcord_common::{Config, Paths, write_atomic};
use endcord_runtime::{ApiRequest, ApiResponse, Area, Host, Level};

use crate::log::Log;

pub struct PhoenixHost {
    paths: Paths,
    log: Arc<Log>,
    me: RwLock<Option<String>>,
    /// Plugin display names, used as notification titles
    names: RwLock<HashMap<String, String>>,
    /// Errors each plugin logged since start, for the Endcord page's health card
    errors: RwLock<HashMap<String, u32>>,
    /// Selected once before plugins start. Settings still use their ordinary files.
    session_storage: Option<RwLock<SessionStorage>>,
}

const SESSION_BYTES: usize = 64 << 20;
const PLUGIN_BYTES: usize = 16 << 20;
const SESSION_PLUGINS: usize = 4096;

#[derive(Default)]
struct SessionStorage {
    data: HashMap<String, String>,
    bytes: usize,
}

impl SessionStorage {
    fn put(&mut self, plugin: &str, json: &str, limit: usize) -> io::Result<()> {
        if !endcord_common::valid_plugin_id(plugin) || json.len() > PLUGIN_BYTES {
            return Err(io::Error::other("invalid plugin storage"));
        }
        let previous = self.data.get(plugin).map(String::len);
        let bytes = self.bytes - previous.unwrap_or(0) + json.len();
        if bytes > limit || (previous.is_none() && self.data.len() >= SESSION_PLUGINS) {
            return Err(io::Error::other("session-only storage limit reached"));
        }
        self.data.insert(plugin.to_owned(), json.to_owned());
        self.bytes = bytes;
        Ok(())
    }
}

// The authenticated capability belongs to a single built-in plugin. Admission is before spawning a worker,
// so neither rapid requests nor never-ending in-flight requests can create unbounded threads.
static API_GATE: std::sync::Mutex<(bool, Option<std::time::Instant>)> = std::sync::Mutex::new((false, None));
struct ApiPermit;
impl ApiPermit {
    fn acquire() -> Option<Self> {
        let mut gate = API_GATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let now = std::time::Instant::now();
        if gate.0 || gate.1.is_some_and(|previous| now.duration_since(previous) < std::time::Duration::from_millis(450)) {
            return None;
        }
        *gate = (true, Some(now));
        Some(Self)
    }
}
impl Drop for ApiPermit {
    fn drop(&mut self) {
        API_GATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).0 = false;
    }
}

impl PhoenixHost {
    pub fn new(paths: Paths, log: Arc<Log>) -> Self {
        let config = Config::load(&paths);
        let session_storage = config.session_only_storage.then(RwLock::default);
        Self { paths, log, me: RwLock::default(), names: RwLock::default(), errors: RwLock::default(), session_storage }
    }

    pub fn errors(&self, plugin: &str) -> u32 {
        self.errors.read().unwrap_or_else(|poisoned| poisoned.into_inner()).get(plugin).copied().unwrap_or(0)
    }

    pub fn set_names(&self, names: impl IntoIterator<Item = (String, String)>) {
        *self.names.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = names.into_iter().collect();
    }

    /// From READY
    pub fn sign_in(&self, user_json: String) {
        *self.me.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(user_json);
    }

    fn file(&self, plugin: &str, area: Area) -> std::path::PathBuf {
        match area {
            Area::Settings => self.paths.settings(plugin),
            Area::Data => self.paths.storage(plugin),
        }
    }
}

impl Host for PhoenixHost {
    fn log(&self, plugin: &str, level: Level, _message: &str) {
        if level == Level::Error {
            *self.errors.write().unwrap_or_else(|poisoned| poisoned.into_inner()).entry(plugin.to_owned()).or_default() += 1;
        }
        // Arbitrary strings from plugins (including thrown errors) can contain DM text, secrets and account data.
        // The level and count remain useful, without persisting the potentially private message itself.
        self.log.write(plugin, level, "plugin log (details omitted for privacy)");
    }

    fn read(&self, plugin: &str, area: Area) -> Option<String> {
        self.try_read(plugin, area).ok().flatten()
    }

    fn try_read(&self, plugin: &str, area: Area) -> std::io::Result<Option<String>> {
        if let Some(storage) = self.session_storage.as_ref().filter(|_| area == Area::Data) {
            return Ok(storage.read().map_err(|_| io::Error::other("session-only storage unavailable"))?.data.get(plugin).cloned());
        }
        match fs::read_to_string(self.file(plugin, area)) {
            Ok(data) => Ok(Some(data)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn write(&self, plugin: &str, area: Area, json: &str) {
        let _ = self.try_write(plugin, area, json);
    }

    fn try_write(&self, plugin: &str, area: Area, json: &str) -> std::io::Result<()> {
        let result = if let Some(storage) = self.session_storage.as_ref().filter(|_| area == Area::Data) {
            storage.write().map_err(|_| io::Error::other("session-only storage unavailable"))?.put(plugin, json, SESSION_BYTES)
        } else {
            write_atomic(&self.file(plugin, area), json.as_bytes())
        };
        result.inspect_err(|error| {
            self.log(plugin, Level::Error, &format!("couldn't save {area:?}: {error}"));
        })
    }

    fn toast(&self, plugin: &str, text: &str) {
        self.log.write(plugin, Level::Info, "toast shown (content omitted)");
        #[cfg(any(windows, unix))]
        {
            let title = self.names.read().unwrap_or_else(|poisoned| poisoned.into_inner()).get(plugin).cloned().unwrap_or_else(|| plugin.to_owned());
            #[cfg(windows)]
            crate::notify::show(&title, text);
            #[cfg(unix)]
            crate::unix::notify(&title, text);
        }
    }

    fn api(&self, _plugin: &str, _request: &ApiRequest) -> Result<ApiResponse, String> {
        Err("discord.request: couldn't start the request worker".into())
    }

    fn api_async(&self, plugin: &str, request: u32, data: &ApiRequest) -> bool {
        let reject = |message: &str| {
            crate::running::api_answered(plugin.to_owned(), request, Err(message.to_owned()));
            true
        };
        if plugin != "custom-profile" {
            return reject("discord.request: only the built-in Custom Profile can use this capability");
        }
        if !self
            .read(plugin, Area::Settings)
            .and_then(|json| serde_json::from_str::<serde_json::Value>(&json).ok())
            .is_some_and(|settings| settings.get("allowDiscordApi").and_then(serde_json::Value::as_bool) == Some(true))
        {
            return reject("discord.request: enable Allow Discord API for profiles in Custom Profile settings first");
        }
        if let Err(message) = data.validate_profiles_route() {
            return reject(message);
        }
        let Some(permit) = ApiPermit::acquire() else {
            crate::running::api_answered(plugin.to_owned(), request, Ok(ApiResponse { status: 429, body: serde_json::json!({"retry_after": 1}) }));
            return true;
        };
        let plugin = plugin.to_owned();
        let data = data.clone();
        std::thread::Builder::new()
            .name("endcord-api".into())
            .spawn(move || {
                let answer = crate::api::call(&data);
                if let Ok(response) = &answer {
                    let bytes = serde_json::to_vec(&response.body).map_or(0, |body| body.len());
                    endcord_common::activity::record_allowed(&plugin, "discord.com", bytes);
                }
                drop(permit);
                crate::running::api_answered(plugin, request, answer);
            })
            .is_ok()
    }

    fn me(&self) -> Option<String> {
        self.me.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }

    fn language(&self) -> String {
        Config::load(&self.paths).language.code().into()
    }

    fn pet(&self, plugin: &str, spec: &str) -> u32 {
        #[cfg(windows)]
        {
            let pet = crate::pets::add(spec);
            if pet == 0 {
                self.log.write(plugin, Level::Warn, "ui.pet: that isn't a pet Endcord can draw");
            }
            pet
        }
        #[cfg(not(windows))]
        {
            let _ = (plugin, spec);
            0
        }
    }

    fn copy(&self, plugin: &str, text: &str) {
        #[cfg(windows)]
        if !copy_to_clipboard(text) {
            self.log.write(plugin, Level::Warn, "ui.copy: the clipboard couldn't be opened");
        }
        #[cfg(unix)]
        if !crate::unix::copy_to_clipboard(text) {
            self.log.write(plugin, Level::Warn, "ui.copy: no clipboard tool answered");
        }
        #[cfg(not(any(windows, unix)))]
        let _ = (plugin, text);
    }

    fn fetch(&self, plugin: &str, request: u32, json: &str) {
        let id = plugin.to_owned();
        match serde_json::from_str::<crate::net::Request>(json) {
            Ok(parsed) => crate::net::fetch(&self.paths, plugin, parsed, move |answer| crate::running::fetched(id, request, answer)),
            Err(error) => crate::running::fetched(id, request, crate::net::Answer::Failed(error.to_string())),
        }
    }

    fn fetch_now(&self, plugin: &str, json: &str) -> String {
        let answer = match serde_json::from_str::<crate::net::Request>(json) {
            Ok(parsed) => crate::net::fetch_now(&self.paths, plugin, parsed, std::time::Duration::from_millis(2500)),
            Err(error) => crate::net::Answer::Failed(error.to_string()),
        };
        match answer {
            crate::net::Answer::Done { status, body } => serde_json::json!({ "status": status, "body": body }).to_string(),
            crate::net::Answer::Failed(error) => serde_json::json!({ "error": error }).to_string(),
        }
    }

    fn play_sound(&self, plugin: &str, url: &str, volume: f64) -> bool {
        let host = crate::net::https_host(url).unwrap_or("invalid");
        if !allowed_sound(plugin, url) {
            endcord_common::activity::record_blocked(plugin, host);
            self.log.write(plugin, Level::Warn, "ui.playSound: unapproved sound URL");
            return false;
        }
        #[cfg(windows)]
        let played = crate::sound::play(url, volume);
        #[cfg(unix)]
        let played = crate::unix::play_sound(url, volume);
        #[cfg(not(any(windows, unix)))]
        let played = {
            let _ = (url, volume);
            false
        };
        if played {
            endcord_common::activity::record_allowed(plugin, host, 0);
        }
        played
    }

    fn current_channel(&self) -> Option<String> {
        #[cfg(any(windows, unix))]
        return crate::serde_hooks::last_channel().map(|channel| channel.to_string());
        #[cfg(not(any(windows, unix)))]
        None
    }

    fn open(&self, plugin: &str, url: &str) {
        #[cfg(windows)]
        if !crate::window::open_link(url) {
            self.log.write(plugin, Level::Warn, "ui.open: URL scheme refused or could not open");
        }
        #[cfg(unix)]
        if !crate::unix::open_link(url) {
            self.log.write(plugin, Level::Warn, "ui.open: URL scheme refused or could not open");
        }
        #[cfg(not(any(windows, unix)))]
        let _ = (plugin, url);
    }

    fn title(&self, _plugin: &str, title: &str) {
        #[cfg(windows)]
        crate::window::set_title(title);
        #[cfg(not(windows))]
        let _ = title;
    }

    fn block_key(&self, _plugin: &str, key: &str, on: bool) -> bool {
        #[cfg(windows)]
        return crate::window::hold_key(key, on);
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        return hold_key(key, on);
        #[cfg(not(any(windows, all(target_os = "linux", target_arch = "x86_64"))))]
        {
            let _ = (key, on);
            false
        }
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    fn message_menu_item(&self, plugin: &str, key: &str, label: &str, channels: &[u64]) -> bool {
        crate::message_history::menu_item_add(plugin, key, label, channels)
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    fn unmessage_menu_item(&self, plugin: &str, key: &str) {
        crate::message_history::menu_item_remove(plugin, key);
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    fn message_menu_item(&self, plugin: &str, key: &str, label: &str, channels: &[u64]) -> bool {
        crate::message_history_win::menu_item_add(plugin, key, label, channels)
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    fn unmessage_menu_item(&self, plugin: &str, key: &str) {
        crate::message_history_win::menu_item_remove(plugin, key);
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    fn mark_deleted(&self, id: &str, on: bool) -> bool {
        crate::message_tint::mark(id, on)
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    fn history_state(&self, id: &str, channel: &str, gone: bool, edited: bool) {
        crate::message_history::publish(id, channel, gone, edited);
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    fn clear_history_state(&self) {
        crate::message_history::clear();
        crate::message_tint::clear();
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    fn change_logged_message(&self, delete: bool, message: &str) -> Option<String> {
        crate::local_messages::queue(delete, message).map(|ticket| ticket.to_string())
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    fn mark_deleted(&self, id: &str, on: bool) -> bool {
        crate::message_tint::mark(id, on)
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    fn history_state(&self, id: &str, channel: &str, gone: bool, edited: bool) {
        crate::message_history_win::publish(id, channel, gone, edited);
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    fn clear_history_state(&self) {
        crate::message_history_win::clear();
        crate::message_tint::clear();
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    fn change_logged_message(&self, delete: bool, message: &str) -> Option<String> {
        crate::local_messages::queue(delete, message).map(|ticket| ticket.to_string())
    }

    fn override_user(&self, plugin: &str, user: &str, fields: &str) -> u32 {
        crate::overrides::add(plugin, user, fields)
    }

    fn image(&self, plugin: &str, url: &str) -> Option<String> {
        #[cfg(any(windows, unix))]
        return crate::images::add(plugin, url);
        #[cfg(not(any(windows, unix)))]
        {
            _ = (plugin, url);
            None
        }
    }

    fn unimage(&self, plugin: &str) {
        #[cfg(any(windows, unix))]
        crate::images::release(plugin);
        #[cfg(not(any(windows, unix)))]
        let _ = plugin;
    }

    fn unoverride(&self, plugin: &str, handle: u32) {
        crate::overrides::remove(plugin, handle);
    }

    fn unpet(&self, _plugin: &str, pet: u32) {
        #[cfg(windows)]
        crate::pets::remove(pet);
        #[cfg(not(windows))]
        let _ = pet;
    }
}

/// Only media endpoints declared by these shipped plugins are approved. Remote sounds are never a generic fetch API.
fn allowed_sound(plugin: &str, url: &str) -> bool {
    match plugin {
        "moyai" => matches!(
            url,
            "https://raw.githubusercontent.com/Equicord/Equibored/main/sounds/moyai/moyai.mp3"
                | "https://raw.githubusercontent.com/Equicord/Equibored/main/sounds/moyai/moyai.wav"
        ),
        "anti-snitch" => url == "https://www.myinstants.com/media/sounds/nextel-walkie-talkie.mp3",
        "webcam-start-notifier" => matches!(
            url,
            "https://raw.githubusercontent.com/redbaron2k7/videoStartNotifier/117738bff76699a89531a067e321b6406bffbc88/start.mp3"
                | "https://raw.githubusercontent.com/redbaron2k7/videoStartNotifier/117738bff76699a89531a067e321b6406bffbc88/stop.mp3"
        ),
        _ => false,
    }
}

#[cfg(test)]
#[test]
fn remote_sounds_are_explicitly_approved() {
    let url = "https://www.myinstants.com/media/sounds/nextel-walkie-talkie.mp3";
    assert!(allowed_sound("anti-snitch", url));
    assert!(!allowed_sound("other", url));
    assert!(!allowed_sound("anti-snitch", "https://www.myinstants.com/other.mp3"));
    assert!(!allowed_sound("moyai", "https://127.0.0.1/test.mp3"));
}

/// F-keys a plugin asked to hold back on Linux, index n for F(n+1)
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
static HELD_KEYS: [AtomicU32; 12] = [const { AtomicU32::new(0) }; 12];

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn function_key(name: &str) -> Option<usize> {
    let number: usize = name.strip_prefix('F')?.parse().ok()?;
    (1..=12).contains(&number).then(|| number - 1)
}

/// Counts one plugin holding an F-key back; false for any other key
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn hold_key(name: &str, on: bool) -> bool {
    let Some(index) = function_key(name) else { return false };
    if on {
        HELD_KEYS[index].fetch_add(1, Ordering::Relaxed);
    } else {
        _ = HELD_KEYS[index].try_update(Ordering::Relaxed, Ordering::Relaxed, |count| count.checked_sub(1));
    }
    true
}

/// Whether a GPUI keystroke name (`f1` .. `f12`) is held back by a plugin
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn key_held(name: &str) -> bool {
    name.strip_prefix('f')
        .and_then(|number| number.parse::<usize>().ok())
        .filter(|number| (1..=12).contains(number))
        .is_some_and(|number| HELD_KEYS[number - 1].load(Ordering::Relaxed) > 0)
}

#[cfg(windows)]
pub(crate) fn copy_to_clipboard(text: &str) -> bool {
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    use windows_sys::Win32::System::Ole::CF_UNICODETEXT;

    let units: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    // SAFETY: no owner window is needed, and the clipboard is closed again below.
    if unsafe { OpenClipboard(std::ptr::null_mut()) } == 0 {
        return false;
    }
    let mut done = false;
    // SAFETY: the clipboard is open on this thread. The block is allocated for exactly `units` and written only while
    // locked. Once SetClipboardData takes it the system owns it, so it is freed here only when that failed.
    unsafe {
        EmptyClipboard();
        let memory = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2);
        if !memory.is_null() {
            let target = GlobalLock(memory) as *mut u16;
            if !target.is_null() {
                std::ptr::copy_nonoverlapping(units.as_ptr(), target, units.len());
                GlobalUnlock(memory);
                done = !SetClipboardData(u32::from(CF_UNICODETEXT), memory).is_null();
            }
            if !done {
                GlobalFree(memory);
            }
        }
        CloseClipboard();
    }
    done
}

#[cfg(test)]
mod privacy_tests {
    use super::*;

    #[test]
    fn plugin_language_follows_saved_config_without_recreating_host() {
        use endcord_common::i18n::Language;

        let folder = std::env::temp_dir().join(format!("endcord-host-language-{}", std::process::id()));
        let paths = Paths::at(&folder);
        let log = Arc::new(Log::open(&paths.log()));
        let host = PhoenixHost::new(paths.clone(), log);
        assert_eq!(host.language(), "en");
        let mut config = Config::load(&paths);
        for language in Language::ALL {
            config.language = language;
            config.save(&paths).unwrap();
            assert_eq!(host.language(), language.code());
        }
        drop(host);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn session_only_storage_keeps_saved_files_untouched_until_next_session() {
        let folder = std::env::temp_dir().join(format!("endcord-session-store-{}", std::process::id()));
        let paths = Paths::at(&folder);
        write_atomic(&paths.storage("one"), br#"{"old":1}"#).unwrap();
        write_atomic(&paths.settings("one"), br#"{"setting":1}"#).unwrap();
        let log = Arc::new(Log::open(&paths.log()));
        let mut config = Config::load(&paths);
        config.session_only_storage = true;
        config.save(&paths).unwrap();
        let host = Arc::new(PhoenixHost::new(paths.clone(), log.clone()));
        let mut engine = endcord_runtime::Engine::new(host.clone(), endcord_runtime::Options::default()).unwrap();
        engine
            .load(
                "counter",
                r#"export default definePlugin({ name: "Counter", description: "Test", authors: [],
            start(ctx) { ctx.storage.set("starts", (ctx.storage.get("starts") ?? 0) + 1); }
        });"#,
            )
            .unwrap();
        engine.start("counter").unwrap();
        engine.stop("counter").unwrap();
        engine.start("counter").unwrap();
        assert_eq!(host.try_read("counter", Area::Data).unwrap().as_deref(), Some(r#"{"starts":2}"#));
        assert!(!paths.storage("counter").exists());
        drop(engine);
        assert_eq!(host.try_read("one", Area::Data).unwrap(), None);
        assert_eq!(host.try_read("one", Area::Settings).unwrap().as_deref(), Some(r#"{"setting":1}"#));
        host.try_write("one", Area::Data, r#"{"temporary":2}"#).unwrap();
        host.try_write("one", Area::Settings, r#"{"setting":2}"#).unwrap();
        host.try_write("two", Area::Data, "{}").unwrap();
        assert_eq!(host.try_read("one", Area::Data).unwrap().as_deref(), Some(r#"{"temporary":2}"#));
        assert_eq!(fs::read_to_string(paths.storage("one")).unwrap(), r#"{"old":1}"#);
        assert_eq!(fs::read_to_string(paths.settings("one")).unwrap(), r#"{"setting":2}"#);
        assert!(!paths.storage("two").exists());

        config.session_only_storage = false;
        config.save(&paths).unwrap();
        host.try_write("one", Area::Data, "{}").unwrap();
        assert_eq!(fs::read_to_string(paths.storage("one")).unwrap(), r#"{"old":1}"#, "switch applies at restart");
        drop(host);
        let host = PhoenixHost::new(paths.clone(), log.clone());
        assert_eq!(host.try_read("one", Area::Data).unwrap().as_deref(), Some(r#"{"old":1}"#));
        assert_eq!(host.try_read("two", Area::Data).unwrap(), None);
        assert_eq!(host.try_read("counter", Area::Data).unwrap(), None);
        config.session_only_storage = true;
        config.save(&paths).unwrap();
        drop(host);
        let host = PhoenixHost::new(paths, log.clone());
        assert_eq!(host.try_read("one", Area::Data).unwrap(), None);
        drop(host);
        drop(log);
        _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn session_storage_refuses_overflow_without_losing_existing_values() {
        let mut store = SessionStorage::default();
        store.put("one", "1234", 8).unwrap();
        store.put("two", "56", 8).unwrap();
        assert!(store.put("one", "1234567", 8).is_err());
        assert!(store.put("three", "789", 8).is_err());
        assert_eq!(store.data.get("one").unwrap(), "1234");
        assert_eq!(store.bytes, 6);
        store.put("one", "", 8).unwrap();
        store.put("three", "789", 8).unwrap();
        assert_eq!(store.bytes, 5);
    }

    #[test]
    fn plugin_log_keeps_error_count_but_not_private_text() {
        let folder = std::env::temp_dir().join(format!("endcord-private-host-{}", std::process::id()));
        let paths = Paths::at(&folder);
        let log = Arc::new(Log::open(&paths.log()));
        let host = PhoenixHost::new(paths.clone(), log);
        host.log("test-plugin", Level::Info, "synthetic private message");
        host.log("test-plugin", Level::Error, "synthetic secret from a thrown error");
        assert_eq!(host.errors("test-plugin"), 1);
        let log_text = fs::read_to_string(paths.log()).unwrap();
        assert!(log_text.contains("test-plugin"));
        assert!(log_text.contains("ERROR"));
        assert!(!log_text.contains("synthetic"));
        drop(host);
        _ = fs::remove_dir_all(folder);
    }
}
