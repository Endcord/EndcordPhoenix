//! What Endcord's pages inside Discord's settings show, as plain data: a title, then headings, lines of text and rows
//! with a switch, in order. The loader draws this with Discord's own components; keeping the content here means it is
//! tested without Discord. A switch writes the files the loader watches, so a change takes effect within a second.
//!
//! The pages follow Endcord's own settings tabs (Endcord, Plugins, Themes, Updater, Backup & Restore, Diagnostics):
//! their sections, wording and order, kept to what means something in the native client. Phoenix has no CSS, no
//! QuickCSS and no web plugins, so what Endcord offers for those isn't here. Discord's switch row is the one control
//! measured so far, so a button is a switch that flips back, and what a switch can't hold (a number, a piece of text)
//! is shown with the file it is set in.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};

use crate::{Config, Paths, Status, backup, tab, theme, update, valid_plugin_id, write_atomic};

/// Something a row opens: a folder or file in Explorer, or a page in the browser
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Home,
    Plugins,
    Themes,
    Backups,
    /// The log file itself, which also holds every notification a plugin raised
    Log,
    /// The source repository on GitHub
    Source,
    /// Its releases page, with what each version changed
    Releases,
}

impl Place {
    /// The path or address to open. Folders are made first, so there is something to open.
    pub fn target(self, paths: &Paths) -> io::Result<String> {
        let folder = |path: std::path::PathBuf| -> io::Result<String> {
            fs::create_dir_all(&path)?;
            Ok(path.display().to_string())
        };
        let repository = || update::repository(&Config::load(paths));
        match self {
            Place::Home => folder(paths.root.clone()),
            Place::Plugins => folder(paths.plugins()),
            Place::Themes => folder(paths.themes()),
            Place::Backups => folder(paths.backups()),
            Place::Log => {
                fs::create_dir_all(paths.logs())?;
                Ok(paths.log().display().to_string())
            }
            Place::Source => Ok(format!("https://github.com/{}", repository())),
            Place::Releases => Ok(format!("https://github.com/{}/releases", repository())),
        }
    }
}

/// What flipping a row's switch does
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Turn a plugin on or off
    Plugin(String),
    /// A plugin's on/off option
    Flag { plugin: String, key: String },
    /// One choice of a plugin's pick-one option; switching it on picks it
    Choice { plugin: String, key: String, value: Value },
    /// Use a theme (None: Discord's own colours)
    Theme(Option<String>),
    /// Update when `endcord-launch` starts Discord
    AutoUpdate,
    /// Count pre-releases as updates
    Prereleases,
    /// Save the settings to a new backup (a button)
    Export,
    /// Replace the settings with this backup's (a button)
    Import(String),
    /// Open something (a button)
    Open(Place),
    /// Close Discord and start it again through `endcord-launch`; `plain` starts it without Endcord (a button)
    Relaunch { plain: bool },
}

/// What the loader does after a switch, beyond the files [`act`] wrote
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Open this path or address
    Open(String),
    Relaunch {
        plain: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub action: Action,
    pub label: String,
    pub description: String,
    pub on: bool,
}

/// One piece of a page, top to bottom
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    /// A section's title, like Endcord's group titles ("Quick Actions", "General")
    Heading(String),
    Text(String),
    Row(Row),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    pub title: String,
    pub blocks: Vec<Block>,
}

impl Page {
    /// The rows, in order; a switch callback names its row by this position
    pub fn rows(&self) -> impl Iterator<Item = &Row> {
        self.blocks.iter().filter_map(|block| match block {
            Block::Row(row) => Some(row),
            _ => None,
        })
    }

    pub fn row(&self, index: usize) -> Option<&Row> {
        self.rows().nth(index)
    }

    /// The lines of text (not the headings)
    pub fn lines(&self) -> impl Iterator<Item = &str> {
        self.blocks.iter().filter_map(|block| match block {
            Block::Text(text) => Some(text.as_str()),
            _ => None,
        })
    }

    pub fn headings(&self) -> impl Iterator<Item = &str> {
        self.blocks.iter().filter_map(|block| match block {
            Block::Heading(text) => Some(text.as_str()),
            _ => None,
        })
    }

