//! What Endcord's pages inside Discord's settings show, as plain data. The loader draws this with Discord's own
//! components; keeping the content here means it is tested without Discord.
//!
//! A page is a header card (title, a line under it, a coloured status line, buttons, and filter buttons under them),
//! then blocks top to bottom:
//! - a **section**: a small title over a card of items (a setting with a switch, a row with a button at its end, or a
//!   line of text);
//! - a **grid**: a small title over cards side by side (a plugin with its switch, or a number with a label);
//! - **actions**: a small title over a card of buttons.
//!
//! A switch writes the files the loader watches, so a change takes effect within a second; a button opens something,
//! relaunches Discord, reloads the plugins or changes what the page shows ([`View`]).
//!
//! Three pages, the ones that mean something in the native client: Endcord, Plugins and Updater. What a switch can't
//! hold (a number, a piece of text) is shown with the file it is set in, since Discord's text input isn't measured yet.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};

use crate::{Config, Paths, Status, tab, update, valid_plugin_id, write_atomic};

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

/// Which plugins the Plugins page lists
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Enabled,
    Disabled,
    Popular,
}

/// What the page shows beyond the files: kept by the loader while Discord runs, changed by the page's own buttons
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct View {
    pub filter: Filter,
    /// The plugin whose settings are open on the Plugins page
    pub settings: Option<String>,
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
    /// Load every plugin again from its file (a button)
    Reload,
    /// List only some plugins (a button)
    Filter(Filter),
    /// Show a plugin's settings, or close them (a button)
    Settings(Option<String>),
}

/// What the loader does after a switch or a button, beyond the files [`act`] wrote
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Open this path or address
    Open(String),
    Relaunch {
        plain: bool,
    },
    /// Load every plugin again
    Reload,
}

/// How a line of text shows
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tone {
    /// Discord's own text colour
    #[default]
    Plain,
    /// Less strong, for descriptions
    Muted,
    /// Green: all is well
    Good,
    /// Red: something is off
    Bad,
    /// Discord's brand colour, for tags
    Brand,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub tone: Tone,
}

