//! Endcord Phoenix's plugin engine. See docs/ARCHITECTURE.md and types/endcord.d.ts.

mod engine;
mod host;
mod permission;
mod standin;
mod thread;

pub use engine::{Author, CommandInfo, ENDCORD_VERSION, Engine, Error, Options, Outcome, PluginInfo, Wants, platform};
pub use host::{ApiRequest, ApiResponse, Area, Host, Level};
pub use permission::Permission;
pub use standin::{LogLine, StandIn};
pub use thread::EngineThread;
