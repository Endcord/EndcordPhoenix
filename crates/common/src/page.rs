//! What Endcord's pages inside Discord's settings show, as plain data: a title, then lines of text and rows with a
//! switch, in order. The loader draws this with Discord's own components; keeping the content here means it is tested
//! without Discord. A switch writes the files the loader watches, so a change takes effect within a second.
//!
//! There is no other settings window: plugins, their options, the theme and updates are all set here. What a switch
//! can't hold (a number, a piece of text) is shown with the file it is set in.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};

use crate::{Config, Paths, tab, theme, update, valid_plugin_id, write_atomic};

/// A folder a row opens in Explorer
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Folder {
    Home,
    Plugins,
    Themes,
    Logs,
}

impl Folder {
    pub fn path(self, paths: &Paths) -> PathBuf {
        match self {
            Folder::Home => paths.root.clone(),
            Folder::Plugins => paths.plugins(),
            Folder::Themes => paths.themes(),
            Folder::Logs => paths.logs(),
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
    /// Open a folder in Explorer; the switch flips back
    Open(Folder),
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
            Block::Text(_) => None,
        })
    }

    pub fn row(&self, index: usize) -> Option<&Row> {
        self.rows().nth(index)
    }

    pub fn lines(&self) -> impl Iterator<Item = &str> {
        self.blocks.iter().filter_map(|block| match block {
            Block::Text(text) => Some(text.as_str()),
            Block::Row(_) => None,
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

    fn text(&mut self, text: impl Into<String>) {
        self.blocks.push(Block::Text(text.into()));
    }

    fn switch(&mut self, action: Action, label: impl Into<String>, description: impl Into<String>, on: bool) {
        self.blocks.push(Block::Row(Row { action, label: label.into(), description: description.into(), on }));
    }
}

/// What the engine read from a plugin's file
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PluginMeta {
    pub name: String,
    pub description: String,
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

fn ago(millis: u64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or(0);
    let minutes = now.saturating_sub(millis) / 60_000;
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

/// A plugin's settings as they stand: the saved value of each declared key when it is valid, else the default
pub fn setting_values(paths: &Paths, plugin: &str, schema: &Value) -> Map<String, Value> {
    let saved: Map<String, Value> = fs::read(paths.settings(plugin))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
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
    let mut saved: Map<String, Value> = fs::read(paths.settings(plugin))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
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

/// The rows for a plugin's options, under its own row while it is on
fn plugin_options(page: &mut Page, paths: &Paths, id: &str, name: &str, schema: &Value) {
    let values = setting_values(paths, id, schema);
    let file = format!(r"settings\{id}.json");
    for (key, setting) in schema.as_object().into_iter().flatten() {
        let title = setting.get("description").and_then(Value::as_str).filter(|text| !text.is_empty()).map(str::to_owned).unwrap_or_else(|| prettify(key));
        let value = values.get(key).cloned().unwrap_or(Value::Null);
        let about = format!("{name} option");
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

/// The page for `page`: `overview`, `plugins`, `themes` or `updates`
pub fn build(paths: &Paths, page: &str, catalog: &Catalog, version: &str) -> Page {
    let config = Config::load(paths);
    let plugins = tab::plugin_rows(paths);
    let on = plugins.iter().filter(|row| row.enabled).count();
    let theme_name = theme::active(paths).map(|entry| entry.theme.name).unwrap_or_else(|| "Discord's own colours".into());
    let mut out = Page::default();
    match page {
        "plugins" => {
            out.title = "Plugins".into();
            out.text(format!("{on} of {} on. A switch takes effect within a second; a plugin's options show under it while it is on.", plugins.len()));
            let mut listed: Vec<(String, String, &tab::PluginRow, Option<&PluginMeta>)> = plugins
                .iter()
                .map(|row| {
                    let meta = catalog.get(&row.id);
                    let name = meta.map(|meta| meta.name.clone()).filter(|name| !name.is_empty()).unwrap_or_else(|| prettify(&row.id));
                    let description = meta.map(|meta| meta.description.clone()).unwrap_or_default();
                    let description = if row.builtin {
                        description
                    } else if description.is_empty() {
                        "Your plugin".into()
                    } else {
                        format!("{description} (your plugin)")
                    };
                    (name, description, row, meta)
                })
                .collect();
            listed.sort_by_key(|(name, ..)| name.to_lowercase());
            for (name, description, row, meta) in listed {
                out.switch(Action::Plugin(row.id.clone()), name.clone(), description, row.enabled);
                if row.enabled
                    && let Some(meta) = meta
                {
                    plugin_options(&mut out, paths, &row.id, &name, &meta.settings);
                }
            }
            out.switch(Action::Open(Folder::Plugins), "Add a plugin", "Opens the plugins folder. A plugin's .js file put there shows up in this list.", false);
        }
        "themes" => {
            out.title = "Themes".into();
            out.text(format!("In use: {theme_name}."));
            out.text("Endcord paints Discord's colours as Discord starts, so a new choice shows after a restart.");
            let active = config.theme.as_deref();
            out.switch(Action::Theme(None), "Discord's own colours", "No theme: Discord as it ships.", theme::active(paths).is_none());
            for entry in theme::themes(paths) {
                let description = if entry.theme.description.is_empty() { format!("By {}", entry.theme.author) } else { entry.theme.description.clone() };
                let on = active == Some(entry.id.as_str());
                out.switch(Action::Theme(Some(entry.id)), entry.theme.name, description, on);
            }
            out.switch(Action::Open(Folder::Themes), "Add a theme", "Opens the themes folder. A theme's .json file put there shows up in this list.", false);
        }
        "updates" => {
            out.title = "Updater".into();
            out.text(format!("Endcord Native {version}."));
            out.text(match update::load_check(paths) {
                Some(check) if check.available => format!("{} is available (checked {}).", check.latest.unwrap_or_default(), ago(check.checked_at)),
                Some(check) if check.problem.is_some() => {
                    format!("The last check didn't finish: {} ({}).", check.problem.unwrap_or_default(), ago(check.checked_at))
                }
                Some(check) => format!("Up to date (checked {}).", ago(check.checked_at)),
                None => "Not checked yet.".into(),
            });
            if let Some(staged) = update::staged(paths) {
                out.text(format!("Version {} is downloaded and goes in the next time Endcord starts Discord.", staged.version));
            }
            out.switch(
                Action::AutoUpdate,
                "Update when Discord starts",
                format!("endcord-launch looks for a newer release on github.com/{} and installs it before it starts Discord.", update::repository(&config)),
                config.auto_update,
            );
            out.switch(Action::Prereleases, "Include pre-releases", "Test builds count as updates too.", config.prerelease_updates);
        }
        _ => {
            out.title = "Endcord".into();
            out.text(format!("Endcord Native {version}."));
            out.text(format!("{on} of {} plugins on. Theme: {theme_name}.", plugins.len()));
            out.switch(Action::Open(Folder::Home), "Open Endcord's folder", "config.json, your plugins and themes, and each plugin's settings.", false);
            out.switch(Action::Open(Folder::Logs), "Open the logs", "What the loader and each plugin wrote, newest last.", false);
        }
    }
    out
}

/// Carries out a row's switch. Returns the folder to open, for rows that open one (it is created first).
pub fn act(paths: &Paths, action: &Action, on: bool) -> io::Result<Option<Folder>> {
    match action {
        Action::Plugin(id) => tab::set_plugin(paths, id, on).map(|()| None),
        Action::Flag { plugin, key } => set_setting(paths, plugin, key, Value::Bool(on)).map(|()| None),
        Action::Choice { plugin, key, value } if on => set_setting(paths, plugin, key, value.clone()).map(|()| None),
        Action::Choice { .. } => Ok(None),
        Action::Theme(Some(id)) if on => theme::select(paths, Some(id)).map(|()| None),
        Action::Theme(Some(id)) => {
            if Config::load(paths).theme.as_deref() == Some(id.as_str()) {
                theme::select(paths, None)?;
            }
            Ok(None)
        }
        Action::Theme(None) if on => theme::select(paths, None).map(|()| None),
        Action::Theme(None) => Ok(None),
        Action::AutoUpdate | Action::Prereleases => {
            let mut config = Config::load(paths);
            if *action == Action::AutoUpdate {
                config.auto_update = on;
            } else {
                config.prerelease_updates = on;
            }
            config.save(paths).map(|()| None)
        }
        Action::Open(folder) if on => {
            fs::create_dir_all(folder.path(paths))?;
            Ok(Some(*folder))
        }
        Action::Open(_) => Ok(None),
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
    fn the_plugins_page_lists_every_plugin_with_its_switch() {
        let paths = scratch("plugins");
        let catalog = hide_typing();
        let page = build(&paths, "plugins", &catalog, "0.1.0");
        assert_eq!(page.rows().count(), BUILTIN.len() + 1, "a switch per plugin and the folder row");
        let hide = page.rows().find(|row| row.action == Action::Plugin("hide-typing".into())).unwrap();
        assert_eq!((hide.label.as_str(), hide.description.as_str(), hide.on), ("Hide Typing", "Nobody shows as typing", false));
        assert!(page.rows().any(|row| row.label == "Message Logger"), "unnamed plugins get a name from their id");
        assert!(!page.rows().any(|row| matches!(row.action, Action::Flag { .. })), "options show only under a plugin that is on");
        assert!(matches!(page.rows().last().unwrap().action, Action::Open(Folder::Plugins)));

        assert_eq!(act(&paths, &hide.action, true).unwrap(), None);
        let page = build(&paths, "plugins", &catalog, "0.1.0");
        assert!(page.rows().find(|row| row.action == Action::Plugin("hide-typing".into())).unwrap().on);
        assert!(page.lines().next().unwrap().starts_with("1 of"));
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn a_plugin_that_is_on_shows_its_options() {
        let paths = scratch("options");
        let catalog = hide_typing();
        tab::set_plugin(&paths, "hide-typing", true).unwrap();
        let page = build(&paths, "plugins", &catalog, "0.1.0");
        let at = page.rows().position(|row| row.action == Action::Plugin("hide-typing".into())).unwrap();
        let options: Vec<&Row> = page.rows().skip(at + 1).take_while(|row| !matches!(row.action, Action::Plugin(_))).collect();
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
        assert!(page.lines().any(|line| line == "Not checked yet."));
        let auto = page.rows().find(|row| row.action == Action::AutoUpdate).unwrap();
        assert!(auto.on, "updates are on by default");
        assert!(auto.description.contains(update::DEFAULT_REPOSITORY));
        act(&paths, &Action::AutoUpdate, false).unwrap();
        act(&paths, &Action::Prereleases, true).unwrap();
        let config = Config::load(&paths);
        assert!(!config.auto_update && config.prerelease_updates);
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn folder_rows_open_a_folder_and_change_nothing() {
        let paths = scratch("folders");
        for name in ["overview", "plugins", "themes"] {
            let built = build(&paths, name, &Catalog::new(), "0.1.0");
            assert!(!built.title.is_empty() && built.lines().next().is_some());
            let row = built.rows().find(|row| matches!(row.action, Action::Open(_))).unwrap();
            assert!(!row.on);
        }
        assert_eq!(act(&paths, &Action::Open(Folder::Themes), true).unwrap(), Some(Folder::Themes));
        assert!(paths.themes().is_dir(), "the folder is made so there is something to open");
        assert_eq!(act(&paths, &Action::Open(Folder::Logs), false).unwrap(), None);
        assert!(!paths.config().exists(), "opening a folder writes no config");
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
