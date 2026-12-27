//! What a plugin may reach beyond its settings, storage, log and timers. It lists them in
//! `definePlugin({ permissions })`, and the engine refuses the rest.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Permission {
    /// Legacy combined gateway capability.
    Gateway,
    #[serde(rename = "gateway-read")]
    GatewayRead,
    #[serde(rename = "gateway-write")]
    GatewayWrite,
    #[serde(rename = "ui-actions")]
    UiActions,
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
    pub const ALL: [Permission; 11] = [
        Permission::Gateway,
        Permission::GatewayRead,
        Permission::GatewayWrite,
        Permission::UiActions,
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
            Permission::GatewayRead => "gateway-read",
            Permission::GatewayWrite => "gateway-write",
            Permission::UiActions => "ui-actions",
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