fn line(text: impl Into<String>, tone: Tone) -> Line {
    Line { text: text.into(), tone }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Button {
    pub label: String,
    pub action: Action,
    /// Discord's filled brand-colour button; otherwise its quieter secondary one
    pub primary: bool,
}

fn button(label: impl Into<String>, action: Action) -> Button {
    Button { label: label.into(), action, primary: false }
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

/// One card of a grid
#[derive(Debug, Clone, PartialEq)]
pub enum Card {
    /// A plugin: name and description with its switch, then its tags and a button
    Plugin { action: Action, name: String, description: String, on: bool, tags: Vec<Line>, button: Option<Button> },
    /// A number: a small label, the value large, a line under it
    Stat { label: String, value: String, detail: Line },
}

/// A small title over cards side by side, `columns` to a row
#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    pub title: String,
    pub columns: usize,
    pub cards: Vec<Card>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Section(Section),
    Grid(Grid),
    /// A small title over a card of buttons that wrap
    Actions {
        title: String,
        buttons: Vec<Button>,
    },
}

/// The card at the top
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Header {
    pub title: String,
    pub subtitle: String,
    /// A coloured line under the subtitle
    pub status: Option<Line>,
    /// On the right of the title
    pub buttons: Vec<Button>,
    /// Under the title, the one in use primary: what the page lists
    pub filters: Vec<Button>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    pub header: Header,
    pub blocks: Vec<Block>,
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
    /// Every switch and button in drawing order: the header's buttons, its filters, then each block top to bottom
    pub fn controls(&self) -> Vec<Control<'_>> {
        let mut out: Vec<Control<'_>> = self.header.buttons.iter().chain(&self.header.filters).map(|button| Control::Button(&button.action)).collect();
        for block in &self.blocks {
            match block {
                Block::Section(section) => {
                    for item in &section.items {
                        match item {
                            Item::Switch { action, .. } => out.push(Control::Switch(action)),
                            Item::Button { button, .. } => out.push(Control::Button(&button.action)),
                            Item::Note(_) => {}
                        }
                    }
                }
                Block::Grid(grid) => {
                    for card in &grid.cards {
                        if let Card::Plugin { action, button, .. } = card {
                            out.push(Control::Switch(action));
                            if let Some(button) = button {
                                out.push(Control::Button(&button.action));
                            }
                        }
                    }
                }
                Block::Actions { buttons, .. } => out.extend(buttons.iter().map(|button| Control::Button(&button.action))),
            }
        }
        out
    }

    pub fn control(&self, index: usize) -> Option<Control<'_>> {
        self.controls().get(index).copied()
    }

    fn items(&self) -> impl Iterator<Item = &Item> {
        self.blocks.iter().filter_map(|block| if let Block::Section(section) = block { Some(section) } else { None }).flat_map(|section| &section.items)
    }

    /// Every switch, in sections and on plugin cards, as (action, label, description, on)
    pub fn switches(&self) -> Vec<(&Action, &str, &str, bool)> {
        let mut out = Vec::new();
        for block in &self.blocks {
            match block {
                Block::Section(section) => {
                    for item in &section.items {
                        if let Item::Switch { action, label, description, on } = item {
                            out.push((action, label.as_str(), description.as_str(), *on));
                        }
                    }
                }
                Block::Grid(grid) => {
                    for card in &grid.cards {
                        if let Card::Plugin { action, name, description, on, .. } = card {
                            out.push((action, name.as_str(), description.as_str(), *on));
                        }
                    }
                }
                Block::Actions { .. } => {}
            }
        }
        out
    }

    /// Every button on the page, the header's first
    pub fn buttons(&self) -> Vec<&Button> {
        let mut out: Vec<&Button> = self.header.buttons.iter().chain(&self.header.filters).collect();
        for block in &self.blocks {
            match block {
                Block::Section(section) => {
                    out.extend(section.items.iter().filter_map(|item| if let Item::Button { button, .. } = item { Some(button) } else { None }))
                }
                Block::Grid(grid) => {
                    out.extend(grid.cards.iter().filter_map(|card| if let Card::Plugin { button: Some(button), .. } = card { Some(button) } else { None }))
                }
                Block::Actions { buttons, .. } => out.extend(buttons),
            }
        }
        out
    }

    /// Every line of text in the sections
    pub fn notes(&self) -> impl Iterator<Item = &str> {
        self.items().filter_map(|item| if let Item::Note(text) = item { Some(text.as_str()) } else { None })
    }

    pub fn section(&self, title: &str) -> Option<&Section> {
        self.blocks.iter().find_map(|block| match block {
            Block::Section(section) if section.title == title => Some(section),
            _ => None,
        })
    }

    pub fn grid(&self, title: &str) -> Option<&Grid> {
        self.blocks.iter().find_map(|block| match block {
            Block::Grid(grid) if grid.title == title => Some(grid),
            _ => None,
        })
    }

    /// Keeps at most `limit` controls: what comes after the last one kept is dropped, and so are blocks left empty
    pub fn truncate_controls(&mut self, limit: usize) {
        let mut left = limit;
        let mut take = |count: usize| -> bool {
            if left >= count {
                left -= count;
                true
            } else {
                left = 0;
                false
            }
        };
        self.header.buttons.retain(|_| take(1));
        self.header.filters.retain(|_| take(1));
        for block in &mut self.blocks {
            match block {
                Block::Section(section) => section.items.retain(|item| matches!(item, Item::Note(_)) || take(1)),
                Block::Grid(grid) => grid.cards.retain(|card| match card {
                    Card::Plugin { button, .. } => take(1 + usize::from(button.is_some())),
                    Card::Stat { .. } => true,
                }),
                Block::Actions { buttons, .. } => buttons.retain(|_| take(1)),
            }
        }
        self.blocks.retain(|block| match block {
            Block::Section(section) => !section.items.is_empty(),
            Block::Grid(grid) => !grid.cards.is_empty(),
            Block::Actions { buttons, .. } => !buttons.is_empty(),
        });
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

/// `12345` as `12,345`
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn plural(count: usize, one: &str, many: &str) -> String {
    if count == 1 { format!("1 {one}") } else { format!("{count} {many}") }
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

/// A plugin's options as items: a switch per on/off option, a switch per choice, a line for the rest
fn plugin_options(section: &mut Section, paths: &Paths, id: &str, schema: &Value) {
    let values = setting_values(paths, id, schema);
    let file = format!(r"settings\{id}.json");
    for (key, setting) in schema.as_object().into_iter().flatten() {
        let title = setting.get("description").and_then(Value::as_str).filter(|text| !text.is_empty()).map(str::to_owned).unwrap_or_else(|| prettify(key));
        let value = values.get(key).cloned().unwrap_or(Value::Null);
        match setting.get("type").and_then(Value::as_str) {
            Some("boolean") => section.switch(Action::Flag { plugin: id.into(), key: key.clone() }, title, "", value == Value::Bool(true)),
            Some("select") => {
                for (label, choice) in choices(setting) {
                    let on = choice == value;
                    section.switch(Action::Choice { plugin: id.into(), key: key.clone(), value: choice }, label, title.clone(), on);
                }
            }
            _ => section.note(format!("{title}: {}. Set in {file} in Endcord's folder.", shown(&value))),
        }
    }
}

fn has_options(meta: Option<&PluginMeta>) -> bool {
    meta.and_then(|meta| meta.settings.as_object()).is_some_and(|settings| !settings.is_empty())
}

/// The header's coloured line from the loader's report
fn health(status: Option<&Status>) -> Line {
    let Some(status) = status else { return line("Waiting for the loader's first report", Tone::Muted) };
    if status.state != "running" {
        return line(status.problem.clone().unwrap_or_else(|| format!("Endcord is {}", status.state)), Tone::Bad);
    }
    let off: Vec<&str> = status.hooks.iter().filter(|hook| !hook.active).map(|hook| hook.name.as_str()).collect();
    let failed = status.plugins.iter().filter(|plugin| plugin.error.is_some()).count();
    match (off.len(), failed) {
        (0, 0) => line(format!("Running · {} on", plural(status.hooks.len(), "hook", "hooks")), Tone::Good),
        (0, failed) => line(format!("Running · {} failed to start", plural(failed, "plugin", "plugins")), Tone::Bad),
        (_, _) => line(format!("Running · off on this build: {}", off.join(", ")), Tone::Bad),
    }
}

/// Endcord's own page: how it is doing, what to do with it, and what to do when something is off
fn endcord(paths: &Paths, catalog: &Catalog, version: &str) -> Page {
    let rows = tab::plugin_rows(paths);
    let on: Vec<&tab::PluginRow> = rows.iter().filter(|row| row.enabled).collect();
    let status = Status::load(paths);
    let header = Header {
        title: "Endcord".into(),
        subtitle: format!("Endcord Native v{version} · {} of {} plugins on", on.len(), rows.len()),
        status: Some(health(status.as_ref())),
        buttons: vec![button("Reload Plugins", Action::Reload), button("Relaunch Discord", Action::Relaunch { plain: false })],
        filters: Vec::new(),
    };

    let name = |id: &str| catalog.get(id).map(|meta| meta.name.clone()).filter(|name| !name.is_empty()).unwrap_or_else(|| prettify(id));
    let names: Vec<String> = on.iter().take(3).map(|row| name(&row.id)).collect();
    let plugins_detail = match on.len() {
        0 => line("None on yet", Tone::Muted),
        n if n <= 3 => line(names.join(", "), Tone::Muted),
        n => line(format!("{} and {} more", names.join(", "), n - 3), Tone::Muted),
    };
    let counters = status.as_ref().map(|status| status.counters.clone()).unwrap_or_default();
    let updates = match update::load_check(paths) {
        Some(check) if check.available => Card::Stat {
            label: "Updates".into(),
            value: check.latest.unwrap_or_default(),
            detail: line("Installs the next time endcord-launch starts Discord", Tone::Brand),
        },
        Some(check) if check.problem.is_some() => Card::Stat {
            label: "Updates".into(),
            value: "Not checked".into(),
            detail: line(format!("The last try failed {}", ago(check.checked_at)), Tone::Muted),
        },
        Some(check) => {
            Card::Stat { label: "Updates".into(), value: "Up to date".into(), detail: line(format!("Checked {}", ago(check.checked_at)), Tone::Muted) }
        }
        None => Card::Stat { label: "Updates".into(), value: "Not checked".into(), detail: line("endcord-launch checks before Discord starts", Tone::Muted) },
    };
    let overview = Grid {
        title: "Overview".into(),
        columns: 3,
        cards: vec![
            Card::Stat { label: "Plugins on".into(), value: format!("{} / {}", on.len(), rows.len()), detail: plugins_detail },
            Card::Stat {
                label: "Gateway events".into(),
                value: grouped(counters.events),
                detail: line(format!("{} changed · {} dropped by plugins", grouped(counters.replaced), grouped(counters.dropped)), Tone::Muted),
            },
            updates,
        ],
    };

    let actions = Block::Actions {
        title: "Quick Actions".into(),
        buttons: vec![
            button("Open Settings Folder", Action::Open(Place::Home)),
            button("Open Plugins Folder", Action::Open(Place::Plugins)),
            button("Open Log", Action::Open(Place::Log)),
            button("View Source Code", Action::Open(Place::Source)),
            button("What's New", Action::Open(Place::Releases)),
        ],
    };

    let mut trouble = Section::new("Troubleshooting");
    trouble.button(
        "Safe Mode",
        "Restart Discord once without Endcord, to see whether a problem is Endcord's. Starting it through endcord-launch brings Endcord back.",
        button("Restart Without Endcord", Action::Relaunch { plain: true }),
    );
    trouble.button(
        "Reload Plugins",
        "Load every plugin again from its file, without restarting Discord. Plugins you edited are picked up on their own too.",
        button("Reload", Action::Reload),
    );
    trouble.button("Log", "What Endcord and each plugin wrote, with every notification a plugin raised.", button("Open Log", Action::Open(Place::Log)));

    let mut about = Section::new("About");
    about.button(
        "Endcord Native",
        "Endcord for Discord's native desktop client. Free and open source under the GPL; a star on GitHub helps.",
        button("GitHub", Action::Open(Place::Source)),
    );
    about.note("Settings live in files in Endcord's folder: config.json for which plugins are on and the update options, settings\\<id>.json for each plugin's settings. Editing them by hand works the same.");

    Page { header, blocks: vec![Block::Grid(overview), actions, Block::Section(trouble), Block::Section(about)] }
}

/// Every plugin as a card, two to a row; the filter picks which, and one plugin's settings can be open above them
fn plugins(paths: &Paths, catalog: &Catalog, view: &View) -> Page {
    let rows = tab::plugin_rows(paths);
    let total = rows.len();
    let enabled = rows.iter().filter(|row| row.enabled).count();
    let tagged = |id: &str, tag: &str| catalog.get(id).is_some_and(|meta| meta.tags.iter().any(|t| t == tag));
    let popular = rows.iter().filter(|row| tagged(&row.id, "popular")).count();
    let name_of =
        |row: &tab::PluginRow| catalog.get(&row.id).map(|meta| meta.name.clone()).filter(|name| !name.is_empty()).unwrap_or_else(|| prettify(&row.id));

    let filter = |label: String, which: Filter| Button { label, action: Action::Filter(which), primary: view.filter == which };
    let header = Header {
        title: "Plugins".into(),
        subtitle: format!("{enabled} on · {} off · {total} in all. A switch takes effect within a second.", total - enabled),
        status: None,
        buttons: vec![button("Open Plugins Folder", Action::Open(Place::Plugins))],
        filters: vec![
            filter(format!("All {total}"), Filter::All),
            filter(format!("Enabled {enabled}"), Filter::Enabled),
            filter(format!("Disabled {}", total - enabled), Filter::Disabled),
            filter(format!("Popular {popular}"), Filter::Popular),
        ],
    };

    let mut blocks = Vec::new();
    if let Some(id) = &view.settings
        && let Some(row) = rows.iter().find(|row| &row.id == id)
    {
        let meta = catalog.get(id);
        let mut section = Section::new(format!("{} Settings", name_of(row)));
        section.button(
            name_of(row),
            if row.enabled { "Changes apply within a second." } else { "This plugin is off: its settings are kept for when it is on." },
            button("Close", Action::Settings(None)),
        );
        match meta {
            Some(meta) if has_options(Some(meta)) => plugin_options(&mut section, paths, id, &meta.settings),
            _ => section.note("This plugin has no settings."),
        }
        blocks.push(Block::Section(section));
    }

    let mut listed: Vec<(bool, String, &tab::PluginRow)> = rows
        .iter()
        .filter(|row| match view.filter {
            Filter::All => true,
            Filter::Enabled => row.enabled,
            Filter::Disabled => !row.enabled,
            Filter::Popular => tagged(&row.id, "popular"),
        })
        .map(|row| (tagged(&row.id, "popular"), name_of(row), row))
        .collect();
    // Plugins that are on first, then popular ones, then by name
    listed.sort_by(|a, b| b.2.enabled.cmp(&a.2.enabled).then(b.0.cmp(&a.0)).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));

    let cards: Vec<Card> = listed
        .into_iter()
        .map(|(popular, name, row)| {
            let meta = catalog.get(&row.id);
            let mut tags = Vec::new();
            if popular {
                tags.push(line("Popular", Tone::Brand));
            }
            if tagged(&row.id, "new") {
                tags.push(line("New", Tone::Good));
            }
            if !row.builtin {
                tags.push(line("Your plugin", Tone::Muted));
            }
            let open = view.settings.as_deref() == Some(row.id.as_str());
            let settings = has_options(meta).then(|| Button {
                label: if open { "Close Settings".into() } else { "Settings".into() },
                action: Action::Settings((!open).then(|| row.id.clone())),
                primary: false,
            });
            Card::Plugin {
                action: Action::Plugin(row.id.clone()),
                name,
                description: meta.map(|meta| meta.description.clone()).unwrap_or_default(),
                on: row.enabled,
                tags,
                button: settings,
            }
        })
        .collect();
    let title = match view.filter {
        Filter::All => format!("All Plugins · {}", cards.len()),
        Filter::Enabled => format!("Enabled · {}", cards.len()),
        Filter::Disabled => format!("Disabled · {}", cards.len()),
        Filter::Popular => format!("Popular · {}", cards.len()),
    };
    if cards.is_empty() {
        let mut empty = Section::new(title);
        empty.note(match view.filter {
            Filter::Enabled => "No plugin is on yet. Pick All and turn one on.",
            _ => "Nothing to list here.",
        });
        blocks.push(Block::Section(empty));
    } else {
        blocks.push(Block::Grid(Grid { title, columns: 2, cards }));
    }
    Page { header, blocks }
}

/// Updates: on or off, and how the last check went
fn updater(paths: &Paths, version: &str) -> Page {
    let config = Config::load(paths);
    let check = update::load_check(paths);
    let status = match &check {
        Some(check) if check.available => {
            line(format!("{} is available (checked {})", check.latest.clone().unwrap_or_default(), ago(check.checked_at)), Tone::Brand)
        }
        Some(check) if check.problem.is_some() => line(format!("The last check didn't finish ({})", ago(check.checked_at)), Tone::Bad),
        Some(check) => line(format!("Up to date (checked {})", ago(check.checked_at)), Tone::Good),
        None => line("Not checked yet", Tone::Muted),
    };
    let header = Header {
        title: "Updater".into(),
        subtitle: format!("Endcord Native v{version}"),
        status: Some(status),
        buttons: vec![button("What's New", Action::Open(Place::Releases))],
        filters: Vec::new(),
    };

    let mut updates = Section::new("Updates");
    updates.switch(
        Action::AutoUpdate,
        "Automatically update",
        "Install a newer release without asking, each time endcord-launch starts Discord.",
        config.auto_update,
    );
    updates.switch(Action::Prereleases, "Include pre-releases", "Test builds count as updates too.", config.prerelease_updates);

    let mut source = Section::new("Releases");
    source.button(
        update::repository(&config),
        "Where updates come from. endcord-launch checks at most once an hour, before Discord starts.",
        button("Open on GitHub", Action::Open(Place::Releases)),
    );
    if let Some(problem) = check.and_then(|check| check.problem) {
        source.note(format!("Last check: {problem}."));
    }
    if let Some(staged) = update::staged(paths) {
        source.note(format!("Version {} is downloaded and goes in the next time Endcord starts Discord.", staged.version));
    }
    Page { header, blocks: vec![Block::Section(updates), Block::Section(source)] }
}

/// The page for `page`: `overview`, `plugins` or `updates`
pub fn build(paths: &Paths, page: &str, catalog: &Catalog, version: &str, view: &View) -> Page {
    match page {
        "plugins" => plugins(paths, catalog, view),
        "updates" => updater(paths, version),
        _ => endcord(paths, catalog, version),
    }
}

/// Carries out a switch (`on` is its new state) or a button (`on` is true). Returns what the loader still has to do:
/// open something, relaunch Discord or reload the plugins. A button that changes what the page shows changes `view`.
pub fn act(paths: &Paths, action: &Action, on: bool, view: &mut View) -> io::Result<Option<Effect>> {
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
        Action::Reload if on => Ok(Some(Effect::Reload)),
        Action::Filter(filter) if on => {
            view.filter = *filter;
            Ok(None)
        }
        Action::Settings(plugin) if on => {
            view.settings = plugin.clone();
            Ok(None)
        }
        // A picked choice stays picked, and a button only acts when pressed
        Action::Choice { .. } | Action::Open(_) | Action::Relaunch { .. } | Action::Reload | Action::Filter(_) | Action::Settings(_) => Ok(None),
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

    fn plugin_card<'a>(page: &'a Page, id: &str) -> Option<&'a Card> {
        page.blocks.iter().find_map(|block| match block {
            Block::Grid(grid) => grid.cards.iter().find(|card| matches!(card, Card::Plugin { action: Action::Plugin(card_id), .. } if card_id == id)),
            _ => None,
        })
    }

    #[test]
    fn the_plugins_page_is_a_grid_of_cards_on_first_then_popular() {
        let paths = scratch("plugins");
        let catalog = hide_typing();
        let mut view = View::default();
        let page = build(&paths, "plugins", &catalog, "0.1.0", &view);
        let grid = page.grid(&format!("All Plugins · {}", BUILTIN.len())).unwrap();
        assert_eq!((grid.columns, grid.cards.len()), (2, BUILTIN.len()));
        let Card::Plugin { action, name, on, tags, button, .. } = &grid.cards[0] else { panic!() };
        assert_eq!((action, name.as_str(), *on), (&Action::Plugin("hide-typing".into()), "Hide Typing", false), "popular plugins come first");
        assert_eq!(tags, &vec![line("Popular", Tone::Brand)]);
        assert_eq!(button.as_ref().unwrap().action, Action::Settings(Some("hide-typing".into())), "a plugin with settings has a Settings button");
        assert!(page.switches().iter().any(|(_, label, _, _)| *label == "Message Logger"), "unnamed plugins get a name from their id");
        assert_eq!(page.header.filters.iter().filter(|filter| filter.primary).count(), 1, "one filter is in use");
        assert!(matches!(page.control(0), Some(Control::Button(Action::Open(Place::Plugins)))), "the header's buttons come first");
        assert!(matches!(page.control(1), Some(Control::Button(Action::Filter(Filter::All)))), "then its filters");

        act(&paths, action, true, &mut view).unwrap();
        act(&paths, &Action::Filter(Filter::Enabled), true, &mut view).unwrap();
        let page = build(&paths, "plugins", &catalog, "0.1.0", &view);
        let grid = page.grid("Enabled · 1").unwrap();
        assert!(matches!(&grid.cards[0], Card::Plugin { on: true, .. }));
        assert!(page.header.subtitle.starts_with(&format!("1 on · {} off · {} in all", BUILTIN.len() - 1, BUILTIN.len())));
        assert!(page.header.filters[1].primary, "Enabled is the filter in use");

        act(&paths, &Action::Filter(Filter::All), true, &mut view).unwrap();
        let page = build(&paths, "plugins", &catalog, "0.1.0", &view);
        let Some(Card::Plugin { on: true, .. }) = page.grid(&format!("All Plugins · {}", BUILTIN.len())).unwrap().cards.first() else { panic!() };
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn a_plugins_settings_open_above_the_cards() {
        let paths = scratch("options");
        let catalog = hide_typing();
        let mut view = View::default();
        act(&paths, &Action::Settings(Some("hide-typing".into())), true, &mut view).unwrap();
        let page = build(&paths, "plugins", &catalog, "0.1.0", &view);
        let section = page.section("Hide Typing Settings").unwrap();
        assert!(matches!(&page.blocks[0], Block::Section(first) if first == section), "the open settings come first");
        assert!(matches!(&section.items[0], Item::Button { button, .. } if button.action == Action::Settings(None)), "with a Close button");
        let Some(Card::Plugin { button: Some(close), .. }) = plugin_card(&page, "hide-typing") else { panic!() };
        assert_eq!(close.label, "Close Settings");

        let switches = page.switches();
        let flag = switches.iter().find(|(action, ..)| matches!(action, Action::Flag { key, .. } if key == "self")).unwrap();
        assert_eq!((flag.1, flag.3), ("Hide your own too", false));
        let picked: Vec<&str> =
            switches.iter().filter(|(action, _, _, on)| matches!(action, Action::Choice { .. }) && *on).map(|(_, label, _, _)| *label).collect();
        assert_eq!(picked, vec!["Everywhere"], "the default is picked");
        assert!(page.notes().any(|line| line.contains("Seconds to wait: 5") && line.contains(r"settings\hide-typing.json")));
        assert!(page.notes().any(|line| line.contains("A note: empty")));

        act(&paths, flag.0, true, &mut view).unwrap();
        let dms = switches.iter().find(|(_, label, _, _)| *label == "Only in DMs").unwrap().0;
        act(&paths, dms, true, &mut view).unwrap();
        act(&paths, dms, false, &mut view).unwrap();
        let values = setting_values(&paths, "hide-typing", &catalog["hide-typing"].settings);
        assert_eq!(values["self"], json!(true));
        assert_eq!(values["where"], json!("dms"), "switching a picked choice off leaves it picked");
        assert_eq!(values["delay"], json!(5));

        fs::write(paths.settings("hide-typing"), br#"{"delay":500,"where":"nowhere","self":true}"#).unwrap();
        let values = setting_values(&paths, "hide-typing", &catalog["hide-typing"].settings);
        assert_eq!((values["delay"].clone(), values["where"].clone()), (json!(5), json!("everywhere")), "values the plugin wouldn't take read as the default");
        assert!(set_setting(&paths, "../x", "a", json!(1)).is_err());

        act(&paths, &Action::Settings(None), true, &mut view).unwrap();
        assert!(build(&paths, "plugins", &catalog, "0.1.0", &view).section("Hide Typing Settings").is_none());
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn the_updater_page_sets_the_update_options() {
        let paths = scratch("updates");
        let page = build(&paths, "updates", &Catalog::new(), "0.1.0", &View::default());
        assert_eq!(page.header.subtitle, "Endcord Native v0.1.0");
        assert_eq!(page.header.status, Some(line("Not checked yet", Tone::Muted)));
        assert!(page.section("Releases").unwrap().items.iter().any(|item| matches!(item, Item::Button { label, .. } if label == update::DEFAULT_REPOSITORY)));
        let auto = page.switches().into_iter().find(|(action, ..)| **action == Action::AutoUpdate).unwrap();
        assert!(auto.3, "updates are on by default");
        let mut view = View::default();
        act(&paths, &Action::AutoUpdate, false, &mut view).unwrap();
        act(&paths, &Action::Prereleases, true, &mut view).unwrap();
        let config = Config::load(&paths);
        assert!(!config.auto_update && config.prerelease_updates);
        assert_eq!(
            act(&paths, &Action::Open(Place::Releases), true, &mut view).unwrap(),
            Some(Effect::Open(format!("https://github.com/{}/releases", update::DEFAULT_REPOSITORY)))
        );
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn the_endcord_page_shows_how_endcord_is_doing() {
        let paths = scratch("overview");
        let page = build(&paths, "overview", &hide_typing(), "0.1.0", &View::default());
        assert_eq!(page.header.subtitle, format!("Endcord Native v0.1.0 · 0 of {} plugins on", BUILTIN.len()));
        assert_eq!(page.header.status.as_ref().unwrap().tone, Tone::Muted, "no report from the loader yet");
        let overview = page.grid("Overview").unwrap();
        assert_eq!((overview.columns, overview.cards.len()), (3, 3));
        let actions: Vec<&Action> = page.buttons().into_iter().map(|button| &button.action).collect();
        for wanted in [Action::Reload, Action::Relaunch { plain: false }, Action::Relaunch { plain: true }, Action::Open(Place::Log), Action::Open(Place::Home)]
        {
            assert!(actions.contains(&&wanted), "{wanted:?}");
        }
        assert_eq!(page.controls().len(), page.buttons().len(), "only buttons on this page");

        tab::set_plugin(&paths, "hide-typing", true).unwrap();
        let status = Status {
            state: "running".into(),
            hooks: vec![crate::HookStatus { name: "gateway.frame".into(), active: true, problem: None }],
            counters: crate::Counters { frames: 100, events: 12345, replaced: 7, dropped: 1 },
            ..Status::default()
        };
        status.save(&paths).unwrap();
        let page = build(&paths, "overview", &hide_typing(), "0.1.0", &View::default());
        assert_eq!(page.header.status, Some(line("Running · 1 hook on", Tone::Good)));
        let Card::Stat { value, detail, .. } = &page.grid("Overview").unwrap().cards[0] else { panic!() };
        assert_eq!((value.as_str(), detail.text.as_str()), (format!("1 / {}", BUILTIN.len()).as_str(), "Hide Typing"));
        let Card::Stat { value, .. } = &page.grid("Overview").unwrap().cards[1] else { panic!() };
        assert_eq!(value, "12,345");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn buttons_act_only_when_pressed_and_write_no_config() {
        let paths = scratch("buttons");
        let mut view = View::default();
        for name in ["overview", "plugins", "updates"] {
            let built = build(&paths, name, &Catalog::new(), "0.1.0", &view);
            assert!(!built.header.title.is_empty() && !built.header.buttons.is_empty() && !built.blocks.is_empty(), "{name}");
        }
        let Some(Effect::Open(plugins)) = act(&paths, &Action::Open(Place::Plugins), true, &mut view).unwrap() else { panic!() };
        assert!(std::path::Path::new(&plugins).is_dir(), "the folder is made so there is something to open");
        assert_eq!(act(&paths, &Action::Open(Place::Log), false, &mut view).unwrap(), None);
        assert_eq!(act(&paths, &Action::Relaunch { plain: true }, true, &mut view).unwrap(), Some(Effect::Relaunch { plain: true }));
        assert_eq!(act(&paths, &Action::Reload, true, &mut view).unwrap(), Some(Effect::Reload));
        assert_eq!(act(&paths, &Action::Relaunch { plain: true }, false, &mut view).unwrap(), None);
        assert!(!paths.config().exists(), "buttons write no config");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn controls_are_kept_up_to_a_limit() {
        let paths = scratch("truncate");
        let mut page = build(&paths, "plugins", &Catalog::new(), "0.1.0", &View::default());
        page.truncate_controls(7);
        assert_eq!(page.controls().len(), 7, "the header's five, then two cards");
        assert_eq!(page.blocks.len(), 1);
        page.truncate_controls(3);
        assert_eq!(page.controls().len(), 3);
        assert!(page.blocks.is_empty(), "an emptied grid goes");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn numbers_and_ids_read_well() {
        assert_eq!(prettify("message-logger"), "Message Logger");
        assert_eq!(prettify("show_all"), "Show All");
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1000), "1,000");
        assert_eq!(grouped(1234567), "1,234,567");
    }
}
