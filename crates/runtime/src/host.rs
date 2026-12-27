//! What the engine needs from the client. The loader implements this inside Discord; `StandIn` implements it for tests.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

impl Level {
    pub(crate) fn parse(name: &str) -> Self {
        match name {
            "warn" => Level::Warn,
            "error" => Level::Error,
            _ => Level::Info,
        }
    }
}

/// Per-plugin persisted JSON
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Area {
    Data,
    Settings,
}

impl Area {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        match name {
            "data" => Some(Area::Data),
            "settings" => Some(Area::Settings),
            _ => None,
        }
    }
}

/// A call to Discord's API as the signed-in user. `path` is without the /api/vN prefix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApiRequest {
    #[serde(default = "get")]
    pub method: String,
    pub path: String,
    #[serde(default)]
    pub body: Option<Value>,
}

/// The only authenticated API capability currently needed by built-in plugins. Never allow arbitrary guilds or DMs.
pub const PROFILES_ROUTE: &str = "/channels/1575191153672986694/messages";

impl ApiRequest {
    pub fn validate_profiles_route(&self) -> Result<(), &'static str> {
        let method = self.method.trim().to_ascii_uppercase();
        let method = if method.is_empty() { "GET" } else { method.as_str() };
        let (route, query) = self.path.split_once('?').map_or((self.path.as_str(), None), |(path, query)| (path, Some(query)));
        if route != PROFILES_ROUTE {
            return Err("discord.request: endpoint is not allowed");
        }
        match method {
            "GET" if self.body.is_none() => {
                let mut limit = false;
                let mut cursor = false;
                if let Some(query) = query {
                    for entry in query.split('&') {
                        let (key, value) = entry.split_once('=').ok_or("discord.request: invalid profiles query")?;
                        if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                            return Err("discord.request: invalid profiles query");
                        }
                        match key {
                            "limit" if !limit && value.parse::<u8>().is_ok_and(|n| (1..=100).contains(&n)) => limit = true,
                            "before" | "after" if !cursor && value.len() <= 20 && value.parse::<u64>().is_ok_and(|n| n > 0) => cursor = true,
                            _ => return Err("discord.request: invalid profiles query"),
                        }
                    }
                }
                Ok(())
            }
            "POST" if query.is_none() => {
                let Some(object) = self.body.as_ref().and_then(Value::as_object) else {
                    return Err("discord.request: expected a profile message");
                };
                let Some(content) = object.get("content").and_then(Value::as_str) else {
                    return Err("discord.request: expected a profile message");
                };
                if object.len() != 1 || content.encode_utf16().count() > 2000 {
                    return Err("discord.request: expected a profile message");
                }
                let Some(mut profile) = content.strip_prefix("ecp1 ").and_then(|json| serde_json::from_str::<Value>(json).ok()) else {
                    return Err("discord.request: expected a profile message");
                };
                if !profile.is_object() || crate::privacy::sanitize(&mut profile) {
                    return Err("discord.request: private fields are not allowed in shared profiles");
                }
                Ok(())
            }
            _ => Err("discord.request: method or body is not allowed"),
        }
    }
}

