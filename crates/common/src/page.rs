//! What Endcord's pages inside Discord's settings show, as plain data. The loader draws this with Discord's own
//! components; keeping the content here means it is tested without Discord.
//!
//! A page is a header card (title, a line under it, buttons) and then sections: a small title over a card of items.
//! An item is a setting with a switch, a row with a button at its end, or a line of text. A switch writes the files the
//! loader watches, so a change takes effect within a second; a button opens something or relaunches Discord.
//!
//! Three pages, the ones that mean something in the native client: Endcord, Plugins and Updater. What a switch can't
//! hold (a number, a piece of text) is shown with the file it is set in, since Discord's text input isn't measured yet.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};

use crate::{Config, Paths, tab, update, valid_plugin_id, write_atomic};

/// Something a button opens: a folder or file in Explorer, or a page in the browser
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Home,
    Plugins,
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
            Place::Log => {
                fs::create_dir_all(paths.logs())?;
                Ok(paths.log().display().to_string())
            }
            Place::Source => Ok(format!("https://github.com/{}", repository())),
            Place::Releases => Ok(format!("https://github.com/{}/releases", repository())),
        }
    }
}

/// What a switch or a button does
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Turn a plugin on or off
    Plugin(String),
    /// A plugin's on/off option
    Flag { plugin: String, key: String },
    /// One choice of a plugin's pick-one option; switching it on picks it
    Choice { plugin: String, key: String, value: Value },
    /// Update when `endcord-launch` starts Discord
    AutoUpdate,
    /// Count pre-releases as updates
    Prereleases,
    /// Open something (a button)
    Open(Place),
    /// Close Discord and start it again through `endcord-launch`; `plain` starts it without Endcord (a button)
    Relaunch { plain: bool },
}

/// What the loader does after a switch or a button, beyond the files [`act`] wrote
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Open this path or address
    Open(String),
    Relaunch {
        plain: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Button {
    pub label: String,
    pub action: Action,
    /// Discord's filled brand-colour button; otherwise its quieter secondary one
    pub primary: bool,
}

/// One thing in a section's card
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// A setting: label and description, with a switch at the end
    Switch { action: Action, label: String, description: String, on: bool },
    /// Label and description, with a button at the end
    Button { label: String, description: String, button: Button },
    /// A line of text
    Note(String),
}

/// A small title over a card of items
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Section {
    pub title: String,
    pub items: Vec<Item>,
}

/// The card at the top: what the page is, a line about its state, and its buttons
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Header {
    pub title: String,
    pub subtitle: String,
    pub buttons: Vec<Button>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    pub header: Header,
    pub sections: Vec<Section>,
}

/// A switch or a button, in the order the page draws them; a callback names its control by this position
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Control<'a> {
    Switch(&'a Action),
    Button(&'a Action),
}

impl Control<'_> {
    pub fn action(&self) -> &Action {
        match self {
            Control::Switch(action) | Control::Button(action) => action,
        }
    }
}

