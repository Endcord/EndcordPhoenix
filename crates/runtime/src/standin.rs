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

    /// The user overrides in place, as (user, fields JSON)
    pub fn overrides(&self) -> Vec<(String, String)> {
        self.state().overrides.iter().map(|(_, _, user, fields)| (user.clone(), fields.clone())).collect()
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

    fn write(&self, plugin: &str, area: Area, json: &str) {
        self.state().stored.insert((plugin.into(), area), json.into());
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

    fn me(&self) -> Option<String> {
        self.state().me.clone()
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
