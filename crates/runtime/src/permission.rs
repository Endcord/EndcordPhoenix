//! What a plugin may reach beyond its settings, storage, log, toasts, timers and commands. It lists them in
//! `definePlugin({ permissions })`, and the engine refuses the rest.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Permission {
    /// `gateway.on`, `gateway.intercept` and `gateway.onSend`
    Gateway,
    /// `state.get`, `state.list` and `state.info`
    State,
    /// `http.onRequest` and `http.onResponse`
    Requests,
    /// User-authorized calls to the Endcord profiles channel only.
    #[serde(rename = "discord-api")]
    DiscordApi,
    /// `net.fetch`, `net.fetchSync` and `ui.playSound`, which download from other sites
    Net,
    /// `ui.overrideUser` and `ui.image`
    Users,
    /// `ui.copy`
    Clipboard,
    /// `ui.open`
    Open,
}

impl Permission {
    pub const ALL: [Permission; 8] = [
        Permission::Gateway,
        Permission::State,
        Permission::Requests,
        Permission::DiscordApi,
        Permission::Net,
        Permission::Users,
        Permission::Clipboard,
        Permission::Open,
    ];

    /// As a plugin writes it
    pub fn name(self) -> &'static str {
        match self {
            Permission::Gateway => "gateway",
            Permission::State => "state",
            Permission::Requests => "requests",
            Permission::DiscordApi => "discord-api",
            Permission::Net => "net",
            Permission::Users => "users",
            Permission::Clipboard => "clipboard",
            Permission::Open => "open",
        }
    }
}