impl Page {
    /// Every switch and button: the header's buttons, then each section's, top to bottom
    pub fn controls(&self) -> Vec<Control<'_>> {
        let mut out: Vec<Control<'_>> = self.header.buttons.iter().map(|button| Control::Button(&button.action)).collect();
        for item in self.sections.iter().flat_map(|section| &section.items) {
            match item {
                Item::Switch { action, .. } => out.push(Control::Switch(action)),
                Item::Button { button, .. } => out.push(Control::Button(&button.action)),
                Item::Note(_) => {}
            }
        }
        out
    }

    pub fn control(&self, index: usize) -> Option<Control<'_>> {
        self.controls().get(index).copied()
    }

    /// Every switch item, as (action, label, description, on)
    pub fn switches(&self) -> impl Iterator<Item = (&Action, &str, &str, bool)> {
        self.sections.iter().flat_map(|section| &section.items).filter_map(|item| match item {
            Item::Switch { action, label, description, on } => Some((action, label.as_str(), description.as_str(), *on)),
            _ => None,
        })
    }

    /// Every button, the header's first
    pub fn buttons(&self) -> impl Iterator<Item = &Button> {
        self.header.buttons.iter().chain(self.sections.iter().flat_map(|section| &section.items).filter_map(|item| match item {
            Item::Button { button, .. } => Some(button),
            _ => None,
        }))
    }

    /// Every line of text in the sections
    pub fn notes(&self) -> impl Iterator<Item = &str> {
        self.sections.iter().flat_map(|section| &section.items).filter_map(|item| match item {
            Item::Note(text) => Some(text.as_str()),
            _ => None,
        })
    }

    pub fn section(&self, title: &str) -> Option<&Section> {
        self.sections.iter().find(|section| section.title == title)
    }

    /// Keeps at most `limit` controls; items past the last one kept are dropped, and so are sections left empty
    pub fn truncate_controls(&mut self, limit: usize) {
        let mut left = limit.saturating_sub(self.header.buttons.len());
        self.header.buttons.truncate(limit);
        for section in &mut self.sections {
            let mut keep = section.items.len();
            for (index, item) in section.items.iter().enumerate() {
                if matches!(item, Item::Note(_)) {
                    continue;
                }
                if left == 0 {
                    keep = index;
                    break;
                }
                left -= 1;
            }
            section.items.truncate(keep);
        }
        self.sections.retain(|section| !section.items.is_empty());
    }
}

impl Section {
    fn new(title: impl Into<String>) -> Self {
        Self { title: title.into(), items: Vec::new() }
    }

    fn switch(&mut self, action: Action, label: impl Into<String>, description: impl Into<String>, on: bool) {
        self.items.push(Item::Switch { action, label: label.into(), description: description.into(), on });
    }

    fn button(&mut self, label: impl Into<String>, description: impl Into<String>, button: Button) {
        self.items.push(Item::Button { label: label.into(), description: description.into(), button });
    }

    fn note(&mut self, text: impl Into<String>) {
        self.items.push(Item::Note(text.into()));
    }
}

