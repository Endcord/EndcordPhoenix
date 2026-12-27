//! A fake client for tests and plugin development: keeps storage in memory, records logs, toasts and API calls,
//! and answers API calls from canned responses.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use crate::host::{ApiRequest, ApiResponse, Area, Host, Level};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogLine {
    pub plugin: String,
    pub level: Level,
    pub message: String,
}

#[derive(Default)]
struct State {
    language: Option<String>,
    logs: Vec<LogLine>,
    toasts: Vec<(String, String)>,
    stored: HashMap<(String, Area), String>,
    api_calls: Vec<(String, ApiRequest)>,
    answers: HashMap<(String, String), ApiResponse>,
    me: Option<String>,
    /// Pets showing: (number, plugin, spec)
    pets: Vec<(u32, String, String)>,
    next_pet: u32,
    copied: Vec<String>,
    /// Overrides in place: (handle, plugin, user, fields)
    overrides: Vec<(u32, String, String, String)>,
    opened: Vec<String>,
    title: String,
    held: Vec<String>,
    /// net.fetch calls: (plugin, request number, request JSON)
    fetches: Vec<(String, u32, String)>,
    /// discord.request calls held for the test to answer: (plugin, request number, request)
    deferred_api: Vec<(String, u32, ApiRequest)>,
    /// When true, discord.request waits for `Engine::api_answered`
    defer_api: bool,
    sounds: Vec<String>,
    current_channel: Option<String>,
    deleted_marks: Option<Vec<String>>,
    menu_items: Vec<(String, String, String)>,
    local_message_changes: Vec<(bool, String)>,
    defer_local_messages: bool,
    fail_reads: bool,
    fail_writes: bool,
    /// Pictures registered: (plugin, url, stand-in)
    images: Vec<(String, String, String)>,
    /// What `net.fetchSync` answers, by address prefix: (prefix, status, body)
    fetch_answers: Vec<(String, u16, String)>,
}

#[derive(Default)]
pub struct StandIn {
    state: Mutex<State>,
    echo: bool,
}

impl StandIn {
    pub fn new() -> Arc<Self> {
        Arc::default()
    }