    /// Keeps at most `limit` rows, and everything above the first row dropped
    pub fn truncate_rows(&mut self, limit: usize) {
        let mut rows = 0;
        let cut = self.blocks.iter().position(|block| {
            if matches!(block, Block::Row(_)) {
                rows += 1;
            }
            rows > limit
        });
        if let Some(cut) = cut {
            self.blocks.truncate(cut);
        }
    }

    fn heading(&mut self, text: impl Into<String>) {
        self.blocks.push(Block::Heading(text.into()));
    }

    fn text(&mut self, text: impl Into<String>) {
        self.blocks.push(Block::Text(text.into()));
    }

    fn switch(&mut self, action: Action, label: impl Into<String>, description: impl Into<String>, on: bool) {
        self.blocks.push(Block::Row(Row { action, label: label.into(), description: description.into(), on }));
    }

    /// A button: a switch that is always off and flips back after it is used
    fn button(&mut self, action: Action, label: impl Into<String>, description: impl Into<String>) {
        self.switch(action, label, description, false);
    }
}

/// What the engine read from a plugin's file
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PluginMeta {
    pub name: String,
    pub description: String,
    /// `popular`, `new`, …
    pub tags: Vec<String>,
    /// The settings schema as the plugin declared it: `{ key: { type, default, description, options?, min?, max? } }`
    pub settings: Value,
}

/// Every loaded plugin's [`PluginMeta`], by id. Plugins missing from it get a name made from their id and no options.
pub type Catalog = BTreeMap<String, PluginMeta>;