fn button(label: impl Into<String>, action: Action) -> Button {
    Button { label: label.into(), action, primary: false }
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

/// A plugin's options, right under its own switch while it is on
fn plugin_options(section: &mut Section, paths: &Paths, id: &str, name: &str, schema: &Value) {
    let values = setting_values(paths, id, schema);
    let file = format!(r"settings\{id}.json");
    for (key, setting) in schema.as_object().into_iter().flatten() {
        let title = setting.get("description").and_then(Value::as_str).filter(|text| !text.is_empty()).map(str::to_owned).unwrap_or_else(|| prettify(key));
        let value = values.get(key).cloned().unwrap_or(Value::Null);
        let about = format!("{name} setting");
        match setting.get("type").and_then(Value::as_str) {
            Some("boolean") => section.switch(Action::Flag { plugin: id.into(), key: key.clone() }, title, about, value == Value::Bool(true)),
            Some("select") => {
                for (label, choice) in choices(setting) {
                    let on = choice == value;
                    section.switch(Action::Choice { plugin: id.into(), key: key.clone(), value: choice }, format!("{title}: {label}"), about.clone(), on);
                }
            }
            _ => section.note(format!("{name} · {title}: {}. Set in {file} in Endcord's folder.", shown(&value))),
        }
    }
}

/// Endcord's own page: what is running, and what to do when something is off
fn endcord(paths: &Paths, version: &str) -> Page {
    let on = tab::plugin_rows(paths).iter().filter(|row| row.enabled).count();
    let plugins = match on {
        0 => "no plugins on".to_owned(),
        1 => "1 plugin on".to_owned(),
        n => format!("{n} plugins on"),
    };
    let header = Header {
        title: "Endcord".into(),
        subtitle: format!("v{version} · {plugins}"),
        buttons: vec![button("Relaunch Discord", Action::Relaunch { plain: false }), button("Open Folder", Action::Open(Place::Home))],
    };

    let mut trouble = Section::new("Troubleshooting");
    trouble.button(
        "Safe Mode",
        "Restart Discord once without Endcord, to see whether a problem is Endcord's. Starting it through endcord-launch brings Endcord back.",
        button("Restart Without Endcord", Action::Relaunch { plain: true }),
    );
    trouble.button("Log", "What Endcord and each plugin wrote, with every notification a plugin raised.", button("Open Log", Action::Open(Place::Log)));

    let mut about = Section::new("About");
    about.button("Endcord Native", "Free and open source under the GPL. A star on GitHub helps.", button("GitHub", Action::Open(Place::Source)));

    Page { header, sections: vec![trouble, about] }
}

/// The plugins that are on, each with its settings, then the rest, popular ones first
fn plugins(paths: &Paths, catalog: &Catalog) -> Page {
    let rows = tab::plugin_rows(paths);
    let total = rows.len();
    let enabled = rows.iter().filter(|row| row.enabled).count();
    let tagged = |id: &str, tag: &str| catalog.get(id).is_some_and(|meta| meta.tags.iter().any(|t| t == tag));
    let header = Header {
        title: "Plugins".into(),
        subtitle: format!("{enabled} on · {} off · {total} in all. A switch takes effect within a second.", total - enabled),
        buttons: vec![button("Open Plugins Folder", Action::Open(Place::Plugins))],
    };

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
    listed.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));

    let mut on = Section::new("Enabled");
    let mut off = Section::new("Available");
    for (_, name, description, row, meta) in listed {
        if row.enabled {
            on.switch(Action::Plugin(row.id.clone()), name.clone(), description, true);
            if let Some(meta) = meta {
                plugin_options(&mut on, paths, &row.id, &name, &meta.settings);
            }
        } else {
            off.switch(Action::Plugin(row.id.clone()), name, description, false);
        }
    }
    if on.items.is_empty() {
        on.note("No plugin is on yet. Turn one on below; its settings show here, under it.");
    }
    if off.items.is_empty() {
        off.note("Every plugin is on.");
    }
    Page { header, sections: vec![on, off] }
}

/// Updates: on or off, and how the last check went
fn updater(paths: &Paths, version: &str) -> Page {
    let config = Config::load(paths);
    let state = match update::load_check(paths) {
        Some(check) if check.available => format!("{} is available (checked {})", check.latest.unwrap_or_default(), ago(check.checked_at)),
        Some(check) if check.problem.is_some() => format!("the last check didn't finish ({})", ago(check.checked_at)),
        Some(check) => format!("up to date (checked {})", ago(check.checked_at)),
        None => "not checked yet".into(),
    };
    let header = Header {
        title: "Updater".into(),
        subtitle: format!("Endcord Native v{version} · {state}"),
        buttons: vec![button("What's New", Action::Open(Place::Releases))],
    };

    let mut updates = Section::new("Updates");
    updates.switch(
        Action::AutoUpdate,
        "Automatically update",
        "Install a newer release without asking, each time endcord-launch starts Discord.",
        config.auto_update,
    );
    updates.switch(Action::Prereleases, "Include pre-releases", "Test builds count as updates too.", config.prerelease_updates);
    updates.note(format!("Releases come from github.com/{}. endcord-launch checks at most once an hour, before Discord starts.", update::repository(&config)));
    if let Some(problem) = update::load_check(paths).and_then(|check| check.problem) {
        updates.note(format!("Last check: {problem}."));
    }
    if let Some(staged) = update::staged(paths) {
        updates.note(format!("Version {} is downloaded and goes in the next time Endcord starts Discord.", staged.version));
    }
    Page { header, sections: vec![updates] }
}