    /// Also prints every log line, for running plugins by hand
    pub fn echoing() -> Arc<Self> {
        Arc::new(Self { echo: true, ..Self::default() })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Simulates a client that can color deleted messages.
    pub fn enable_deleted_marks(&self) {
        self.state().deleted_marks = Some(Vec::new());
    }

    pub fn deleted_marks(&self) -> Vec<String> {
        self.state().deleted_marks.clone().unwrap_or_default()
    }

    /// Message menu items registered: (plugin, key, label)
    pub fn menu_items(&self) -> Vec<(String, String, String)> {
        self.state().menu_items.clone()
    }

    pub fn fail_reads(&self, fail: bool) {
        self.state().fail_reads = fail;
    }

    pub fn fail_writes(&self, fail: bool) {
        self.state().fail_writes = fail;
    }

    pub fn defer_local_messages(&self) {
        self.state().defer_local_messages = true;
    }

    pub fn local_message_changes(&self) -> Vec<(bool, String)> {
        self.state().local_message_changes.clone()
    }

    pub fn logs(&self) -> Vec<LogLine> {
        self.state().logs.clone()
    }

    pub fn toasts(&self) -> Vec<(String, String)> {
        self.state().toasts.clone()
    }

    pub fn stored(&self, plugin: &str, area: Area) -> Option<String> {
        self.state().stored.get(&(plugin.to_owned(), area)).cloned()
    }

    pub fn api_calls(&self) -> Vec<(String, ApiRequest)> {
        self.state().api_calls.clone()
    }

    /// Async discord.request calls waiting for an answer: (plugin, request number, request)
    pub fn deferred_api(&self) -> Vec<(String, u32, ApiRequest)> {
        self.state().deferred_api.clone()
    }

    /// Makes discord.request wait for `Engine::api_answered` instead of answering at once
    pub fn defer_api(&self, on: bool) {
        self.state().defer_api = on;
    }

    /// Sounds `ui.playSound` played
    pub fn sounds(&self) -> Vec<String> {
        self.state().sounds.clone()
    }

    /// What `discord.currentChannel()` answers
    pub fn set_current_channel(&self, channel: &str) {
        self.state().current_channel = Some(channel.into());
    }

    /// Links `ui.open` opened
    pub fn opened(&self) -> Vec<String> {
        self.state().opened.clone()
    }

    /// The window title a plugin set, empty for Discord's
    pub fn title(&self) -> String {
        self.state().title.clone()
    }

    /// Keys held back, one entry per hold
    pub fn held(&self) -> Vec<String> {
        self.state().held.clone()
    }

    /// The `net.fetch` calls made, as (plugin, request number, request JSON); answer them with `Engine::fetched`
    pub fn fetches(&self) -> Vec<(String, u32, String)> {
        self.state().fetches.clone()
    }

    /// The user overrides in place, as (user, fields JSON)
    pub fn overrides(&self) -> Vec<(String, String)> {
        self.state().overrides.iter().map(|(_, _, user, fields)| (user.clone(), fields.clone())).collect()
    }

    /// What `net.fetchSync` answers for addresses starting with `prefix` (it is recorded in `fetches` with number 0)
    pub fn answer_fetch(&self, prefix: &str, status: u16, body: &str) {
        self.state().fetch_answers.push((prefix.into(), status, body.into()));
    }

    /// The pictures registered with `ui.image`, as (url, stand-in hash)
    pub fn images(&self) -> Vec<(String, String)> {
        self.state().images.iter().map(|(_, url, key)| (url.clone(), key.clone())).collect()
    }

    /// What `ui.copy` put on the clipboard, oldest first
    pub fn copied(&self) -> Vec<String> {
        self.state().copied.clone()
    }

    /// The pets showing, as (plugin, spec JSON)
    pub fn pets(&self) -> Vec<(String, String)> {
        self.state().pets.iter().map(|(_, plugin, spec)| (plugin.clone(), spec.clone())).collect()
    }

    /// Who `discord.me()` says is signed in
    pub fn sign_in(&self, user_json: &str) {
        self.state().me = Some(user_json.to_owned());
    }

    /// What `ctx.language` answers
    pub fn set_language(&self, code: &str) {
        self.state().language = Some(code.to_owned());
    }

    /// What `discord.request` gets for `method path`
    pub fn answer(&self, method: &str, path: &str, response: ApiResponse) {
        self.state().answers.insert((method.to_uppercase(), path.to_owned()), response);
    }
}

impl Host for StandIn {
    fn log(&self, plugin: &str, level: Level, message: &str) {
        if self.echo {
            eprintln!("[{plugin}] {level:?}: {message}");
        }
        self.state().logs.push(LogLine { plugin: plugin.into(), level, message: message.into() });
    }

    fn read(&self, plugin: &str, area: Area) -> Option<String> {
        self.stored(plugin, area)
    }

    fn try_read(&self, plugin: &str, area: Area) -> std::io::Result<Option<String>> {
        if self.state().fail_reads {
            return Err(std::io::Error::other("simulated read failure"));
        }
        Ok(self.read(plugin, area))
    }

    fn write(&self, plugin: &str, area: Area, json: &str) {
        self.state().stored.insert((plugin.into(), area), json.into());
    }

    fn try_write(&self, plugin: &str, area: Area, json: &str) -> std::io::Result<()> {
        if self.state().fail_writes {
            return Err(std::io::Error::other("simulated write failure"));
        }
        self.write(plugin, area, json);
        Ok(())
    }

    fn toast(&self, plugin: &str, text: &str) {
        self.state().toasts.push((plugin.into(), text.into()));
    }

    fn api(&self, plugin: &str, request: &ApiRequest) -> Result<ApiResponse, String> {
        let mut state = self.state();
        state.api_calls.push((plugin.into(), request.clone()));
        let key = (request.method.to_uppercase(), request.path.clone());
        state.answers.get(&key).cloned().ok_or_else(|| format!("the stand-in has no answer for {} {}", key.0, key.1))
    }

    fn api_async(&self, plugin: &str, request_id: u32, request: &ApiRequest) -> bool {
        let mut state = self.state();
        if !state.defer_api {
            return false;
        }
        state.api_calls.push((plugin.into(), request.clone()));
        state.deferred_api.push((plugin.into(), request_id, request.clone()));
        true
    }

    fn me(&self) -> Option<String> {
        self.state().me.clone()
    }