fn prettify(id: &str) -> String {
    id.split(['-', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            chars.next().map(|first| first.to_uppercase().chain(chars).collect::<String>()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn now_millis() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or(0)
}

fn ago(millis: u64) -> String {
    let minutes = now_millis().saturating_sub(millis) / 60_000;
    match minutes {
        0 => "just now".into(),
        1..=59 => format!("{minutes} min ago"),
        60..=1439 => format!("{} h ago", minutes / 60),
        _ => format!("{} days ago", minutes / 1440),
    }
}

/// A pick-one option's choices, as (label, value)
fn choices(setting: &Value) -> Vec<(String, Value)> {
    setting
        .get("options")
        .and_then(Value::as_array)
        .map(|options| {
            options
                .iter()
                .filter_map(|option| {
                    let value = option.get("value")?.clone();
                    let label = option.get("label").and_then(Value::as_str).map(str::to_owned).unwrap_or_else(|| shown(&value));
                    Some((label, value))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Whether `value` is one `setting` accepts; the same rule the engine applies
fn accepts(setting: &Value, value: &Value) -> bool {
    match setting.get("type").and_then(Value::as_str) {
        Some("boolean") => value.is_boolean(),
        Some("number") => value.as_f64().is_some_and(|number| {
            number.is_finite()
                && setting.get("min").and_then(Value::as_f64).is_none_or(|min| number >= min)
                && setting.get("max").and_then(Value::as_f64).is_none_or(|max| number <= max)
        }),
        Some("select") => choices(setting).iter().any(|(_, choice)| choice == value),
        _ => value.is_string(),
    }
}

fn saved_settings(paths: &Paths, plugin: &str) -> Map<String, Value> {
    fs::read(paths.settings(plugin))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default()
}

/// A plugin's settings as they stand: the saved value of each declared key when it is valid, else the default
pub fn setting_values(paths: &Paths, plugin: &str, schema: &Value) -> Map<String, Value> {
    let saved = saved_settings(paths, plugin);
    let mut values = Map::new();
    for (key, setting) in schema.as_object().into_iter().flatten() {
        let value = saved.get(key).filter(|value| accepts(setting, value)).or_else(|| setting.get("default")).cloned().unwrap_or(Value::Null);
        values.insert(key.clone(), value);
    }
    values
}

/// Writes one setting into the plugin's settings file, keeping the rest; the loader applies it within a second
pub fn set_setting(paths: &Paths, plugin: &str, key: &str, value: Value) -> io::Result<()> {
    if !valid_plugin_id(plugin) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a plugin id"));
    }
    let mut saved = saved_settings(paths, plugin);
    saved.insert(key.to_owned(), value);
    write_atomic(&paths.settings(plugin), &serde_json::to_vec_pretty(&Value::Object(saved)).map_err(io::Error::other)?)
}

/// A value as a person reads it
fn shown(value: &Value) -> String {
    match value {
        Value::String(text) if text.is_empty() => "empty".into(),
        Value::String(text) if text.chars().count() > 60 => format!("\"{}…\"", text.chars().take(60).collect::<String>()),
        Value::String(text) => format!("\"{text}\""),
        other => other.to_string(),
    }
}

/// The rows for a plugin's options, under its own row while it is on (Endcord shows them in the plugin's modal)
fn plugin_options(page: &mut Page, paths: &Paths, id: &str, name: &str, schema: &Value) {
    let values = setting_values(paths, id, schema);
    let file = format!(r"settings\{id}.json");
    for (key, setting) in schema.as_object().into_iter().flatten() {
        let title = setting.get("description").and_then(Value::as_str).filter(|text| !text.is_empty()).map(str::to_owned).unwrap_or_else(|| prettify(key));
        let value = values.get(key).cloned().unwrap_or(Value::Null);
        let about = format!("{name} setting");
        match setting.get("type").and_then(Value::as_str) {
            Some("boolean") => page.switch(Action::Flag { plugin: id.into(), key: key.clone() }, title, about, value == Value::Bool(true)),
            Some("select") => {
                for (label, choice) in choices(setting) {
                    let on = choice == value;
                    page.switch(Action::Choice { plugin: id.into(), key: key.clone(), value: choice }, format!("{title}: {label}"), about.clone(), on);
                }
            }
            _ => page.text(format!("{name} · {title}: {}. Set in {file} in Endcord's folder.", shown(&value))),
        }
    }
}

const RELAUNCH: &str = "Relaunch Discord";

fn theme_name(paths: &Paths) -> String {
    theme::active(paths).map(|entry| entry.theme.name).unwrap_or_else(|| "Discord's own colours".into())
}

/// Endcord's main tab: who it is, the support card, quick actions
fn endcord(out: &mut Page, paths: &Paths, version: &str) {
    let plugins = tab::plugin_rows(paths);
    let on = plugins.iter().filter(|row| row.enabled).count();
    out.title = "Endcord Settings".into();
    let mut tags = format!("Endcord Native v{version} · {on} plugins on");
    if theme::active(paths).is_some() {
        tags.push_str(&format!(" · theme {}", theme_name(paths)));
    }
    out.text(tags);

    out.heading("Support Endcord");
    out.text("Free and open source, always. Endcord is built in our spare time. If it makes Discord better for you, a star or a donation helps us keep testing, translating and shipping new features.");
    out.button(Action::Open(Place::Source), "Star on GitHub", "Opens Endcord Native on GitHub.");

    out.heading("Quick Actions");
    out.button(Action::Open(Place::Log), "Notification Log", "Endcord's log, with every notification a plugin raised.");
    out.button(Action::Relaunch { plain: false }, RELAUNCH, "Closes Discord and starts it again with Endcord.");
    out.button(Action::Open(Place::Home), "Open Settings Folder", "config.json, your plugins and themes, and each plugin's settings.");
    out.button(Action::Open(Place::Source), "View Source Code", "Endcord Native's code, on GitHub.");
}

/// Endcord's Plugins tab: the counts, then every plugin, popular ones first
fn plugins(out: &mut Page, paths: &Paths, catalog: &Catalog) {
    let rows = tab::plugin_rows(paths);
    let total = rows.len();
    let enabled = rows.iter().filter(|row| row.enabled).count();
    let tagged = |id: &str, tag: &str| catalog.get(id).is_some_and(|meta| meta.tags.iter().any(|t| t == tag));
    let fresh = rows.iter().filter(|row| tagged(&row.id, "new")).count();
    out.title = "Plugins".into();
    let mut counts = format!("Enabled {enabled} · Disabled {}", total - enabled);
    if fresh > 0 {
        counts.push_str(&format!(" · New {fresh}"));
    }
    counts.push_str(&format!(" · Total {total}"));
    out.text(counts);
    out.text("A switch takes effect within a second. A plugin's settings show under it while it is on.");

    let mut listed: Vec<(bool, String, String, &tab::PluginRow, Option<&PluginMeta>)> = rows
        .iter()
        .map(|row| {
            let meta = catalog.get(&row.id);
            let name = meta.map(|meta| meta.name.clone()).filter(|name| !name.is_empty()).unwrap_or_else(|| prettify(&row.id));
            let mut description = meta.map(|meta| meta.description.clone()).unwrap_or_default();
            if !row.builtin {
                description = if description.is_empty() { "Your plugin".into() } else { format!("{description} (your plugin)") };
            }
            let mut badges = Vec::new();
            if tagged(&row.id, "new") {
                badges.push("New");
            }
            if tagged(&row.id, "popular") {
                badges.push("Popular");
            }
            if !badges.is_empty() {
                description = format!("{} · {description}", badges.join(" · "));
            }
            (tagged(&row.id, "popular"), name, description, row, meta)
        })
        .collect();
    // As Endcord lists them: popular plugins first, then by name
    listed.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));

    out.heading("Plugins");
    for (_, name, description, row, meta) in listed {
        out.switch(Action::Plugin(row.id.clone()), name.clone(), description, row.enabled);
        if row.enabled
            && let Some(meta) = meta
        {
            plugin_options(out, paths, &row.id, &name, &meta.settings);
        }
    }

    out.heading("Your Plugins");
    out.button(Action::Open(Place::Plugins), "Open Plugins Folder", "Add a plugin's .js file and it shows up in this list.");
}

/// Endcord's Themes tab, Local Themes
fn themes(out: &mut Page, paths: &Paths) {
    let config = Config::load(paths);
    out.title = "Themes".into();
    out.text(format!("In use: {}.", theme_name(paths)));
    out.heading("Local Themes");
    let active = config.theme.as_deref();
    out.switch(Action::Theme(None), "Discord's own colours", "No theme: Discord as it ships.", theme::active(paths).is_none());
    for entry in theme::themes(paths) {
        let description = if entry.theme.description.is_empty() { format!("By {}", entry.theme.author) } else { entry.theme.description.clone() };
        let on = active == Some(entry.id.as_str());
        out.switch(Action::Theme(Some(entry.id)), entry.theme.name, description, on);
    }
    out.button(Action::Open(Place::Themes), "Open Themes Folder", "Add a theme's .json file and it shows up here.");
    out.button(Action::Relaunch { plain: false }, RELAUNCH, "Endcord paints Discord's colours as Discord starts, so a new theme shows after a relaunch.");
}

/// Endcord's Updater tab
fn updater(out: &mut Page, paths: &Paths, version: &str) {
    let config = Config::load(paths);
    out.title = "Endcord Updater".into();
    out.switch(
        Action::AutoUpdate,
        "Automatically update",
        "Install a newer release without asking, each time endcord-launch starts Discord.",
        config.auto_update,
    );
    out.switch(Action::Prereleases, "Include pre-releases", "Test builds count as updates too.", config.prerelease_updates);

    out.heading("Repo");
    out.text(update::repository(&config));

    out.heading("Updates");
    out.text(format!("Endcord Native {version}."));
    out.text(match update::load_check(paths) {
        Some(check) if check.available => format!("{} is available (checked {}).", check.latest.unwrap_or_default(), ago(check.checked_at)),
        Some(check) if check.problem.is_some() => format!("The last check didn't finish: {} ({}).", check.problem.unwrap_or_default(), ago(check.checked_at)),
        Some(check) => format!("Up to date (checked {}).", ago(check.checked_at)),
        None => "Not checked yet: endcord-launch checks when it starts Discord.".into(),
    });
    if let Some(staged) = update::staged(paths) {
        out.text(format!("Version {} is downloaded and goes in the next time Endcord starts Discord.", staged.version));
    }
    out.button(Action::Open(Place::Releases), "What's New", "Every release and what it changed, on GitHub.");
}

/// Endcord's Backup & Restore tab
fn backup_restore(out: &mut Page, paths: &Paths) {
    out.title = "Backup & Restore".into();
    out.text("You can import and export your Endcord settings as a JSON file. This allows you to easily transfer your settings to another device, or recover your settings after reinstalling Endcord or Discord.");
    out.heading("Settings Export contains:");
    out.text("Which plugins are on, Plugin Settings, the theme and the update options.");
    out.button(Action::Export, "Export Settings", "Saves a backup in the backups folder in Endcord's folder, and opens it.");

    out.heading("Import Settings");
    out.text("Importing a settings file will overwrite your current settings. They are exported first, so an import can be undone.");
    let found = backup::list(paths);
    if found.is_empty() {
        out.text("No backups yet. Export one, or put an Endcord Native backup in the backups folder.");
    }
    for entry in found.into_iter().take(10) {
        let label = entry.name.trim_end_matches(".json").to_owned();
        out.button(Action::Import(entry.name), format!("Import {label}"), format!("Saved {}.", ago(entry.created_at)));
    }
    out.button(Action::Open(Place::Backups), "Open Backups Folder", "Copy a backup there from another PC to import it here.");
}

/// Endcord's Diagnostics tab: what the loader found, hooked and runs, and safe mode
fn diagnostics(out: &mut Page, paths: &Paths) {
    out.title = "Diagnostics".into();
    match Status::load(paths) {
        None => out.text("Endcord hasn't reported anything yet."),
        Some(status) => {
            out.heading("Endcord");
            let build = if status.discord.fingerprint.is_empty() { "an unknown build".to_owned() } else { format!("build {}", status.discord.fingerprint) };
            out.text(format!("Loader {} in Discord {build}.", status.loader_version));
            out.text(format!(
                "State: {}. It found Discord's code in {} ms{}.",
                status.state,
                status.scan_ms,
                if status.from_cache { " (from its cache)" } else { "" }
            ));
            if let Some(problem) = &status.problem {
                out.text(format!("Problem: {problem}"));
            }

            out.heading("Plugin health");
            let running = status.plugins.iter().filter(|plugin| plugin.running).count();
            out.text(format!("{running} plugins running."));
            let failed: Vec<_> = status.plugins.iter().filter_map(|plugin| plugin.error.as_ref().map(|error| (plugin, error))).collect();
            if failed.is_empty() {
                out.text("Every plugin that is on started without an error.");
            }
            for (plugin, error) in failed {
                let name = if plugin.name.is_empty() { plugin.id.as_str() } else { plugin.name.as_str() };
                out.text(format!("{name}: {error}"));
            }

            out.heading("Hooks");
            for hook in &status.hooks {
                match (&hook.problem, hook.active) {
                    (None, true) => out.text(format!("{}: on", hook.name)),
                    (Some(problem), true) => out.text(format!("{}: on ({problem})", hook.name)),
                    (problem, false) => out.text(format!("{}: off{}", hook.name, problem.as_ref().map(|problem| format!(" ({problem})")).unwrap_or_default())),
                }
            }

            out.heading("Gateway");
            let counters = &status.counters;
            out.text(format!(
                "{} frames received, {} events handed to plugins, {} changed and {} dropped by them.",
                counters.frames, counters.events, counters.replaced, counters.dropped
            ));
        }
    }

    out.heading("Safe mode");
    out.text("Starts Discord once without Endcord's plugins and themes, to see whether Endcord causes a problem. Starting Discord through endcord-launch brings them back.");
    out.button(Action::Relaunch { plain: true }, "Restart in safe mode", "Closes Discord and starts it again without Endcord.");
    out.button(Action::Open(Place::Log), "Open the Log", "What the loader and each plugin wrote, newest last.");
}

/// The page for `page`: `overview`, `plugins`, `themes`, `updates`, `backup` or `diagnostics`
pub fn build(paths: &Paths, page: &str, catalog: &Catalog, version: &str) -> Page {
    let mut out = Page::default();
    match page {
        "plugins" => plugins(&mut out, paths, catalog),
        "themes" => themes(&mut out, paths),
        "updates" => updater(&mut out, paths, version),
        "backup" => backup_restore(&mut out, paths),
        "diagnostics" => diagnostics(&mut out, paths),
        _ => endcord(&mut out, paths, version),
    }
    out
}

/// Carries out a row's switch. Returns what the loader still has to do: open something, or relaunch Discord.
pub fn act(paths: &Paths, action: &Action, on: bool) -> io::Result<Option<Effect>> {
    match action {
        Action::Plugin(id) => tab::set_plugin(paths, id, on).map(|()| None),
        Action::Flag { plugin, key } => set_setting(paths, plugin, key, Value::Bool(on)).map(|()| None),
        Action::Choice { plugin, key, value } if on => set_setting(paths, plugin, key, value.clone()).map(|()| None),
        Action::Theme(Some(id)) if on => theme::select(paths, Some(id)).map(|()| None),
        Action::Theme(Some(id)) => {
            if Config::load(paths).theme.as_deref() == Some(id.as_str()) {
                theme::select(paths, None)?;
            }
            Ok(None)
        }
        Action::Theme(None) if on => theme::select(paths, None).map(|()| None),
        Action::AutoUpdate | Action::Prereleases => {
            let mut config = Config::load(paths);
            if *action == Action::AutoUpdate {
                config.auto_update = on;
            } else {
                config.prerelease_updates = on;
            }
            config.save(paths).map(|()| None)
        }
        Action::Export if on => {
            backup::export(paths, now_millis(), None)?;
            Place::Backups.target(paths).map(|target| Some(Effect::Open(target)))
        }
        Action::Import(name) if on => backup::import(paths, name, now_millis()).map(|()| None),
        Action::Open(place) if on => place.target(paths).map(|target| Some(Effect::Open(target))),
        Action::Relaunch { plain } if on => Ok(Some(Effect::Relaunch { plain: *plain })),
        // A picked choice or theme stays picked, and a button only acts when it is switched on
        Action::Choice { .. } | Action::Theme(None) | Action::Export | Action::Import(_) | Action::Open(_) | Action::Relaunch { .. } => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::BUILTIN;

    fn scratch(name: &str) -> Paths {
        let root = std::env::temp_dir().join(format!("endcord-page-{name}-{}", std::process::id()));
        _ = fs::remove_dir_all(&root);
        Paths::at(root)
    }

    fn hide_typing() -> Catalog {
        let mut catalog = Catalog::new();
        catalog.insert(
            "hide-typing".into(),
            PluginMeta {
                name: "Hide Typing".into(),
                description: "Nobody shows as typing".into(),
                tags: vec!["popular".into()],
                settings: json!({
                    "where": { "type": "select", "default": "everywhere", "description": "Where to hide it",
                               "options": [{ "label": "Everywhere", "value": "everywhere" }, { "label": "Only in DMs", "value": "dms" }] },
                    "self": { "type": "boolean", "default": false, "description": "Hide your own too" },
                    "delay": { "type": "number", "default": 5, "min": 0, "max": 60, "description": "Seconds to wait" },
                    "note": { "type": "string", "default": "", "description": "A note" }
                }),
            },
        );
        catalog
    }

    #[test]
    fn the_plugins_page_lists_every_plugin_popular_first() {
        let paths = scratch("plugins");
        let catalog = hide_typing();
        let page = build(&paths, "plugins", &catalog, "0.1.0");
        assert_eq!(page.rows().count(), BUILTIN.len() + 1, "a switch per plugin and the folder button");
        let first = page.row(0).unwrap();
        assert_eq!(first.action, Action::Plugin("hide-typing".into()), "popular plugins come first");
        assert_eq!((first.label.as_str(), first.description.as_str(), first.on), ("Hide Typing", "Popular · Nobody shows as typing", false));
        assert!(page.rows().any(|row| row.label == "Message Logger"), "unnamed plugins get a name from their id");
        assert!(!page.rows().any(|row| matches!(row.action, Action::Flag { .. })), "settings show only under a plugin that is on");
        assert!(matches!(page.rows().last().unwrap().action, Action::Open(Place::Plugins)));
        assert_eq!(page.headings().collect::<Vec<_>>(), ["Plugins", "Your Plugins"]);

        assert_eq!(act(&paths, &first.action, true).unwrap(), None);
        let page = build(&paths, "plugins", &catalog, "0.1.0");
        assert!(page.row(0).unwrap().on);
        assert_eq!(page.lines().next().unwrap(), format!("Enabled 1 · Disabled {} · Total {}", BUILTIN.len() - 1, BUILTIN.len()));
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn a_plugin_that_is_on_shows_its_settings() {
        let paths = scratch("options");
        let catalog = hide_typing();
        tab::set_plugin(&paths, "hide-typing", true).unwrap();
        let page = build(&paths, "plugins", &catalog, "0.1.0");
        let options: Vec<&Row> = page.rows().skip(1).take_while(|row| !matches!(row.action, Action::Plugin(_))).collect();
        let flag = options.iter().find(|row| matches!(&row.action, Action::Flag { key, .. } if key == "self")).unwrap();
        assert_eq!((flag.label.as_str(), flag.on), ("Hide your own too", false));
        let picked: Vec<&str> = options.iter().filter(|row| matches!(row.action, Action::Choice { .. }) && row.on).map(|row| row.label.as_str()).collect();
        assert_eq!(picked, vec!["Where to hide it: Everywhere"], "the default is picked");
        assert!(page.lines().any(|line| line.contains("Seconds to wait: 5") && line.contains(r"settings\hide-typing.json")));
        assert!(page.lines().any(|line| line.contains("A note: empty")));

        act(&paths, &flag.action, true).unwrap();
        let dms = options.iter().find(|row| row.label.ends_with("Only in DMs")).unwrap();
        act(&paths, &dms.action, true).unwrap();
        act(&paths, &dms.action, false).unwrap();
        let values = setting_values(&paths, "hide-typing", &catalog["hide-typing"].settings);
        assert_eq!(values["self"], json!(true));
        assert_eq!(values["where"], json!("dms"), "switching a picked choice off leaves it picked");
        assert_eq!(values["delay"], json!(5));

        fs::write(paths.settings("hide-typing"), br#"{"delay":500,"where":"nowhere","self":true}"#).unwrap();
        let values = setting_values(&paths, "hide-typing", &catalog["hide-typing"].settings);
        assert_eq!((values["delay"].clone(), values["where"].clone()), (json!(5), json!("everywhere")), "values the plugin wouldn't take read as the default");
        assert!(set_setting(&paths, "../x", "a", json!(1)).is_err());
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn the_themes_page_is_a_choice_of_one() {
        let paths = scratch("themes");
        let page = build(&paths, "themes", &Catalog::new(), "0.1.0");
        assert!(page.row(0).unwrap().on, "Discord's own colours when nothing is chosen");
        assert_eq!(page.rows().filter(|row| row.on).count(), 1);
        assert!(page.rows().any(|row| row.action == Action::Relaunch { plain: false }), "a theme needs a relaunch, so the page offers one");

        act(&paths, &Action::Theme(Some("nord".into())), true).unwrap();
        let page = build(&paths, "themes", &Catalog::new(), "0.1.0");
        let on: Vec<&Row> = page.rows().filter(|row| row.on).collect();
        assert_eq!(on.len(), 1);
        assert_eq!(on[0].action, Action::Theme(Some("nord".into())));

        act(&paths, &Action::Theme(Some("paper".into())), false).unwrap();
        assert_eq!(theme::active(&paths).unwrap().id, "nord", "turning off a theme that isn't active changes nothing");
        act(&paths, &Action::Theme(Some("nord".into())), false).unwrap();
        assert!(theme::active(&paths).is_none(), "turning off the active one goes back to Discord's colours");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn the_updater_page_sets_the_update_options() {
        let paths = scratch("updates");
        let page = build(&paths, "updates", &Catalog::new(), "0.1.0");
        assert_eq!(page.title, "Endcord Updater");
        assert!(page.lines().any(|line| line == update::DEFAULT_REPOSITORY));
        let auto = page.rows().find(|row| row.action == Action::AutoUpdate).unwrap();
        assert!(auto.on, "updates are on by default");
        act(&paths, &Action::AutoUpdate, false).unwrap();
        act(&paths, &Action::Prereleases, true).unwrap();
        let config = Config::load(&paths);
        assert!(!config.auto_update && config.prerelease_updates);
        assert_eq!(
            act(&paths, &Action::Open(Place::Releases), true).unwrap(),
            Some(Effect::Open(format!("https://github.com/{}/releases", update::DEFAULT_REPOSITORY)))
        );
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn buttons_act_only_when_switched_on_and_write_no_config() {
        let paths = scratch("buttons");
        for name in ["overview", "plugins", "themes", "updates", "backup", "diagnostics"] {
            let built = build(&paths, name, &Catalog::new(), "0.1.0");
            assert!(!built.title.is_empty() && built.lines().next().is_some(), "{name}");
            let button = built.rows().find(|row| matches!(row.action, Action::Open(_) | Action::Relaunch { .. })).unwrap();
            assert!(!button.on);
        }
        let Some(Effect::Open(themes)) = act(&paths, &Action::Open(Place::Themes), true).unwrap() else { panic!() };
        assert!(std::path::Path::new(&themes).is_dir(), "the folder is made so there is something to open");
        assert_eq!(act(&paths, &Action::Open(Place::Log), false).unwrap(), None);
        assert_eq!(act(&paths, &Action::Relaunch { plain: true }, true).unwrap(), Some(Effect::Relaunch { plain: true }));
        assert_eq!(act(&paths, &Action::Relaunch { plain: true }, false).unwrap(), None);
        assert!(!paths.config().exists(), "buttons write no config");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn backup_and_restore_round_trips_from_the_page() {
        let paths = scratch("backup");
        let page = build(&paths, "backup", &Catalog::new(), "0.1.0");
        assert!(page.lines().any(|line| line.starts_with("No backups yet")));
        tab::set_plugin(&paths, "hide-typing", true).unwrap();
        assert!(matches!(act(&paths, &Action::Export, true).unwrap(), Some(Effect::Open(_))));
        tab::set_plugin(&paths, "hide-typing", false).unwrap();

        let page = build(&paths, "backup", &Catalog::new(), "0.1.0");
        let import = page.rows().find(|row| matches!(row.action, Action::Import(_))).unwrap();
        assert!(import.label.starts_with("Import endcord-settings "));
        act(&paths, &import.action, true).unwrap();
        assert!(Config::load(&paths).enabled("hide-typing"), "the import brought the switch back");
        assert_eq!(build(&paths, "backup", &Catalog::new(), "0.1.0").rows().filter(|row| matches!(row.action, Action::Import(_))).count(), 2);
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn diagnostics_reads_the_loaders_status() {
        let paths = scratch("diagnostics");
        assert!(build(&paths, "diagnostics", &Catalog::new(), "0.1.0").lines().any(|line| line == "Endcord hasn't reported anything yet."));
        let status = Status {
            loader_version: "0.1.0".into(),
            state: "running".into(),
            scan_ms: 120,
            hooks: vec![
                crate::HookStatus { name: "gateway".into(), active: true, problem: None },
                crate::HookStatus { name: "theme.colors".into(), active: false, problem: Some("no theme file".into()) },
            ],
            plugins: vec![crate::PluginStatus { id: "x".into(), name: "X".into(), running: false, error: Some("boom".into()) }],
            ..Status::default()
        };
        status.save(&paths).unwrap();
        let page = build(&paths, "diagnostics", &Catalog::new(), "0.1.0");
        let lines: Vec<&str> = page.lines().collect();
        assert!(lines.contains(&"gateway: on"));
        assert!(lines.contains(&"theme.colors: off (no theme file)"));
        assert!(lines.contains(&"X: boom"));
        assert!(page.rows().any(|row| row.action == Action::Relaunch { plain: true }));
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn rows_are_kept_up_to_a_limit() {
        let paths = scratch("truncate");
        let mut page = build(&paths, "plugins", &Catalog::new(), "0.1.0");
        page.truncate_rows(3);
        assert_eq!(page.rows().count(), 3);
        assert!(page.lines().next().is_some(), "the text above the rows stays");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn ids_prettify() {
        assert_eq!(prettify("message-logger"), "Message Logger");
        assert_eq!(prettify("x"), "X");
        assert_eq!(prettify("show_all"), "Show All");
    }
}
