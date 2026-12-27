//! Everything the loader looks for in a Discord build, run against its executable on disk: what a new build still has,
//! what it broke, and what that turns off. `endcord-check` prints it. Built for Linux or macOS it skips the sites only
//! the Windows loader hooks.

use std::time::Instant;

use endcord_sigscan::{Function, Image, Manifest};
use serde::Serialize;

use crate::scan::{LazyIndex, MANIFEST};
#[cfg(any(windows, unix))]
use crate::{actions, member_since, serde_hooks, telemetry, typing};
use crate::{native_map, settings_map};

#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub name: String,
    /// What stops working when this fails
    pub feature: &'static str,
    /// What was found, or why it wasn't
    pub result: Result<String, String>,
    pub millis: u128,
}

impl Check {
    pub fn ok(&self) -> bool {
        self.result.is_ok()
    }
}

/// Whether the loader could put a hook on `function`: its first instructions decode and can be moved
fn hookable(image: &Image<'_>, function: Function) -> Result<String, String> {
    if function.guessed {
        return Err(format!("{:#x} has no exception-table entry, so its bounds are only guessed", function.begin));
    }
    let code = image.read(function.begin, (function.end - function.begin) as usize).ok_or("its code isn't readable")?;
    endcord_hook::plan(code, u64::from(function.begin)).map_err(|error| format!("{:#x} can't be hooked: {error}", function.begin))?;
    Ok(format!("{:#x}", function.begin))
}

fn timed(name: impl Into<String>, feature: &'static str, run: impl FnOnce() -> Result<String, String>) -> Check {
    let started = Instant::now();
    let result = run();
    Check { name: name.into(), feature, result, millis: started.elapsed().as_millis() }
}

pub fn run(image: &Image<'_>) -> Vec<Check> {
    let index = LazyIndex::new(image);
    let mut checks = Vec::new();

    // The manifest: today only the gateway handler
    let started = Instant::now();
    let manifest = Manifest::parse(MANIFEST).expect("the manifest is checked by the tests");
    let (xrefs, table) = index.get();
    for resolved in manifest.resolve(image, xrefs, table) {
        let result = match resolved.outcome.found() {
            Some(function) => hookable(image, function),
            None => Err(format!("{:?}", resolved.outcome)),
        };
        checks.push(Check { name: resolved.name.to_owned(), feature: "gateway events for plugins", result, millis: started.elapsed().as_millis() });
    }

    checks.push(timed("settings sidebar", "Endcord's rows in User Settings", || {
        settings_map::derive(image, xrefs, table).map(|map| format!("{} sections, group table {:#x}", map.groups, map.group_table))
    }));

    let started = Instant::now();
    let builders = native_map::resolve_page_builders(image, &[]);
    let result = builders.as_ref().map(|found| format!("all {} verified", found.len())).map_err(Clone::clone);
    checks.push(Check { name: "page builders".into(), feature: "the settings pages", result, millis: started.elapsed().as_millis() });
    checks.push(timed("page layouts", "the settings pages", || {
        native_map::search(image, native_map::layouts_for(image)).map(|found| format!("all {} unchanged", found.len()))
    }));
    checks.push(timed("hitbox flag", "the settings pages' popups", || {
        let accessor = builders
            .clone()?
            .into_iter()
            .zip(native_map::builders_for(image))
            .find(|(_, builder)| builder.name == "interactivity_of")
            .map(|(rva, _)| rva)
            .ok_or("no interactivity_of")?;
        native_map::hitbox_site(image, accessor, None).map(|site| format!("set at {site:#x}"))
    }));
    checks.push(timed("icon names", "icons on the settings pages", || {
        let numbers = native_map::icon_numbers(image)?;
        let missing: Vec<&str> = native_map::ICON_NAMES.iter().zip(&numbers).filter(|(_, number)| number.is_none()).map(|((name, _), _)| *name).collect();
        if missing.is_empty() { Ok(format!("all {} found", numbers.len())) } else { Err(format!("gone: {}", missing.join(", "))) }
    }));

    #[cfg(any(windows, unix))]
    hooked_sites(image, &index, &mut checks);
    checks
}