fn get() -> String {
    "GET".into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApiResponse {
    pub status: u16,
    pub body: Value,
}

pub trait Host: Send + Sync + 'static {
    fn log(&self, plugin: &str, level: Level, message: &str);
    fn read(&self, plugin: &str, area: Area) -> Option<String>;
    fn write(&self, plugin: &str, area: Area, json: &str);
    /// Distinguish an absent file from an unreadable one so a failed read cannot seed empty storage.
    fn try_read(&self, plugin: &str, area: Area) -> std::io::Result<Option<String>> {
        Ok(self.read(plugin, area))
    }

    /// Hosts with fallible storage report errors to JavaScript before its in-memory state commits.
    fn try_write(&self, plugin: &str, area: Area, json: &str) -> std::io::Result<()> {
        self.write(plugin, area, json);
        Ok(())
    }

    fn toast(&self, plugin: &str, text: &str);
    /// The host adds the token; it never reaches JavaScript. Err is shown to the plugin as a rejected promise.
    fn api(&self, plugin: &str, request: &ApiRequest) -> Result<ApiResponse, String>;
    /// Starts `discord.request` number `request` on the host's own thread. When true, the answer goes to
    /// `Engine::api_answered`; false asks for the synchronous [`Host::api`] answer instead.
    fn api_async(&self, _plugin: &str, _request: u32, _request_data: &ApiRequest) -> bool {
        false
    }
    /// The signed-in user as JSON (`id`, `username`, ...), once the client has one
    fn me(&self) -> Option<String> {
        None
    }
    /// The language Endcord's pages are in, as a code like `en` or `tr`
    fn language(&self) -> String {
        "en".into()
    }
    /// Shows a pet that walks over the client's window (`ui.pet`) from its JSON spec. Returns its number, or 0 when the
    /// host draws none.
    fn pet(&self, _plugin: &str, _spec: &str) -> u32 {
        0
    }
    /// Takes away the pet `pet` made
    fn unpet(&self, _plugin: &str, _pet: u32) {}
    /// Puts text on the clipboard (`ui.copy`)
    fn copy(&self, _plugin: &str, _text: &str) {}
    /// Starts `net.fetch` number `request` (`{ url, method, headers, body }`); the answer goes to `Engine::fetched`.
    /// A host that fetches nothing never answers.
    fn fetch(&self, _plugin: &str, _request: u32, _json: &str) {}
    /// The same request answered before this returns, within a couple of seconds (`net.fetchSync`), as
    /// `{ status, body }` or `{ error }` JSON
    fn fetch_now(&self, _plugin: &str, _json: &str) -> String {
        r#"{"error":"fetchSync isn't available here"}"#.into()
    }
    /// Plays the sound at an https address, `volume` 0 to 100 (`ui.playSound`); false when it can't
    fn play_sound(&self, _plugin: &str, _url: &str, _volume: f64) -> bool {
        false
    }
    /// The channel the user last typed in, the best guess at the one they're viewing
    fn current_channel(&self) -> Option<String> {
        None
    }
    /// Opens an http(s) address in the browser (`ui.open`)
    fn open(&self, _plugin: &str, _url: &str) {}
    /// Sets the client window's title; empty gives it back (`ui.setTitle`)
    fn title(&self, _plugin: &str, _title: &str) {}
    /// Holds back a key (`F1` … `F12`) from the client while `on`; false when the host can't
    fn block_key(&self, _plugin: &str, _key: &str, _on: bool) -> bool {
        false
    }
    /// Adds an item to the client's message context menu. False when the client has no menu to add it to.
    fn message_menu_item(&self, _plugin: &str, _key: &str, _label: &str, _channels: &[u64]) -> bool {
        false
    }
    fn unmessage_menu_item(&self, _plugin: &str, _key: &str) {}

    /// Marks a deleted message for the built-in Message Logger. False when the client cannot tint it.
    fn mark_deleted(&self, _id: &str, _on: bool) -> bool {
        false
    }
    /// Publish Message Logger's menu state without waiting for the engine on the UI thread.
    fn history_state(&self, _id: &str, _channel: &str, _gone: bool, _edited: bool) {}
    fn clear_history_state(&self) {}

    /// None rejects the action. An accepted action returns its delivery ticket.
    /// A synchronous host returns "applied" after handling the update.
    fn change_logged_message(&self, _delete: bool, _message: &str) -> Option<String> {
        None
    }
    /// Lays `fields` (JSON) over every user object with id `user` (or `@me`) the client receives (`ui.overrideUser`).
    /// Returns a handle, 0 when the host can't.
    fn override_user(&self, _plugin: &str, _user: &str, _fields: &str) -> u32 {
        0
    }
    /// Takes an override away again
    fn unoverride(&self, _plugin: &str, _handle: u32) {}
    /// A stand-in hash for the picture at `url` (https), usable where the client expects an avatar, banner or badge icon
    /// hash (`ui.image`). None when the host can't show it.
    fn image(&self, _plugin: &str, _url: &str) -> Option<String> {
        None
    }
    /// Forgets a stopped plugin's pictures
    fn unimage(&self, _plugin: &str) {}
}

#[cfg(test)]
mod api_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn authenticated_api_is_not_a_general_discord_rest_client() {
        let get = |path: &str| ApiRequest { method: "GET".into(), path: path.into(), body: None };
        assert!(get(PROFILES_ROUTE).validate_profiles_route().is_ok());
        assert!(get(&format!("{PROFILES_ROUTE}?limit=100&before=42")).validate_profiles_route().is_ok());
        for path in [
            "/users/@me",
            "/channels/1/messages",
            "/users/@me/settings",
            "/channels/1575191153672986694/messages/42",
            "/channels/1575191153672986694/messages?limit=101",
            "/channels/1575191153672986694/messages?limit=10&limit=1",
            "/channels/1575191153672986694/messages?after=1&before=2",
            "/channels/1575191153672986694/messages?limit=10%26after=1",
        ] {
            assert!(get(path).validate_profiles_route().is_err(), "{path}");
        }
        let mut post = ApiRequest { method: "POST".into(), path: PROFILES_ROUTE.into(), body: Some(json!({"content":"ecp1 {\"username\":\"profile\"}"})) };
        assert!(post.validate_profiles_route().is_ok());
        post.body = Some(json!({"content":"ecp1 {\"email\":\"private\"}"}));
        assert!(post.validate_profiles_route().is_err());
        post.body = Some(json!({"content":"arbitrary message"}));
        assert!(post.validate_profiles_route().is_err());
        post.body = Some(json!({"content":"ecp1 {}", "other":true}));
        assert!(post.validate_profiles_route().is_err());
    }
}