    fn language(&self) -> String {
        self.state().language.clone().unwrap_or_else(|| "en".into())
    }

    fn pet(&self, plugin: &str, spec: &str) -> u32 {
        let mut state = self.state();
        state.next_pet += 1;
        let pet = state.next_pet;
        state.pets.push((pet, plugin.into(), spec.into()));
        pet
    }

    fn unpet(&self, plugin: &str, pet: u32) {
        self.state().pets.retain(|(number, owner, _)| *number != pet || owner != plugin);
    }

    fn copy(&self, _plugin: &str, text: &str) {
        self.state().copied.push(text.into());
    }

    fn fetch(&self, plugin: &str, request: u32, json: &str) {
        self.state().fetches.push((plugin.into(), request, json.into()));
    }

    fn fetch_now(&self, plugin: &str, json: &str) -> String {
        let mut state = self.state();
        state.fetches.push((plugin.into(), 0, json.into()));
        let url = serde_json::from_str::<serde_json::Value>(json).ok().and_then(|request| request["url"].as_str().map(str::to_owned)).unwrap_or_default();
        match state.fetch_answers.iter().find(|(prefix, ..)| url.starts_with(prefix.as_str())) {
            Some((_, status, body)) => serde_json::json!({ "status": status, "body": body }).to_string(),
            None => r#"{"error":"no answer"}"#.into(),
        }
    }

    fn open(&self, _plugin: &str, url: &str) {
        self.state().opened.push(url.into());
    }

    fn play_sound(&self, _plugin: &str, url: &str, _volume: f64) -> bool {
        self.state().sounds.push(url.into());
        true
    }

    fn current_channel(&self) -> Option<String> {
        self.state().current_channel.clone()
    }

    fn title(&self, _plugin: &str, title: &str) {
        self.state().title = title.into();
    }

    fn block_key(&self, _plugin: &str, key: &str, on: bool) -> bool {
        let mut state = self.state();
        if on {
            state.held.push(key.into());
        } else if let Some(at) = state.held.iter().position(|held| held == key) {
            state.held.remove(at);
        }
        true
    }

    fn image(&self, plugin: &str, url: &str) -> Option<String> {
        if !url.starts_with("https://") {
            return None;
        }
        let mut state = self.state();
        if let Some((_, _, key)) = state.images.iter().find(|(owner, known, _)| owner == plugin && known == url) {
            return Some(key.clone());
        }
        let key = format!("ecec{:036x}", state.images.len() + 1);
        state.images.push((plugin.into(), url.into(), key.clone()));
        Some(key)
    }

    fn unimage(&self, plugin: &str) {
        self.state().images.retain(|(owner, ..)| owner != plugin);
    }

    fn message_menu_item(&self, plugin: &str, key: &str, label: &str, _channels: &[u64]) -> bool {
        let mut state = self.state();
        state.menu_items.retain(|(owner, item, _)| !(owner == plugin && item == key));
        state.menu_items.push((plugin.to_owned(), key.to_owned(), label.to_owned()));
        true
    }

    fn unmessage_menu_item(&self, plugin: &str, key: &str) {
        self.state().menu_items.retain(|(owner, item, _)| !(owner == plugin && item == key));
    }

    fn mark_deleted(&self, id: &str, on: bool) -> bool {
        let mut state = self.state();
        let Some(marks) = &mut state.deleted_marks else { return false };
        if !on {
            marks.retain(|mark| mark != id);
        } else if !marks.iter().any(|mark| mark == id) {
            marks.push(id.to_owned());
        }
        true
    }

    fn change_logged_message(&self, delete: bool, message: &str) -> Option<String> {
        let mut state = self.state();
        state.local_message_changes.push((delete, message.to_owned()));
        Some(if state.defer_local_messages { state.local_message_changes.len().to_string() } else { "applied".into() })
    }

    fn override_user(&self, plugin: &str, user: &str, fields: &str) -> u32 {
        let mut state = self.state();
        state.next_pet += 1;
        let handle = state.next_pet;
        state.overrides.push((handle, plugin.into(), user.into(), fields.into()));
        handle
    }

    fn unoverride(&self, plugin: &str, handle: u32) {
        self.state().overrides.retain(|(number, owner, ..)| *number != handle || owner != plugin);
    }
}