/// The page for `page`: `overview`, `plugins` or `updates`
pub fn build(paths: &Paths, page: &str, catalog: &Catalog, version: &str) -> Page {
    match page {
        "plugins" => plugins(paths, catalog),
        "updates" => updater(paths, version),
        _ => endcord(paths, version),
    }
}

/// Carries out a switch (`on` is its new state) or a button (`on` is true). Returns what the loader still has to do:
/// open something, or relaunch Discord.
pub fn act(paths: &Paths, action: &Action, on: bool) -> io::Result<Option<Effect>> {
    match action {
        Action::Plugin(id) => tab::set_plugin(paths, id, on).map(|()| None),
        Action::Flag { plugin, key } => set_setting(paths, plugin, key, Value::Bool(on)).map(|()| None),
        Action::Choice { plugin, key, value } if on => set_setting(paths, plugin, key, value.clone()).map(|()| None),
        Action::AutoUpdate | Action::Prereleases => {
            let mut config = Config::load(paths);
            if *action == Action::AutoUpdate {
                config.auto_update = on;
            } else {
                config.prerelease_updates = on;
            }
            config.save(paths).map(|()| None)
        }
        Action::Open(place) if on => place.target(paths).map(|target| Some(Effect::Open(target))),
        Action::Relaunch { plain } if on => Ok(Some(Effect::Relaunch { plain: *plain })),
        // A picked choice stays picked, and a button only acts when pressed
        Action::Choice { .. } | Action::Open(_) | Action::Relaunch { .. } => Ok(None),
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
        let titles: Vec<&str> = page.sections.iter().map(|section| section.title.as_str()).collect();
        assert_eq!(titles, ["Enabled", "Available"]);
        assert_eq!(page.section("Enabled").unwrap().items.len(), 1, "a note while nothing is on");
        assert_eq!(page.switches().count(), BUILTIN.len(), "a switch per plugin");
        let (action, label, description, on) = page.switches().next().unwrap();
        assert_eq!(action, &Action::Plugin("hide-typing".into()), "popular plugins come first");
        assert_eq!((label, description, on), ("Hide Typing", "Popular · Nobody shows as typing", false));
        assert!(page.switches().any(|(_, label, _, _)| label == "Message Logger"), "unnamed plugins get a name from their id");
        assert!(!page.switches().any(|(action, ..)| matches!(action, Action::Flag { .. })), "settings show only under a plugin that is on");
        assert_eq!(page.header.buttons[0].action, Action::Open(Place::Plugins));
        assert!(matches!(page.control(0), Some(Control::Button(Action::Open(Place::Plugins)))), "the header's buttons come first");

        assert_eq!(act(&paths, action, true).unwrap(), None);
        let page = build(&paths, "plugins", &catalog, "0.1.0");
        let enabled = page.section("Enabled").unwrap();
        assert!(matches!(&enabled.items[0], Item::Switch { action: Action::Plugin(id), on: true, .. } if id == "hide-typing"));
        assert!(page.header.subtitle.starts_with(&format!("1 on · {} off · {} in all", BUILTIN.len() - 1, BUILTIN.len())));
        assert_eq!(page.section("Available").unwrap().items.len(), BUILTIN.len() - 1);
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn a_plugin_that_is_on_shows_its_settings() {
        let paths = scratch("options");
        let catalog = hide_typing();
        tab::set_plugin(&paths, "hide-typing", true).unwrap();
        let page = build(&paths, "plugins", &catalog, "0.1.0");
        let switches: Vec<_> = page.section("Enabled").unwrap().items.iter().collect();
        let flag = switches
            .iter()
            .find_map(|item| match item {
                Item::Switch { action: action @ Action::Flag { key, .. }, label, on, .. } if key == "self" => Some((action, label.as_str(), *on)),
                _ => None,
            })
            .unwrap();
        assert_eq!((flag.1, flag.2), ("Hide your own too", false));
        let picked: Vec<&str> =
            page.switches().filter(|(action, _, _, on)| matches!(action, Action::Choice { .. }) && *on).map(|(_, label, _, _)| label).collect();
        assert_eq!(picked, vec!["Where to hide it: Everywhere"], "the default is picked");
        assert!(page.notes().any(|line| line.contains("Seconds to wait: 5") && line.contains(r"settings\hide-typing.json")));
        assert!(page.notes().any(|line| line.contains("A note: empty")));

        act(&paths, flag.0, true).unwrap();
        let dms = page.switches().find(|(_, label, _, _)| label.ends_with("Only in DMs")).unwrap().0;
        act(&paths, dms, true).unwrap();
        act(&paths, dms, false).unwrap();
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
    fn the_updater_page_sets_the_update_options() {
        let paths = scratch("updates");
        let page = build(&paths, "updates", &Catalog::new(), "0.1.0");
        assert_eq!(page.header.subtitle, "Endcord Native v0.1.0 · not checked yet");
        assert!(page.notes().any(|line| line.contains(update::DEFAULT_REPOSITORY)));
        let auto = page.switches().find(|(action, ..)| **action == Action::AutoUpdate).unwrap();
        assert!(auto.3, "updates are on by default");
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
    fn the_endcord_page_has_relaunch_safe_mode_and_the_log() {
        let paths = scratch("overview");
        let page = build(&paths, "overview", &Catalog::new(), "0.1.0");
        assert_eq!((page.header.title.as_str(), page.header.subtitle.as_str()), ("Endcord", "v0.1.0 · no plugins on"));
        let actions: Vec<&Action> = page.buttons().map(|button| &button.action).collect();
        assert!(actions.contains(&&Action::Relaunch { plain: false }));
        assert!(actions.contains(&&Action::Relaunch { plain: true }));
        assert!(actions.contains(&&Action::Open(Place::Log)));
        assert_eq!(page.controls().len(), page.buttons().count(), "only buttons on this page");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn buttons_act_only_when_pressed_and_write_no_config() {
        let paths = scratch("buttons");
        for name in ["overview", "plugins", "updates"] {
            let built = build(&paths, name, &Catalog::new(), "0.1.0");
            assert!(!built.header.title.is_empty() && !built.header.buttons.is_empty() && !built.sections.is_empty(), "{name}");
            assert!(built.buttons().all(|button| matches!(button.action, Action::Open(_) | Action::Relaunch { .. })), "{name}");
        }
        let Some(Effect::Open(plugins)) = act(&paths, &Action::Open(Place::Plugins), true).unwrap() else { panic!() };
        assert!(std::path::Path::new(&plugins).is_dir(), "the folder is made so there is something to open");
        assert_eq!(act(&paths, &Action::Open(Place::Log), false).unwrap(), None);
        assert_eq!(act(&paths, &Action::Relaunch { plain: true }, true).unwrap(), Some(Effect::Relaunch { plain: true }));
        assert_eq!(act(&paths, &Action::Relaunch { plain: true }, false).unwrap(), None);
        assert!(!paths.config().exists(), "buttons write no config");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn controls_are_kept_up_to_a_limit() {
        let paths = scratch("truncate");
        let mut page = build(&paths, "plugins", &Catalog::new(), "0.1.0");
        page.truncate_controls(3);
        assert_eq!(page.controls().len(), 3);
        assert_eq!(page.sections.len(), 2, "the note in Enabled stays, and Available keeps two switches");
        assert_eq!(page.section("Available").unwrap().items.len(), 2);
        page.truncate_controls(1);
        assert_eq!(page.controls().len(), 1);
        assert_eq!(page.sections.len(), 1, "an emptied section goes");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn ids_prettify() {
        assert_eq!(prettify("message-logger"), "Message Logger");
        assert_eq!(prettify("x"), "X");
        assert_eq!(prettify("show_all"), "Show All");
    }
}
