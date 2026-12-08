//! The engine's view of Phoenix: plugin files under Endcord's folder, the log, and who is signed in.

use std::fs;
use std::sync::{Arc, RwLock};

use endcord_common::{Paths, write_atomic};
use endcord_runtime::{ApiRequest, ApiResponse, Area, Host, Level};

use crate::log::Log;

pub struct PhoenixHost {
    paths: Paths,
    log: Arc<Log>,
    me: RwLock<Option<String>>,
}

impl PhoenixHost {
    pub fn new(paths: Paths, log: Arc<Log>) -> Self {
        Self { paths, log, me: RwLock::default() }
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
        self.log.write(plugin, level, message);
    }

    fn read(&self, plugin: &str, area: Area) -> Option<String> {
        fs::read_to_string(self.file(plugin, area)).ok()
    }

    fn write(&self, plugin: &str, area: Area, json: &str) {
        if let Err(error) = write_atomic(&self.file(plugin, area), json.as_bytes()) {
            self.log.write(plugin, Level::Error, &format!("couldn't save {area:?}: {error}"));
        }
    }

    fn toast(&self, plugin: &str, text: &str) {
        // No in-client UI yet (roadmap phase 5): the toast is logged, and the Endcord app shows the log
        self.log.write(plugin, Level::Info, &format!("toast: {text}"));
    }

    fn api(&self, _plugin: &str, _request: &ApiRequest) -> Result<ApiResponse, String> {
        Err("discord.request isn't available yet: this build of Endcord Phoenix doesn't hook Discord's HTTP client".into())
    }

    fn me(&self) -> Option<String> {
        self.me.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }
}
