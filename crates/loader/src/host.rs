//! The plugin engine's host on Phoenix: plugin files, the log, the signed-in user, notifications and pets.

use std::collections::HashMap;
use std::fs;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, RwLock};

use endcord_common::{Paths, write_atomic};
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
}

impl PhoenixHost {
    pub fn new(paths: Paths, log: Arc<Log>) -> Self {
        Self { paths, log, me: RwLock::default(), names: RwLock::default(), errors: RwLock::default() }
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
    fn log(&self, plugin: &str, level: Level, message: &str) {
        if level == Level::Error {
            *self.errors.write().unwrap_or_else(|poisoned| poisoned.into_inner()).entry(plugin.to_owned()).or_default() += 1;
        }
        self.log.write(plugin, level, message);
    }

    fn read(&self, plugin: &str, area: Area) -> Option<String> {
        self.try_read(plugin, area).ok().flatten()
    }

    fn try_read(&self, plugin: &str, area: Area) -> std::io::Result<Option<String>> {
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
        write_atomic(&self.file(plugin, area), json.as_bytes()).inspect_err(|error| {
            self.log(plugin, Level::Error, &format!("couldn't save {area:?}: {error}"));
        })
    }

    fn toast(&self, plugin: &str, text: &str) {
        self.log.write(plugin, Level::Info, &format!("toast: {text}"));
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
        let plugin = plugin.to_owned();
        let data = data.clone();
        std::thread::Builder::new()
            .name("endcord-api".into())
            .spawn(move || {
                let answer = crate::api::call(&data);
                crate::running::api_answered(plugin, request, answer);
            })
            .is_ok()
    }

    fn me(&self) -> Option<String> {
        self.me.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }

    fn language(&self) -> String {
        "en".into()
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
            Ok(parsed) => crate::net::fetch(plugin, parsed, move |answer| crate::running::fetched(id, request, answer)),
            Err(error) => crate::running::fetched(id, request, crate::net::Answer::Failed(error.to_string())),
        }
    }

    fn fetch_now(&self, plugin: &str, json: &str) -> String {
        let answer = match serde_json::from_str::<crate::net::Request>(json) {
            Ok(parsed) => crate::net::fetch_now(plugin, parsed, std::time::Duration::from_millis(2500)),
            Err(error) => crate::net::Answer::Failed(error.to_string()),
        };
        match answer {
            crate::net::Answer::Done { status, body } => serde_json::json!({ "status": status, "body": body }).to_string(),
            crate::net::Answer::Failed(error) => serde_json::json!({ "error": error }).to_string(),
        }
    }

    fn play_sound(&self, _plugin: &str, url: &str, volume: f64) -> bool {
        #[cfg(windows)]
        return crate::sound::play(url, volume);
        #[cfg(unix)]
        return crate::unix::play_sound(url, volume);
        #[cfg(not(any(windows, unix)))]
        {
            let _ = (url, volume);
            false
        }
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
            self.log.write(plugin, Level::Warn, "ui.open: only http and https links open");
        }
        #[cfg(unix)]
        if !crate::unix::open_link(url) {
            self.log.write(plugin, Level::Warn, "ui.open: only http and https links open");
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
    fn message_menu_item(&self, plugin: &str, key: &str, label: &str) -> bool {
        crate::message_history::menu_item_add(plugin, key, label)
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    fn unmessage_menu_item(&self, plugin: &str, key: &str) {
        crate::message_history::menu_item_remove(plugin, key);
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    fn message_menu_item(&self, plugin: &str, key: &str, label: &str) -> bool {
        crate::message_history_win::menu_item_add(plugin, key, label)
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
