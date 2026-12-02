//! The library loaded into Discord Phoenix.
//!
//! The launcher loads it into Discord's suspended process and calls [`endcord_init`] before Discord's main thread first
//! runs. Init finds the functions in the manifest, and if every one resolves (the gate), starts the plugin engine and
//! hooks them; if any doesn't, it hooks nothing, says why in `status.json`, and Discord starts as if Endcord weren't
//! there. Nothing here may take Discord down: every way in is wrapped so a failure ends in "unchanged".

pub mod gateway;
pub mod host;
pub mod log;
pub mod plugins;
pub mod scan;

#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub use windows::endcord_init;