/// What the loader hooks beyond the manifest
#[cfg(any(windows, unix))]
fn hooked_sites(image: &Image<'_>, index: &LazyIndex<'_, '_>, checks: &mut Vec<Check>) {
    let sites = serde_hooks::derive(index);
    for (name, feature, site) in [
        ("message body", "plugins changing messages you send", sites.message),
        ("voice state", "plugins changing your voice state", sites.voice),
        ("profile parser", "profile plugins (CustomProfile, badges)", sites.profile),
        ("attachment", "plugins renaming your uploads", sites.attachment),
        ("media loader", "pictures from plugins", sites.media),
    ] {
        let result = match site {
            Some(site) => hookable(image, Function { begin: site.begin, end: site.end, guessed: false }).map(|at| {
                let arg = if site.arg == 1 { ", second argument" } else { "" };
                format!("{at}, field at {:#x}{arg}", site.offset)
            }),
            None => Err("not found".into()),
        };
        checks.push(Check { name: name.into(), feature, result, millis: 0 });
    }
    checks.push(Check { name: "edit body".into(), feature: "plugins changing messages you edit", result: serde_hooks::check_edit(image), millis: 0 });

    checks.push(timed("typing", "hiding your typing", || typing::derive(index).and_then(|function| hookable(image, function))));
    checks.push(timed("member since", "CustomProfile's Member Since date", || member_since::derive(image).and_then(|function| hookable(image, function))));
    checks
        .push(timed("telemetry blocker", "blocking Discord telemetry and metrics", || telemetry::derive(index).and_then(|function| hookable(image, function))));
    checks.push(timed("your actions", "notices about your own friend, group and server actions", || {
        let found = actions::derive(index);
        let kinds = [0, 1, 2].map(|kind| found.iter().filter(|(k, _)| *k == kind).count());
        match kinds {
            [0, ..] | [_, 0, _] | [.., 0] => Err(format!("found {kinds:?} of relationships, group DMs and leaving a server")),
            _ => Ok(format!("{} functions", found.len())),
        }
    }));
}

/// Additional capabilities that ship separately from the original core checks.
pub fn extra(image: &Image<'_>) -> Vec<Check> {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    if image.format() == endcord_sigscan::Format::Elf && image.arch() == endcord_sigscan::Arch::X86_64 {
        return vec![timed("message history actions", "Message Logger's native context actions and deleted color", || {
            let menu = crate::message_history::check(image);
            let tint = crate::message_tint::check(image);
            match (menu, tint) {
                (Ok(menu), Ok(())) => Ok(format!("{menu}; deleted color verified")),
                (Err(menu), Err(tint)) => Err(format!("menu: {menu}; deleted color: {tint}")),
                (Err(menu), _) => Err(format!("menu: {menu}")),
                (_, Err(tint)) => Err(format!("deleted color: {tint}")),
            }
        })];
    }
    if image.format() == endcord_sigscan::Format::Pe && image.arch() == endcord_sigscan::Arch::X86_64 {
        return vec![timed("message history actions", "Message Logger's native context actions, plugin rows and deleted color", || {
            let menu = crate::message_history_win::check(image);
            let tint = crate::message_tint::check(image);
            match (menu, tint) {
                (Ok(menu), Ok(())) => Ok(format!("{menu}; deleted color verified")),
                (Err(menu), Err(tint)) => Err(format!("menu: {menu}; deleted color: {tint}")),
                (Err(menu), _) => Err(format!("menu: {menu}")),
                (_, Err(tint)) => Err(format!("deleted color: {tint}")),
            }
        })];
    }
    let _ = image;
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs an installed Phoenix executable"]
    fn everything_checks_out_on_the_installed_build() {
        let path = std::env::var_os("ENDCORD_PHOENIX_EXE")
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::var_os("LOCALAPPDATA").map(|local| std::path::PathBuf::from(local).join("DiscordPhoenix").join("app").join("Discord.exe")))
            .expect("set ENDCORD_PHOENIX_EXE to the Phoenix executable");
        let bytes = std::fs::read(&path).unwrap();
        let image = Image::parse(&bytes, endcord_sigscan::Layout::File).unwrap();
        let checks = run(&image);
        let failed: Vec<_> = checks.iter().filter(|check| !check.ok()).collect();
        assert!(failed.is_empty(), "{failed:#?}");
        assert!(checks.len() >= 14, "{} checks", checks.len());
    }
}
