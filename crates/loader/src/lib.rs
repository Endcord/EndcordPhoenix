//! The library loaded into Discord Phoenix.
//!
//! The launcher loads it into Discord's suspended process and calls [`endcord_init`] before Discord's main thread first
//! runs. Init finds the functions in the manifest, and if every one resolves (the gate), starts the plugin engine and
//! hooks them; if any doesn't, it hooks nothing, says why in `status.json`, and Discord starts as if Endcord weren't
//! there. Nothing here may take Discord down: every way in is wrapped so a failure ends in "unchanged".

pub mod gateway;
pub mod host;
pub mod log;
pub mod native_map;
pub mod overrides;
pub mod plugins;
pub mod scan;
pub mod settings_map;

// The gate is optional: `mod gate` only exists when its `src/gate` folder is present, which `build.rs` turns into
// `cfg(gate)`. Delete the folder and the loader builds and runs without the gate.
#[cfg(all(windows, gate))]
mod gate;

#[cfg(windows)]
pub mod actions;
pub mod gif;
#[cfg(windows)]
mod native_page;
#[cfg(windows)]
mod net;
#[cfg(windows)]
mod notify;
#[cfg(windows)]
mod pets;
#[cfg(windows)]
pub mod serde_hooks;
#[cfg(windows)]
pub mod images;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod sound;
#[cfg(windows)]
pub mod typing;
#[cfg(windows)]
mod window;

#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub use windows::endcord_init;
