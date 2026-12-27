//! Endcord Phoenix's plugin engine. See docs/ARCHITECTURE.md and types/endcord.d.ts.

mod engine;
mod host;
mod media;
mod permission;
mod privacy;
mod standin;
mod state;
mod thread;

pub use engine::{Author, CommandInfo, ENDCORD_VERSION, Engine, Error, Options, Outcome, PluginInfo, Wants, platform};
pub use host::{ApiRequest, ApiResponse, Area, Host, Level, PROFILES_ROUTE};
pub use permission::Permission;
pub use privacy::{clean_json as clean_plugin_json, public_user as plugin_public_user, ready_json as clean_plugin_ready, sanitize as sanitize_plugin_value};
pub use standin::{LogLine, StandIn};
pub use thread::EngineThread;
