//! What Endcord's pages inside Discord's settings show, as plain data. The loader draws this with Discord's own
//! components; keeping the content here means it is tested without Discord.
//!
//! A page is a header card (title, a line under it, a coloured status line, buttons, and filter buttons under them),
//! then blocks top to bottom:
//! - a **section**: a small title over a card of items (a setting with a switch, a row with a button or a drop-down at
//!   its end, or a line of text);
//! - a **search**: a search box across the page, drop-downs side by side under it;
//! - a **grid**: a small title over cards side by side (a plugin with its switch, or a number with a label);
//! - **actions**: a small title over a card of buttons.
//!
//! A drop-down is a field showing what is picked; a click opens its list of choices under it, and picking one closes it
//! again (a drop-down of several picks stays open).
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

use crate::{Config, NAME, Paths, SettingsLocation, Status, tab, update, valid_plugin_id, write_atomic};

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
    /// The official Endcord server's invite
    Server,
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
            Place::Server => Ok(SERVER_INVITE.to_owned()),
        }
    }
}

/// The official Endcord server
pub const SERVER_INVITE: &str = "https://discord.gg/endcord";

/// Which plugins the Plugins page lists
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Enabled,
    Disabled,
    /// Tagged `new`
    New,
    /// From the plugins folder rather than built in
    Yours,
}

impl Filter {
    /// As the Plugins page's "Show" drop-down reads
    pub fn label(self) -> &'static str {
        match self {
            Filter::All => "Show All",
            Filter::Enabled => "Show Enabled",
            Filter::Disabled => "Show Disabled",
            Filter::New => "Show New",
            Filter::Yours => "Show UserPlugins",
        }
    }
}

/// The page's drop-downs, so the view can say which one is open
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropdownId {
    /// Where the Endcord Settings group sits (Endcord page)
    Location,
    /// Which plugins show (Plugins page)
    Show,
    /// Which tags a plugin must have (Plugins page)
    Tags,
    /// A pick-one setting shown as a drop-down, by its place in the plugin's settings (Custom Profile page)
    Setting(u16),
}

/// What the page shows beyond the files: kept by the loader while Discord runs, changed by the page's own buttons
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct View {
    pub filter: Filter,
    /// The plugin whose settings are open on the Plugins page
    pub settings: Option<String>,
    /// What the Plugins page's search box holds
    pub query: String,
    /// Whether typing goes into the search box (it was clicked, and nothing else since)
    pub searching: bool,
    /// The drop-down whose choices are showing
    pub dropdown: Option<DropdownId>,
    /// Tags picked in the Plugins page's tag filter: a plugin is listed when it has every one
    pub tags: Vec<String>,
    /// The plugin text or number setting being typed into, and what it holds so far
    pub editing: Option<Editing>,
    pub draft: String,
    /// Plugins turned on or off and settings changed while Discord runs, as (plugin, setting), so the pages can say when
    /// a restart is needed to see them
    pub changed: Vec<(String, Option<String>)>,
    /// Changes made on a page that is saved with its Save button (Custom Profile) and not written yet, as (plugin,
    /// setting, value); a null value puts the setting back to its default
    pub unsaved: Vec<(String, String, Value)>,
    /// That page was saved, and nothing changed on it since
    pub saved: bool,
    /// The colour picker that is open
    pub picker: Option<PickerState>,
    /// What is typed into the open drop-down's search, and whether keys go there
    pub find: String,
    pub finding: bool,
}

/// A plugin setting being typed into
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Editing {
    pub plugin: String,
    pub key: String,
    /// It takes a number: the text is read as one when it is saved, and kept within these
    pub number: bool,
    pub min: Option<serde_json::Number>,
    pub max: Option<serde_json::Number>,
    /// What it held when typing started: saved again unchanged, nothing is written
    pub from: String,
    /// One number of a colour, typed into its picker; the colour keeps its other numbers
    pub part: Option<Part>,
    /// What is typed is held unsaved, like every change on its page
    pub draft: bool,
}

/// How a colour picker shows its numbers
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ColorMode {
    #[default]
    Rgb,
    Hsl,
    Hex,
}

impl ColorMode {
    /// The next way, as the picker's switch goes round
    pub fn next(self) -> Self {
        match self {
            ColorMode::Rgb => ColorMode::Hsl,
            ColorMode::Hsl => ColorMode::Hex,
            ColorMode::Hex => ColorMode::Rgb,
        }
    }
}

/// One number of a colour
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Red,
    Green,
    Blue,
    /// 0 to 360
    Hue,
    /// 0 to 100
    Saturation,
    Lightness,
    /// The whole colour as `#rrggbb`
    Hex,
}

/// The colour picker open on a page: the setting it sets, the hue its square shows (kept apart from the colour, so a
/// grey keeps the hue it was picked in), how its numbers show, whether its changes are held unsaved, and whether the next
/// click picks a colour off the screen
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickerState {
    pub plugin: String,
    pub key: String,
    pub hue: u16,
    pub mode: ColorMode,
    pub draft: bool,
    pub dropping: bool,
}

impl View {
    /// Whether keys go to the page: the search box, a setting being typed into, or an open drop-down's search
    pub fn takes_keys(&self) -> bool {
        self.searching || self.editing.is_some() || self.finding
    }

    /// The unsaved value of a setting, if it has one (null: back to its default)
    fn unsaved_value(&self, plugin: &str, key: &str) -> Option<&Value> {
        self.unsaved.iter().find(|(p, k, _)| p == plugin && k == key).map(|(_, _, value)| value)
    }

    /// Whether a plugin has changes not saved yet
    pub fn has_unsaved(&self, plugin: &str) -> bool {
        self.unsaved.iter().any(|(p, _, _)| p == plugin)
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
    /// Load every plugin again from its file (a button)
    Reload,
    /// List only some plugins (a button)
    Filter(Filter),
    /// Show a plugin's settings, or close them (a button)
    Settings(Option<String>),
    /// Ask GitHub for a newer release now (a button)
    CheckUpdates,
    /// Type into the Plugins page's search box (a click on it)
    Search,
    /// Empty the search box (a button)
    ClearSearch,
    /// Start Discord with Endcord when Windows starts
    StartOnLogin,
    /// Minimize it when it starts that way
    StartMinimized,
    /// Put the Endcord Settings group here in the sidebar (a drop-down's choice)
    Location(SettingsLocation),
    /// Show a drop-down's choices, or hide them (its field)
    Dropdown(Option<DropdownId>),
    /// Pick a tag in the tag filter, or unpick it (a drop-down's choice; the list stays open)
    Tag(String),
    /// Type into a plugin's text or number setting (a click on its field), starting from what it holds; a number is
    /// kept within its setting's `min` and `max`
    Edit { plugin: String, key: String, number: bool, from: String, min: Option<serde_json::Number>, max: Option<serde_json::Number> },
    /// A plugin's own button (`actions` in its definition)
    PluginAction { plugin: String, key: String },
    /// Write every event plugins see to the log
    DebugLog,
    /// Log where Discord crashed, from the next start
    CrashProbe,
    /// Forget what was found in Discord's code, so the next start looks again (a button)
    ClearCache,
    /// Put these settings of a plugin back to their defaults (a button)
    Reset { plugin: String, keys: Vec<String> },
    /// Show another of Endcord's pages: `overview`, `plugins`, `profile` or `updates` (a button)
    Page(String),
    /// The change inside, held unsaved until the page's Save button. A plugin's own button inside saves first, then
    /// goes to the plugin.
    Draft(Box<Action>),
    /// Write a plugin's unsaved changes (a button)
    Save(String),
    /// Forget them (a button)
    Discard(String),
    /// Show a colour setting's picker, or hide it (its field)
    Picker { plugin: String, key: String },
    /// A colour from the picker's square, with the hue it was picked in
    Pick { plugin: String, key: String, hue: u16, rgb: u32 },
    /// A hue from the picker's bar: the colour keeps its saturation and brightness
    Hue { plugin: String, key: String, hue: u16 },
    /// The picker's numbers as RGB, HSL or hex, in turn
    PickerMode,
    /// The next click in Discord picks the colour under the mouse (the picker's eyedropper)
    Dropper,
    /// Type into one number of a colour (a field of its picker), starting from what it holds
    Part { plugin: String, key: String, part: Part, from: String },
    /// Open a drop-down that has a search, typing going into the search (its field, or the search)
    Find(DropdownId),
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
    /// Look for a newer release now, through `endcord-launch --check-update`
    CheckUpdates,
    /// Typing now goes into the search box
    Search,
    /// Write or remove the Run entry that starts Discord with Windows, as the config now says
    Login,
    /// Move the Endcord Settings group in the sidebar
    Location(SettingsLocation),
    /// Hand a plugin's button press to the plugin
    PluginAction {
        plugin: String,
        key: String,
    },
    /// Show another of Endcord's pages
    Page(String),
    /// The next click in Discord picks the colour under the mouse, for the open picker
    Dropper,
    /// A plugin's unsaved changes were written; once it has them, hand it `then` (a button of its own), or `saved`
    Saved {
        plugin: String,
        then: Option<String>,
    },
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
    /// Gold, for the POPULAR tag
    Warning,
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

/// A colour to pick with one click: its square, and what picking it does
#[derive(Debug, Clone, PartialEq)]
pub struct Swatch {
    /// `0xRRGGBB`
    pub rgb: u32,
    pub action: Action,
    /// It is the colour set now
    pub picked: bool,
}

/// One thing in a section's card
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// A setting: label and description, with a switch at the end; `icon` (one of Discord's icons, by name) before it
    Switch { action: Action, label: String, description: String, on: bool, icon: Option<String> },
    /// Label and description, with a button at the end
    Button { label: String, description: String, button: Button },
    /// Label and description over a row of buttons, the one picked primary: a pick-one setting
    Choices { label: String, description: String, choices: Vec<Button> },
    /// Label and description, with a drop-down at the end
    Dropdown { label: String, description: String, dropdown: Dropdown },
    /// Label and description over a text field: what the setting holds (or a faint placeholder); a click types into it
    Text { label: String, description: String, text: String, placeholder: bool, active: bool, action: Action },
    /// A colour setting: its label, then a field with a square of the colour set and its `#rrggbb` (a faint
    /// placeholder when unset), a click on which shows its picker or hides it, and a button that clears it
    Color {
        label: String,
        description: String,
        value: Option<u32>,
        text: String,
        placeholder: bool,
        open: Action,
        clear: Option<Action>,
        picker: Option<Box<Picker>>,
    },
    /// Something to act on, in gold: a title, a line under it, and a button at the end (Restart required)
    Warning { title: String, text: String, button: Button },
    /// A line of text
    Note(String),
}

/// A colour setting's picker, as a browser's colour picker is laid out: a square of shades of one hue (saturation
/// rising to the right, brightness falling down), under it an eyedropper, the colour set, and a bar of hues, then the
/// colour's numbers with a switch between RGB, HSL and hex, then colours to pick with one click
#[derive(Debug, Clone, PartialEq)]
pub struct Picker {
    /// The hue the square shows, 0 to 360
    pub hue: u16,
    /// The square, row by row, `columns` to a row: each a colour to pick, the one nearest the colour set picked
    pub columns: usize,
    pub cells: Vec<Swatch>,
    /// Picks the colour under the mouse with the next click in Discord
    pub dropper: Action,
    /// The next click picks one
    pub dropping: bool,
    /// The hue bar, left to right, each a hue to pick (its colour where it starts); the one holding the hue picked
    pub hues: Vec<Swatch>,
    /// R G B, H S L, or the hex
    pub fields: Vec<PickerField>,
    /// Switches the numbers between RGB, HSL and hex
    pub mode: Action,
    /// Colours to pick with one click
    pub presets: Vec<Swatch>,
}

/// One number of a colour in its picker: what it holds (or what is typed), its label under it
#[derive(Debug, Clone, PartialEq)]
pub struct PickerField {
    pub label: String,
    pub text: String,
    pub active: bool,
    pub action: Action,
}

/// The picker's square: this many columns and rows
pub const PICKER_COLUMNS: usize = 21;
pub const PICKER_ROWS: usize = 12;
/// The picker's hue bar: this many hues
pub const PICKER_HUES: usize = 36;

/// A small title over a card of items
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Section {
    pub title: String,
    pub items: Vec<Item>,
}

/// One card of a grid
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant, reason = "a page has a few dozen cards, built once a second at most; nothing to save by boxing")]
pub enum Card {
    /// A plugin: its name and tags, a settings gear and its switch, then its description
    Plugin { action: Action, name: String, description: String, on: bool, tags: Vec<Line>, settings: Option<Action> },
    /// A number: a small label, the value large, a line under it
    Stat { label: String, value: String, detail: Line },
}

/// A small panel over a grid, next to the card it belongs to: a plugin's settings
#[derive(Debug, Clone, PartialEq)]
pub struct Popup {
    /// The card it opens from (its index in the grid's cards); it is drawn in that card's row, above the rows
    pub card: usize,
    pub title: String,
    pub description: String,
    /// Its close button
    pub close: Action,
    pub items: Vec<Item>,
}

/// A small title over cards side by side, `columns` to a row, and maybe a popup over them
#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    pub title: String,
    pub columns: usize,
    pub cards: Vec<Card>,
    pub popup: Option<Popup>,
}

impl Grid {
    /// The cards row by row, with the popup in the row it opens from
    pub fn rows(&self) -> Vec<(&[Card], Option<&Popup>)> {
        let columns = self.columns.max(1);
        self.cards.chunks(columns).enumerate().map(|(row, cards)| (cards, self.popup.as_ref().filter(|popup| popup.card / columns == row))).collect()
    }
}

/// A field showing what is picked (or a faint placeholder) with a chevron at its end. Its field is a control that opens
/// or closes it; while open, its choices are listed under it, each a control. One with many choices has a search: open,
/// a search field comes first (a control), what is typed narrows the choices, and only the first [`MAX_FOUND`] show.
#[derive(Debug, Clone, PartialEq)]
pub struct Dropdown {
    pub id: DropdownId,
    /// What the field shows
    pub text: String,
    /// `text` is a placeholder, shown faintly, since nothing is picked
    pub placeholder: bool,
    pub open: bool,
    /// The choices, `primary` on the picked ones (a drop-down with a search: only while open, the ones that match)
    pub options: Vec<Button>,
    /// It has a search
    pub searchable: bool,
    /// Its search while it is open, and what a click on it does (typing goes into it again)
    pub search: Option<(Search, Action)>,
    /// How many more choices match than are listed
    pub more: usize,
}

impl Dropdown {
    /// What a click on the field does: open it (typing into its search, when it has one), or close it when it is open
    pub fn toggle(&self) -> Action {
        match (self.open, self.searchable) {
            (true, _) => Action::Dropdown(None),
            (false, true) => Action::Find(self.id),
            (false, false) => Action::Dropdown(Some(self.id)),
        }
    }
}

/// A drop-down with more choices than this has a search
pub const SEARCH_FROM: usize = 16;
/// A drop-down with a search lists at most this many choices
pub const MAX_FOUND: usize = 40;

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Section(Section),
    /// A search box across the page, drop-downs side by side under it; outside any card
    Search {
        search: Search,
        dropdowns: Vec<Dropdown>,
    },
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

/// A search box: what it holds, or a faint placeholder when that is empty
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Search {
    pub placeholder: String,
    pub query: String,
    /// Typing goes into it: it shows a caret
    pub active: bool,
    /// A cross at its end that empties it, when it holds something
    pub clear: bool,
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
    /// A drop-down's field
    Toggle(&'a Dropdown),
}

impl Control<'_> {
    pub fn action(&self) -> Action {
        match self {
            Control::Switch(action) | Control::Button(action) => (*action).clone(),
            Control::Toggle(dropdown) => dropdown.toggle(),
        }
    }
}

fn item_controls<'a>(items: &'a [Item], out: &mut Vec<Control<'a>>) {
    for item in items {
        match item {
            Item::Switch { action, .. } => out.push(Control::Switch(action)),
            Item::Button { button, .. } | Item::Warning { button, .. } => out.push(Control::Button(&button.action)),
            Item::Choices { choices, .. } => out.extend(choices.iter().map(|choice| Control::Button(&choice.action))),
            Item::Dropdown { dropdown, .. } => dropdown_controls(std::slice::from_ref(dropdown), out),
            Item::Text { action, .. } => out.push(Control::Button(action)),
            // The field, the cross, then the picker, as they are drawn
            Item::Color { open, clear, picker, .. } => {
                out.push(Control::Button(open));
                out.extend(clear.iter().map(Control::Button));
                if let Some(picker) = picker {
                    picker_controls(picker, out);
                }
            }
            Item::Note(_) => {}
        }
    }
}

/// A picker's controls in drawing order: the square row by row, the eyedropper, the hue bar, the numbers, their switch,
/// then the colours to pick
fn picker_controls<'a>(picker: &'a Picker, out: &mut Vec<Control<'a>>) {
    out.extend(picker.cells.iter().map(|cell| Control::Button(&cell.action)));
    out.push(Control::Button(&picker.dropper));
    out.extend(picker.hues.iter().map(|hue| Control::Button(&hue.action)));
    out.extend(picker.fields.iter().map(|field| Control::Button(&field.action)));
    out.push(Control::Button(&picker.mode));
    out.extend(picker.presets.iter().map(|preset| Control::Button(&preset.action)));
}

/// How many controls a picker has
fn picker_count(picker: &Picker) -> usize {
    picker.cells.len() + 1 + picker.hues.len() + picker.fields.len() + 1 + picker.presets.len()
}

/// Drop-downs drawn side by side: every field, then what the open one lists under the fields (its search, then its
/// choices)
fn dropdown_controls<'a>(dropdowns: &'a [Dropdown], out: &mut Vec<Control<'a>>) {
    out.extend(dropdowns.iter().map(Control::Toggle));
    for dropdown in dropdowns.iter().filter(|dropdown| dropdown.open) {
        if let Some((_, find)) = &dropdown.search {
            out.push(Control::Button(find));
        }
        out.extend(dropdown.options.iter().map(|option| Control::Button(&option.action)));
    }
}

impl Page {
    /// Every switch, button and drop-down field in drawing order: the header's buttons, its filters, then each block top
    /// to bottom. A search block is its box, the box's cross, then its drop-downs (every field, then the open one's
    /// choices). In a grid, each row's cards (a card's gear, then its switch), then the popup of that row (its close
    /// button, then its items).
    pub fn controls(&self) -> Vec<Control<'_>> {
        let mut out: Vec<Control<'_>> = self.header.buttons.iter().map(|button| Control::Button(&button.action)).collect();
        out.extend(self.header.filters.iter().map(|button| Control::Button(&button.action)));
        for block in &self.blocks {
            match block {
                Block::Section(section) => item_controls(&section.items, &mut out),
                Block::Search { search, dropdowns } => {
                    out.push(Control::Button(&Action::Search));
                    if search.clear {
                        out.push(Control::Button(&Action::ClearSearch));
                    }
                    dropdown_controls(dropdowns, &mut out);
                }
                Block::Grid(grid) => {
                    for (cards, popup) in grid.rows() {
                        for card in cards {
                            if let Card::Plugin { action, settings, .. } = card {
                                if let Some(settings) = settings {
                                    out.push(Control::Button(settings));
                                }
                                out.push(Control::Switch(action));
                            }
                        }
                        if let Some(popup) = popup {
                            out.push(Control::Button(&popup.close));
                            item_controls(&popup.items, &mut out);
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

    /// Every item of the sections and the popup
    fn items(&self) -> impl Iterator<Item = &Item> {
        self.blocks.iter().flat_map(|block| match block {
            Block::Section(section) => section.items.iter(),
            Block::Grid(Grid { popup: Some(popup), .. }) => popup.items.iter(),
            _ => [].iter(),
        })
    }

    /// Every switch, in sections, the popup and on plugin cards, as (action, label, description, on)
    pub fn switches(&self) -> Vec<(&Action, &str, &str, bool)> {
        let mut out: Vec<(&Action, &str, &str, bool)> = self
            .items()
            .filter_map(|item| match item {
                Item::Switch { action, label, description, on, .. } => Some((action, label.as_str(), description.as_str(), *on)),
                _ => None,
            })
            .collect();
        for block in &self.blocks {
            if let Block::Grid(grid) = block {
                for card in &grid.cards {
                    if let Card::Plugin { action, name, description, on, .. } = card {
                        out.push((action, name.as_str(), description.as_str(), *on));
                    }
                }
            }
        }
        out
    }

    /// Every button on the page, the header's first (a pick-one setting's choices included)
    pub fn buttons(&self) -> Vec<&Button> {
        let mut out: Vec<&Button> = self.header.buttons.iter().chain(&self.header.filters).collect();
        for block in &self.blocks {
            match block {
                Block::Section(section) => out.extend(section.items.iter().flat_map(|item| match item {
                    Item::Button { button, .. } | Item::Warning { button, .. } => std::slice::from_ref(button),
                    Item::Choices { choices, .. } => choices.as_slice(),
                    _ => &[],
                })),
                Block::Search { .. } | Block::Grid(_) => {}
                Block::Actions { buttons, .. } => out.extend(buttons),
            }
        }
        out
    }

    /// Every drop-down on the page, in its sections and search blocks
    pub fn dropdowns(&self) -> Vec<&Dropdown> {
        let mut out = Vec::new();
        for block in &self.blocks {
            match block {
                Block::Section(section) => {
                    out.extend(section.items.iter().filter_map(|item| if let Item::Dropdown { dropdown, .. } = item { Some(dropdown) } else { None }))
                }
                Block::Search { dropdowns, .. } => out.extend(dropdowns),
                Block::Grid(_) | Block::Actions { .. } => {}
            }
        }
        out
    }

    pub fn dropdown(&self, id: DropdownId) -> Option<&Dropdown> {
        self.dropdowns().into_iter().find(|dropdown| dropdown.id == id)
    }

    /// The search block's box, if the page has one
    pub fn search(&self) -> Option<&Search> {
        self.blocks.iter().find_map(|block| if let Block::Search { search, .. } = block { Some(search) } else { None })
    }

    /// Every choice of a pick-one setting, in the sections and the popup, as (action, label, picked)
    pub fn choices(&self) -> Vec<(&Action, &str, bool)> {
        self.items()
            .flat_map(|item| match item {
                Item::Choices { choices, .. } => choices.iter().map(|choice| (&choice.action, choice.label.as_str(), choice.primary)).collect(),
                _ => Vec::new(),
            })
            .collect()
    }

    /// Every line of text in the sections and the popup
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

    /// Keeps at most `limit` controls. The popup goes first when there are too many; then what comes after the last
    /// control kept is dropped, and so are blocks left empty.
    pub fn truncate_controls(&mut self, limit: usize) {
        if self.controls().len() > limit {
            for block in &mut self.blocks {
                if let Block::Grid(grid) = block {
                    grid.popup = None;
                }
            }
        }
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
        let dropdown_count = |dropdown: &Dropdown| 1 + if dropdown.open { dropdown.options.len() + usize::from(dropdown.search.is_some()) } else { 0 };
        self.header.buttons.retain(|_| take(1));
        self.header.filters.retain(|_| take(1));
        for block in &mut self.blocks {
            match block {
                Block::Section(section) => section.items.retain(|item| match item {
                    Item::Note(_) => true,
                    Item::Choices { choices, .. } => take(choices.len()),
                    Item::Dropdown { dropdown, .. } => take(dropdown_count(dropdown)),
                    Item::Color { clear, picker, .. } => take(1 + usize::from(clear.is_some()) + picker.as_deref().map_or(0, picker_count)),
                    _ => take(1),
                }),
                Block::Search { search, dropdowns } => {
                    if take(1 + usize::from(search.clear)) {
                        let count = dropdowns.iter().map(dropdown_count).sum();
                        if !take(count) {
                            dropdowns.clear();
                        }
                    } else {
                        dropdowns.clear();
                        // An empty placeholder marks the box as dropped; the block goes below
                        *search = Search::default();
                    }
                }
                Block::Grid(grid) => grid.cards.retain(|card| match card {
                    Card::Plugin { settings, .. } => take(1 + usize::from(settings.is_some())),
                    Card::Stat { .. } => true,
                }),
                Block::Actions { buttons, .. } => buttons.retain(|_| take(1)),
            }
        }
        self.blocks.retain(|block| match block {
            Block::Section(section) => !section.items.is_empty(),
            Block::Search { search, .. } => !search.placeholder.is_empty(),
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
        self.items.push(Item::Switch { action, label: label.into(), description: description.into(), on, icon: None });
    }

    fn button(&mut self, label: impl Into<String>, description: impl Into<String>, button: Button) {
        self.items.push(Item::Button { label: label.into(), description: description.into(), button });
    }

    fn dropdown(&mut self, label: impl Into<String>, description: impl Into<String>, dropdown: Dropdown) {
        self.items.push(Item::Dropdown { label: label.into(), description: description.into(), dropdown });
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
    /// The plugin's own buttons: `{ key: { label, description } }`
    pub actions: Value,
    /// Turning it on or off shows fully only after Discord restarts (`restartNeeded` in its definition)
    pub restart: bool,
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
        .and_then(|bytes| serde_json::from_slice::<Value>(crate::without_bom(&bytes)).ok())
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default()
}

/// Writes a plugin's settings file; one there that doesn't read is kept as `<id>.json.unreadable` first
fn write_settings(paths: &Paths, plugin: &str, settings: Map<String, Value>) -> io::Result<()> {
    crate::keep_unreadable(&paths.settings(plugin));
    write_atomic(&paths.settings(plugin), &serde_json::to_vec_pretty(&Value::Object(settings)).map_err(io::Error::other)?)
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
    write_settings(paths, plugin, saved)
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

/// The colours a colour setting offers with one click: Discord's role colours, its brand colours, white and black
pub const PALETTE: [u32; 24] = [
    0x1abc9c, 0x2ecc71, 0x3498db, 0x9b59b6, 0xe91e63, 0xf1c40f, 0xe67e22, 0xe74c3c, 0x95a5a6, 0x607d8b, 0x5865f2, 0xeb459e, 0x11806a, 0x1f8b4c, 0x206694,
    0x71368a, 0xad1457, 0xc27c0e, 0xa84300, 0x992d22, 0x979c9f, 0x546e7a, 0xffffff, 0x000000,
];

/// `#rrggbb` (the `#` optional) as `0xRRGGBB`
pub fn parse_color(text: &str) -> Option<u32> {
    let hex = text.trim().strip_prefix('#').unwrap_or(text.trim());
    (hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then(|| u32::from_str_radix(hex, 16).ok()).flatten()
}

/// Like [`parse_color`], and `#rgb` too, as a colour is typed
fn parse_typed_color(text: &str) -> Option<u32> {
    let hex = text.trim().strip_prefix('#').unwrap_or(text.trim());
    if hex.len() == 3 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        let doubled: String = hex.chars().flat_map(|c| [c, c]).collect();
        return u32::from_str_radix(&doubled, 16).ok();
    }
    parse_color(hex)
}

fn channels(rgb: u32) -> [f32; 3] {
    [(rgb >> 16) & 0xff, (rgb >> 8) & 0xff, rgb & 0xff].map(|channel| channel as f32 / 255.0)
}

fn from_channels([r, g, b]: [f32; 3]) -> u32 {
    let byte = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
    (byte(r) << 16) | (byte(g) << 8) | byte(b)
}

/// A hue (0 to 360), saturation and value (0 to 1) as `0xRRGGBB`
pub fn hsv_to_rgb(hue: f32, saturation: f32, value: f32) -> u32 {
    let hue = hue.rem_euclid(360.0) / 60.0;
    let chroma = value * saturation;
    let x = chroma * (1.0 - (hue % 2.0 - 1.0).abs());
    let (r, g, b) = match hue as u32 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let m = value - chroma;
    from_channels([r + m, g + m, b + m])
}

/// `0xRRGGBB` as a hue (0 to 360), saturation and value (0 to 1)
pub fn rgb_to_hsv(rgb: u32) -> (f32, f32, f32) {
    let [r, g, b] = channels(rgb);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let delta = max - min;
    let hue = if delta <= f32::EPSILON {
        0.0
    } else if max == r {
        60.0 * ((g - b) / delta).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    (hue, if max <= f32::EPSILON { 0.0 } else { delta / max }, max)
}

/// `0xRRGGBB` as a hue (0 to 360), saturation and lightness (0 to 1)
pub fn rgb_to_hsl(rgb: u32) -> (f32, f32, f32) {
    let (hue, saturation, value) = rgb_to_hsv(rgb);
    let lightness = value * (1.0 - saturation / 2.0);
    let saturation = if lightness <= f32::EPSILON || lightness >= 1.0 - f32::EPSILON { 0.0 } else { (value - lightness) / lightness.min(1.0 - lightness) };
    (hue, saturation, lightness)
}

/// A hue (0 to 360), saturation and lightness (0 to 1) as `0xRRGGBB`
pub fn hsl_to_rgb(hue: f32, saturation: f32, lightness: f32) -> u32 {
    let value = lightness + saturation * lightness.min(1.0 - lightness);
    let saturation = if value <= f32::EPSILON { 0.0 } else { 2.0 * (1.0 - lightness / value) };
    hsv_to_rgb(hue, saturation, value)
}

/// Whether a colour has a hue to speak of, so the picker's square can follow it
fn has_hue(rgb: u32) -> bool {
    let (_, saturation, value) = rgb_to_hsv(rgb);
    saturation > 0.08 && value > 0.08
}

/// The open picker of a colour setting: its square in `hue`, the cell nearest `current` picked, its hue bar, its
/// numbers as `state.mode` says (the one being typed into shows what is typed), and the colours to pick
fn picker(id: &str, key: &str, current: Option<u32>, state: &PickerState, view: &View, wrap: &dyn Fn(Action) -> Action) -> Picker {
    let hue = f32::from(state.hue);
    let (columns, rows) = (PICKER_COLUMNS, PICKER_ROWS);
    let (_, saturation, value) = current.map(rgb_to_hsv).unwrap_or((0.0, -1.0, -1.0));
    let nearest = (saturation >= 0.0).then(|| {
        let column = (saturation * (columns - 1) as f32).round() as usize;
        let row = ((1.0 - value) * (rows - 1) as f32).round() as usize;
        row * columns + column
    });
    let mut cells = Vec::with_capacity(columns * rows);
    for row in 0..rows {
        for column in 0..columns {
            let rgb = hsv_to_rgb(hue, column as f32 / (columns - 1) as f32, 1.0 - row as f32 / (rows - 1) as f32);
            let action = wrap(Action::Pick { plugin: id.into(), key: key.into(), hue: state.hue, rgb });
            cells.push(Swatch { rgb, action, picked: nearest == Some(row * columns + column) });
        }
    }
    let step = 360.0 / PICKER_HUES as f32;
    let hues = (0..PICKER_HUES)
        .map(|index| {
            let start = index as f32 * step;
            let center = (start + step / 2.0).round() as u16;
            Swatch {
                rgb: hsv_to_rgb(start, 1.0, 1.0),
                action: wrap(Action::Hue { plugin: id.into(), key: key.into(), hue: center }),
                picked: (hue / step) as usize == index,
            }
        })
        .collect();
    let typing = |part: Part| view.editing.as_ref().is_some_and(|editing| editing.plugin == id && editing.key == key && editing.part == Some(part));
    let field = |label: &str, part: Part, value: String| {
        let active = typing(part);
        PickerField {
            label: label.into(),
            text: if active { view.draft.clone() } else { value.clone() },
            active,
            action: wrap(Action::Part { plugin: id.into(), key: key.into(), part, from: value }),
        }
    };
    let number = |value: Option<f32>| value.map(|value| format!("{}", value.round() as i32)).unwrap_or_default();
    let fields = match state.mode {
        ColorMode::Rgb => {
            let [r, g, b] = current.map(|rgb| channels(rgb).map(|channel| channel * 255.0)).map_or([None; 3], |values| values.map(Some));
            vec![field("R", Part::Red, number(r)), field("G", Part::Green, number(g)), field("B", Part::Blue, number(b))]
        }
        ColorMode::Hsl => {
            let (h, s, l) = current.map(rgb_to_hsl).map_or((None, None, None), |(h, s, l)| (Some(h), Some(s * 100.0), Some(l * 100.0)));
            vec![field("H", Part::Hue, number(h)), field("S", Part::Saturation, number(s)), field("L", Part::Lightness, number(l))]
        }
        ColorMode::Hex => vec![field("HEX", Part::Hex, current.map(|rgb| format!("#{rgb:06x}")).unwrap_or_default())],
    };
    let presets = PALETTE
        .iter()
        .map(|&rgb| Swatch {
            rgb,
            picked: current == Some(rgb),
            action: wrap(Action::Choice { plugin: id.into(), key: key.into(), value: Value::String(format!("#{rgb:06x}")) }),
        })
        .collect();
    Picker { hue: state.hue, columns, cells, dropper: Action::Dropper, dropping: state.dropping, hues, fields, mode: Action::PickerMode, presets }
}

/// A plugin's settings (or buttons) in the order it declared them: JSON objects come back sorted by key, so each may
/// carry its place as `order`; the rest follow by key
fn ordered(schema: &Value) -> Vec<(&String, &Value)> {
    let mut settings: Vec<(&String, &Value)> = schema.as_object().into_iter().flatten().collect();
    settings.sort_by(|a, b| {
        let place = |setting: &Value| setting.get("order").and_then(Value::as_f64).unwrap_or(f64::MAX);
        place(a.1).total_cmp(&place(b.1))
    });
    settings
}

/// The page a setting or a plugin's button belongs to, when it isn't the plugin's own settings
fn page_of(entry: &Value) -> Option<&str> {
    entry.get("page").and_then(Value::as_str).filter(|page| !page.is_empty())
}

/// One setting as an item: a switch for on/off, a row of buttons for a few choices (a drop-down for many when `index`
/// names it, with a search for very many), a field that opens a colour picker for a colour, a text field for text or a
/// number (the one being typed into shows what is typed). With `draft`, its changes are held unsaved.
fn setting_item(id: &str, key: &str, setting: &Value, value: &Value, view: &View, index: Option<u16>, draft: bool) -> Item {
    let wrap = |action: Action| if draft { Action::Draft(Box::new(action)) } else { action };
    let title = setting.get("description").and_then(Value::as_str).filter(|text| !text.is_empty()).map(str::to_owned).unwrap_or_else(|| prettify(key));
    let note = setting.get("note").and_then(Value::as_str).unwrap_or_default().to_owned();
    let icon = setting.get("icon").and_then(Value::as_str).filter(|icon| !icon.is_empty()).map(str::to_owned);
    match setting.get("type").and_then(Value::as_str) {
        Some("boolean") => Item::Switch {
            action: wrap(Action::Flag { plugin: id.into(), key: key.into() }),
            label: title,
            description: note,
            on: *value == Value::Bool(true),
            icon,
        },
        Some("select") => {
            let buttons: Vec<Button> = choices(setting)
                .into_iter()
                .map(|(label, choice)| Button {
                    label,
                    primary: choice == *value,
                    action: wrap(Action::Choice { plugin: id.into(), key: key.into(), value: choice }),
                })
                .collect();
            match index {
                Some(index) if buttons.len() > SEARCH_FROM => {
                    let what = setting.get("noun").and_then(Value::as_str).unwrap_or("choices");
                    Item::Dropdown { label: title, description: note, dropdown: browse(DropdownId::Setting(index), view, buttons, what) }
                }
                Some(index) if buttons.len() > 4 => {
                    let dropdown = pick_one(DropdownId::Setting(index), view, buttons);
                    Item::Dropdown { label: title, description: note, dropdown }
                }
                _ => Item::Choices { label: title, description: note, choices: buttons },
            }
        }
        Some("color") => {
            let current = parse_color(value.as_str().unwrap_or_default());
            let (text, placeholder) = match current {
                Some(rgb) => (format!("#{rgb:06x}"), false),
                None => (setting.get("placeholder").and_then(Value::as_str).unwrap_or("Not set").to_owned(), true),
            };
            let state = view.picker.as_ref().filter(|state| state.plugin == id && state.key == key);
            Item::Color {
                label: title,
                description: note,
                value: current,
                text,
                placeholder,
                open: wrap(Action::Picker { plugin: id.into(), key: key.into() }),
                clear: current.map(|_| wrap(Action::Choice { plugin: id.into(), key: key.into(), value: Value::String(String::new()) })),
                picker: state.map(|state| Box::new(picker(id, key, current, state, view, &wrap))),
            }
        }
        kind => {
            let number = kind == Some("number");
            let active = view.editing.as_ref().is_some_and(|editing| editing.plugin == id && editing.key == key);
            let secret = setting.get("secret").and_then(Value::as_bool).unwrap_or(false);
            let held = match value {
                Value::String(text) => text.clone(),
                Value::Null => String::new(),
                other => other.to_string(),
            };
            let (text, placeholder) = if active {
                (view.draft.clone(), false)
            } else if held.is_empty() {
                (setting.get("placeholder").and_then(Value::as_str).unwrap_or("Not set").to_owned(), true)
            } else if secret {
                ("•".repeat(8), false)
            } else {
                (held.clone(), false)
            };
            Item::Text {
                label: title,
                description: note,
                text,
                placeholder,
                active,
                action: wrap(Action::Edit {
                    plugin: id.into(),
                    key: key.into(),
                    number,
                    from: held,
                    min: setting.get("min").and_then(Value::as_number).cloned(),
                    max: setting.get("max").and_then(Value::as_number).cloned(),
                }),
            }
        }
    }
}

/// A plugin's options as items, then the plugin's own buttons; settings and buttons that belong to a page of their own
/// are left to it
fn plugin_options(section: &mut Section, paths: &Paths, id: &str, schema: &Value, actions: &Value, view: &View) {
    let values = setting_values(paths, id, schema);
    for (key, setting) in ordered(schema) {
        if page_of(setting).is_some() {
            continue;
        }
        let value = values.get(key).cloned().unwrap_or(Value::Null);
        section.items.push(setting_item(id, key, setting, &value, view, None, false));
    }
    for (key, action) in ordered(actions) {
        if page_of(action).is_some() && action.get("alsoInSettings").and_then(Value::as_bool) != Some(true) {
            continue;
        }
        let label = action.get("label").and_then(Value::as_str).filter(|text| !text.is_empty()).map(str::to_owned).unwrap_or_else(|| prettify(key));
        let description = action.get("description").and_then(Value::as_str).unwrap_or_default();
        let row = if description.is_empty() { label.clone() } else { description.to_owned() };
        let target = action.get("opens").and_then(Value::as_str).filter(|page| !page.is_empty());
        let pressed = match target {
            Some(page) => Action::Page(page.to_owned()),
            // A button that works on what its page holds unsaved (Share) saves that first here too
            None if action.get("saves").and_then(Value::as_bool) == Some(true) => {
                Action::Draft(Box::new(Action::PluginAction { plugin: id.into(), key: key.clone() }))
            }
            None => Action::PluginAction { plugin: id.into(), key: key.clone() },
        };
        section.button(row, "", Button { label, action: pressed, primary: target.is_some() });
    }
}

/// The plugins whose changes made while Discord runs show fully only after it restarts, by name
fn restart_names(catalog: &Catalog, view: &View) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for (plugin, key) in &view.changed {
        let Some(meta) = catalog.get(plugin) else { continue };
        let setting_needs = key.as_ref().and_then(|key| meta.settings.get(key)).and_then(|setting| setting.get("restartNeeded")).and_then(Value::as_bool);
        let needs = match key {
            None => meta.restart,
            Some(_) => setting_needs.unwrap_or(false),
        };
        let name = if meta.name.is_empty() { prettify(plugin) } else { meta.name.clone() };
        if needs && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// The gold card that asks for a restart, as Endcord's plugin page shows it, when a change needs one
fn restart_block(catalog: &Catalog, view: &View) -> Option<Block> {
    let names = restart_names(catalog, view);
    if names.is_empty() {
        return None;
    }
    let mut section = Section::new("");
    section.items.push(Item::Warning {
        title: "Restart required".into(),
        text: format!("Restart now to apply new plugins and their settings ({}).", names.join(", ")),
        button: Button { label: "Restart".into(), action: Action::Relaunch { plain: false }, primary: true },
    });
    Some(Block::Section(section))
}

fn has_options(meta: Option<&PluginMeta>) -> bool {
    let any = |value: &Value| value.as_object().is_some_and(|map| !map.is_empty());
    meta.is_some_and(|meta| any(&meta.settings) || any(&meta.actions))
}

/// A red line for the header when something is wrong in the loader's report; nothing when all is well
fn problem(status: Option<&Status>) -> Option<Line> {
    let status = status?;
    if status.state != "running" {
        return Some(line(status.problem.clone().unwrap_or_else(|| format!("Endcord is {}", status.state)), Tone::Bad));
    }
    let off: Vec<&str> = status.hooks.iter().filter(|hook| !hook.active).map(|hook| hook.name.as_str()).collect();
    let failed = status.plugins.iter().filter(|plugin| plugin.error.is_some()).count();
    match (off.len(), failed) {
        (0, 0) => None,
        (0, failed) => Some(line(format!("{} failed to start", plural(failed, "plugin", "plugins")), Tone::Bad)),
        (_, _) => Some(line(format!("Off on this build: {}", off.join(", ")), Tone::Bad)),
    }
}

/// A drop-down of single picks: the field reads the picked choice's label
fn pick_one(id: DropdownId, view: &View, options: Vec<Button>) -> Dropdown {
    let text = options.iter().find(|option| option.primary).map(|option| option.label.clone()).unwrap_or_default();
    Dropdown { id, text, placeholder: false, open: view.dropdown == Some(id), options, searchable: false, search: None, more: 0 }
}

/// A drop-down of single picks with a search, for many choices: closed, it only names the picked one; open, its search
/// and the first [`MAX_FOUND`] choices whose label has every word typed (case doesn't matter). `what` names the choices
/// in the search's placeholder.
fn browse(id: DropdownId, view: &View, options: Vec<Button>, what: &str) -> Dropdown {
    let open = view.dropdown == Some(id);
    let total = options.len();
    let text = options.iter().find(|option| option.primary).map(|option| option.label.clone()).unwrap_or_default();
    if !open {
        return Dropdown { id, text, placeholder: false, open, options: Vec::new(), searchable: true, search: None, more: 0 };
    }
    let query = view.find.to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut found: Vec<Button> = options.into_iter().filter(|option| words.iter().all(|word| option.label.to_lowercase().contains(word))).collect();
    let more = found.len().saturating_sub(MAX_FOUND);
    found.truncate(MAX_FOUND);
    let search = Search { placeholder: format!("Search {total} {what}…"), query: view.find.clone(), active: view.finding, clear: false };
    Dropdown { id, text, placeholder: false, open, options: found, searchable: true, search: Some((search, Action::Find(id))), more }
}

/// Endcord's own page: how it starts, where it shows, and what a developer needs
fn endcord(paths: &Paths, version: &str, view: &View) -> Page {
    let config = Config::load(paths);
    let header = Header {
        title: NAME.into(),
        subtitle: format!("v{version}"),
        status: problem(Status::load(paths).as_ref()),
        buttons: vec![button("Relaunch Discord", Action::Relaunch { plain: false })],
        filters: Vec::new(),
    };

    let mut general = Section::new("General");
    general.switch(Action::StartOnLogin, "Start with Windows", "Opens Discord with Endcord when you sign in.", config.start_on_login);
    general.switch(Action::StartMinimized, "Start minimized", "When it starts with Windows, keeps the window down in the taskbar.", config.start_minimized);
    let locations = SettingsLocation::ALL
        .iter()
        .map(|&location| Button { label: location.label().into(), action: Action::Location(location), primary: location == config.settings_location })
        .collect();
    general.dropdown("Where to put the Endcord settings section", "", pick_one(DropdownId::Location, view, locations));
    general.button("Endcord folder", "Plugins, settings and logs.", button("Open", Action::Open(Place::Home)));
    general.button("Plugins folder", "Put a .js plugin here and it shows up in Plugins.", button("Open", Action::Open(Place::Plugins)));

    let mut developer = Section::new("Developer");
    developer.switch(Action::DebugLog, "Debug logging", "Writes every event the plugins see to the log.", config.debug_log);
    developer.switch(Action::CrashProbe, "Crash probe", "Logs where Discord crashed. Takes effect after a relaunch.", config.crash_probe);
    developer.button("Log", "Endcord's log, with every plugin's messages.", button("Open", Action::Open(Place::Log)));
    developer.button("Reload plugins", "Loads every plugin again from its file.", button("Reload", Action::Reload));
    developer.button("Clear cache", "Endcord looks through Discord's code again on the next start.", button("Clear", Action::ClearCache));

    let mut trouble = Section::new("Troubleshooting");
    trouble.button("Safe mode", "Restarts Discord without Endcord.", button("Restart", Action::Relaunch { plain: true }));

    let mut about = Section::new("About");
    about.button(
        "Endcord server",
        "The official Endcord server: help, news, and where CustomProfile shares profiles.",
        Button { label: "Join".into(), action: Action::Open(Place::Server), primary: true },
    );
    about.button("Source code", "", button("GitHub", Action::Open(Place::Source)));

    Page { header, blocks: vec![Block::Section(general), Block::Section(developer), Block::Section(trouble), Block::Section(about)] }
}

/// The first letters of a name's words, lowercase: "Message Logger" is "ml"
fn initials(name: &str) -> String {
    name.split_whitespace().filter_map(|word| word.chars().next()).flat_map(char::to_lowercase).collect()
}

/// Whether a plugin matches what the search box holds: its name, initials, id, description, tags, or (from three
/// letters on) its settings' descriptions. Case doesn't matter; every word typed has to be found.
fn matches(query: &str, id: &str, name: &str, meta: Option<&PluginMeta>) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    let mut text = format!("{} {} {}", name.to_lowercase(), id, initials(name));
    if let Some(meta) = meta {
        text.push(' ');
        text.push_str(&meta.description.to_lowercase());
        for tag in &meta.tags {
            text.push(' ');
            text.push_str(&tag.to_lowercase());
        }
        if query.chars().count() >= 3 {
            for setting in meta.settings.as_object().into_iter().flat_map(|settings| settings.values()) {
                if let Some(description) = setting.get("description").and_then(Value::as_str) {
                    text.push(' ');
                    text.push_str(&description.to_lowercase());
                }
            }
        }
    }
    query.split_whitespace().all(|word| text.contains(word))
}

/// Tags the catalog gives special looks to, rather than listing them in the tag filter
const MARKS: [&str; 2] = ["popular", "new"];

/// Every plugin as a card, two to a row. The header counts them, and a count picks which show (picked again, all
/// show); under it the search box and two drop-downs, which to show and which tags they must have. One plugin's
/// settings can be open over the cards. The order doesn't change when a plugin is turned on or off: popular ones first,
/// then by name.
fn plugins(paths: &Paths, catalog: &Catalog, view: &View) -> Page {
    let rows = tab::plugin_rows(paths);
    let has_tag = |id: &str, tag: &str| catalog.get(id).is_some_and(|meta| meta.tags.iter().any(|t| t.eq_ignore_ascii_case(tag)));
    let name_of =
        |row: &tab::PluginRow| catalog.get(&row.id).map(|meta| meta.name.clone()).filter(|name| !name.is_empty()).unwrap_or_else(|| prettify(&row.id));

    let total = rows.len();
    let enabled = rows.iter().filter(|row| row.enabled).count();
    let fresh = rows.iter().filter(|row| has_tag(&row.id, "new")).count();
    let yours = rows.iter().any(|row| !row.builtin);
    let count = |label: &str, value: usize, which: Filter| Button {
        label: format!("{label} {value}"),
        // Picking the count in use again shows every plugin
        action: Action::Filter(if view.filter == which { Filter::All } else { which }),
        primary: view.filter == which,
    };
    let mut counts = vec![count("Enabled", enabled, Filter::Enabled), count("Disabled", total - enabled, Filter::Disabled)];
    if fresh > 0 {
        counts.push(count("New", fresh, Filter::New));
    }
    counts.push(Button { label: format!("Total {total}"), action: Action::Filter(Filter::All), primary: false });
    let header = Header { title: "Plugins".into(), subtitle: String::new(), status: None, buttons: Vec::new(), filters: counts };

    let mut shows = vec![Filter::All, Filter::Enabled, Filter::Disabled, Filter::New];
    if yours {
        shows.push(Filter::Yours);
    }
    let show = pick_one(
        DropdownId::Show,
        view,
        shows.into_iter().map(|which| Button { label: which.label().into(), action: Action::Filter(which), primary: view.filter == which }).collect(),
    );
    // The tags the plugins have, and any picked one no plugin has any more, so it can be unpicked
    let mut tags: Vec<String> = catalog
        .values()
        .flat_map(|meta| meta.tags.iter())
        .chain(&view.tags)
        .filter(|tag| !MARKS.iter().any(|mark| tag.eq_ignore_ascii_case(mark)))
        .cloned()
        .collect();
    tags.sort_by_key(|tag| tag.to_lowercase());
    tags.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    let tag_filter = Dropdown {
        id: DropdownId::Tags,
        text: if view.tags.is_empty() { "Filter by Tags".into() } else { view.tags.join(", ") },
        placeholder: view.tags.is_empty(),
        open: view.dropdown == Some(DropdownId::Tags),
        options: tags
            .into_iter()
            .map(|tag| Button { primary: view.tags.iter().any(|picked| picked.eq_ignore_ascii_case(&tag)), action: Action::Tag(tag.clone()), label: tag })
            .collect(),
        searchable: false,
        search: None,
        more: 0,
    };
    let search = Block::Search {
        search: Search {
            placeholder: "Search plugins and their settings...".into(),
            query: view.query.clone(),
            active: view.searching,
            clear: !view.query.is_empty(),
        },
        dropdowns: vec![show, tag_filter],
    };

    let mut listed: Vec<(bool, String, &tab::PluginRow)> = rows
        .iter()
        .filter(|row| match view.filter {
            Filter::All => true,
            Filter::Enabled => row.enabled,
            Filter::Disabled => !row.enabled,
            Filter::New => has_tag(&row.id, "new"),
            Filter::Yours => !row.builtin,
        })
        .filter(|row| view.tags.iter().all(|tag| has_tag(&row.id, tag)))
        .map(|row| (has_tag(&row.id, "popular"), name_of(row), row))
        .filter(|(_, name, row)| matches(&view.query, &row.id, name, catalog.get(&row.id)))
        .collect();
    listed.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));

    let mut popup = None;
    let mut cards = Vec::with_capacity(listed.len());
    for (index, (popular, name, row)) in listed.into_iter().enumerate() {
        let meta = catalog.get(&row.id);
        let mut tags = Vec::new();
        if popular {
            tags.push(line("POPULAR", Tone::Brand));
        }
        if has_tag(&row.id, "new") {
            tags.push(line("NEW", Tone::Good));
        }
        if !row.builtin {
            tags.push(line("YOURS", Tone::Muted));
        }
        let open = view.settings.as_deref() == Some(row.id.as_str());
        if open && let Some(meta) = meta {
            let mut options = Section::new("");
            plugin_options(&mut options, paths, &row.id, &meta.settings, &meta.actions, view);
            popup =
                Some(Popup { card: index, title: name.clone(), description: meta.description.clone(), close: Action::Settings(None), items: options.items });
        }
        cards.push(Card::Plugin {
            action: Action::Plugin(row.id.clone()),
            name,
            description: meta.map(|meta| meta.description.clone()).unwrap_or_default(),
            on: row.enabled,
            tags,
            // The gear of the open plugin closes its settings again
            settings: has_options(meta).then(|| Action::Settings((!open).then(|| row.id.clone()))),
        });
    }
    let block = if cards.is_empty() {
        let mut empty = Section::new("");
        let query = view.query.trim();
        empty.note(if query.is_empty() { "Nothing here.".to_owned() } else { format!("No plugin matches \"{query}\".") });
        Block::Section(empty)
    } else {
        Block::Grid(Grid { title: String::new(), columns: 2, cards, popup })
    };
    let mut blocks: Vec<Block> = restart_block(catalog, view).into_iter().collect();
    blocks.push(search);
    blocks.push(block);
    Page { header, blocks }
}

/// The plugin the Custom Profile page edits
pub const PROFILE_PLUGIN: &str = "custom-profile";

/// Custom Profile: the settings CustomProfile keeps for the profile page, grouped under their sections in the order the
/// plugin declares them, its buttons for that page in the header, and a restart card when turning it on needs one.
/// With the plugin off, a switch to turn it on comes first.
///
/// Changes here are held unsaved, as in Endcord's own Custom Profile window: the header says so, Save writes them all at
/// once (and the plugin shows them right away, no restart), Discard forgets them, and a card at the end of the page
/// saves too, so nobody has to scroll back up. Reset puts the page back to the defaults, to be saved the same way.
fn profile(paths: &Paths, catalog: &Catalog, view: &View) -> Page {
    let meta = catalog.get(PROFILE_PLUGIN);
    let enabled = tab::plugin_rows(paths).iter().any(|row| row.id == PROFILE_PLUGIN && row.enabled);
    let unsaved = view.has_unsaved(PROFILE_PLUGIN);
    let status = if unsaved {
        line("Unsaved changes", Tone::Warning)
    } else if !enabled {
        line("CustomProfile is off", Tone::Bad)
    } else if view.saved {
        line("Saved", Tone::Good)
    } else {
        line("On", Tone::Good)
    };
    let mut header = Header {
        title: "Custom Profile".into(),
        subtitle: "Your name, pictures, colours, badges and decorations, as you and other Endcord users see them.".into(),
        status: Some(status),
        buttons: Vec::new(),
        filters: Vec::new(),
    };
    let Some(meta) = meta else {
        header.status = Some(line("CustomProfile isn't installed", Tone::Bad));
        return Page { header, blocks: Vec::new() };
    };
    let save = || Button { label: "Save".into(), action: Action::Save(PROFILE_PLUGIN.into()), primary: true };
    if unsaved {
        header.buttons.push(save());
        header.buttons.push(button("Discard", Action::Discard(PROFILE_PLUGIN.into())));
    }
    for (key, action) in ordered(&meta.actions) {
        if page_of(action) != Some("profile") || action.get("opens").is_some() {
            continue;
        }
        let label = action.get("label").and_then(Value::as_str).filter(|text| !text.is_empty()).map(str::to_owned).unwrap_or_else(|| prettify(key));
        // Only one filled button: Save while there is something to save
        let primary = action.get("primary").and_then(Value::as_bool).unwrap_or(false) && !unsaved;
        let pressed = Action::PluginAction { plugin: PROFILE_PLUGIN.into(), key: key.clone() };
        // A button that works on the profile (Share) saves what was changed first
        let pressed = if action.get("saves").and_then(Value::as_bool) == Some(true) { Action::Draft(Box::new(pressed)) } else { pressed };
        header.buttons.push(Button { label, action: pressed, primary });
    }
    let keys: Vec<String> =
        meta.settings.as_object().into_iter().flatten().filter(|(_, setting)| page_of(setting) == Some("profile")).map(|(key, _)| key.clone()).collect();
    header.buttons.push(button("Reset", Action::Draft(Box::new(Action::Reset { plugin: PROFILE_PLUGIN.into(), keys }))));

    let mut blocks: Vec<Block> = restart_block(catalog, view).into_iter().collect();
    if !enabled {
        let mut off = Section::new("");
        off.switch(Action::Plugin(PROFILE_PLUGIN.into()), "CustomProfile", "Turn it on to show this profile.", false);
        blocks.push(Block::Section(off));
    }
    let mut values = setting_values(paths, PROFILE_PLUGIN, &meta.settings);
    for (plugin, key, value) in &view.unsaved {
        if plugin != PROFILE_PLUGIN {
            continue;
        }
        let Some(setting) = meta.settings.get(key) else { continue };
        let shown = if value.is_null() { setting.get("default").cloned().unwrap_or(Value::Null) } else { value.clone() };
        values.insert(key.clone(), shown);
    }
    let mut sections: Vec<Section> = Vec::new();
    for (index, (key, setting)) in ordered(&meta.settings).into_iter().enumerate() {
        if page_of(setting) != Some("profile") {
            continue;
        }
        let title = setting.get("section").and_then(Value::as_str).unwrap_or_default();
        if sections.last().is_none_or(|section| section.title != title) {
            sections.push(Section::new(title));
        }
        let value = values.get(key).cloned().unwrap_or(Value::Null);
        let item = setting_item(PROFILE_PLUGIN, key, setting, &value, view, u16::try_from(index).ok(), true);
        if let Some(section) = sections.last_mut() {
            section.items.push(item);
        }
    }
    blocks.extend(sections.into_iter().map(Block::Section));
    if unsaved {
        let mut end = Section::new("");
        end.items.push(Item::Warning {
            title: "Unsaved changes".into(),
            text: "Save to show them. They show at once, no restart needed.".into(),
            button: save(),
        });
        blocks.push(Block::Section(end));
    }
    Page { header, blocks }
}

/// Updates: check now, on or off, and how the last check went
fn updater(paths: &Paths, version: &str) -> Page {
    let config = Config::load(paths);
    let check = update::load_check(paths);
    let status = match &check {
        // A check from before this version was installed may still say so: only a newer one is ready to install
        Some(check) if check.available && check.latest.as_deref().is_some_and(|latest| update::is_newer(latest, version)) => {
            line(format!("{} is ready to install", check.latest.clone().unwrap_or_default()), Tone::Brand)
        }
        Some(check) if check.problem.is_some() => line(format!("Check failed {}", ago(check.checked_at)), Tone::Bad),
        Some(check) => line(format!("Up to date · checked {}", ago(check.checked_at)), Tone::Good),
        None => line("Not checked yet", Tone::Muted),
    };
    let header = Header {
        title: "Updater".into(),
        subtitle: format!("{NAME} v{version}"),
        status: Some(status),
        buttons: vec![
            Button { label: "Check for Updates".into(), action: Action::CheckUpdates, primary: true },
            button("What's New", Action::Open(Place::Releases)),
        ],
        filters: Vec::new(),
    };

    let mut updates = Section::new("Settings");
    updates.switch(Action::AutoUpdate, "Update automatically", "", config.auto_update);
    updates.switch(Action::Prereleases, "Include pre-releases", "", config.prerelease_updates);
    if let Some(problem) = check.and_then(|check| check.problem) {
        updates.note(problem);
    }
    if let Some(staged) = update::staged(paths).filter(|staged| update::is_newer(&staged.version, version)) {
        updates.note(format!("v{} installs when Discord restarts.", staged.version));
    }
    Page { header, blocks: vec![Block::Section(updates)] }
}

/// The page for `page`: `overview`, `plugins`, `profile` or `updates`
pub fn build(paths: &Paths, page: &str, catalog: &Catalog, version: &str, view: &View) -> Page {
    match page {
        "plugins" => plugins(paths, catalog, view),
        "updates" => updater(paths, version),
        "profile" => profile(paths, catalog, view),
        _ => endcord(paths, version, view),
    }
}

/// Carries out a switch (`on` is its new state) or a button (`on` is true). Returns what the loader still has to do:
/// open something, relaunch Discord, reload the plugins, check for updates, take keys for the search box, keep the Run
/// entry, move the sidebar group, start the eyedropper, or tell a plugin its settings were saved. A button that changes
/// what the page shows changes `view`; any control but the search box itself stops typing going into the search box,
/// and any but a drop-down's field, its search or a tag closes the open drop-down. An action inside [`Action::Draft`]
/// is held unsaved in `view` instead of written.
pub fn act(paths: &Paths, action: &Action, on: bool, view: &mut View) -> io::Result<Option<Effect>> {
    let (action, draft) = match action {
        Action::Draft(inner) => (inner.as_ref(), true),
        other => (other, false),
    };
    if *action != Action::Search {
        view.searching = false;
    }
    // Typing into a setting ends with any control, and what was typed is kept, as when its field loses focus
    let typing_here = match (action, &view.editing) {
        (Action::Edit { plugin, key, .. }, Some(editing)) => *plugin == editing.plugin && *key == editing.key && editing.part.is_none(),
        (Action::Part { plugin, key, part, .. }, Some(editing)) => *plugin == editing.plugin && *key == editing.key && editing.part == Some(*part),
        _ => false,
    };
    if !typing_here {
        save_draft(paths, view)?;
    }
    if !matches!(action, Action::Dropdown(_) | Action::Tag(_) | Action::Find(_)) {
        view.dropdown = None;
        view.find.clear();
    }
    view.finding = false;
    // The eyedropper waits for a click on Discord, not on a control
    if let Some(state) = view.picker.as_mut() {
        state.dropping = false;
    }
    let config_change = |change: &dyn Fn(&mut Config)| -> io::Result<()> {
        let mut config = Config::load(paths);
        change(&mut config);
        config.save(paths)
    };
    match action {
        Action::Plugin(id) => {
            note_change(view, id, None);
            tab::set_plugin(paths, id, on).map(|()| None)
        }
        Action::Flag { plugin, key } => write(paths, view, plugin, key, Value::Bool(on), draft).map(|()| None),
        Action::Choice { plugin, key, value } if on => {
            write(paths, view, plugin, key, value.clone(), draft)?;
            // A colour picked while its picker is open: the square follows its hue
            if let Some(rgb) = value.as_str().and_then(parse_color)
                && has_hue(rgb)
                && let Some(state) = picker_of(view, plugin, key)
            {
                state.hue = hue_of(rgb);
            }
            Ok(None)
        }
        Action::Picker { plugin, key } if on => {
            let same = view.picker.as_ref().is_some_and(|state| state.plugin == *plugin && state.key == *key);
            view.picker = if same {
                None
            } else {
                let hue = current_color(paths, view, plugin, key).filter(|&rgb| has_hue(rgb)).map_or(0, hue_of);
                let mode = view.picker.as_ref().map(|state| state.mode).unwrap_or_default();
                Some(PickerState { plugin: plugin.clone(), key: key.clone(), hue, mode, draft, dropping: false })
            };
            Ok(None)
        }
        Action::Pick { plugin, key, hue, rgb } if on => {
            write(paths, view, plugin, key, Value::String(format!("#{rgb:06x}")), draft)?;
            if let Some(state) = picker_of(view, plugin, key) {
                state.hue = hue % 360;
            }
            Ok(None)
        }
        Action::Hue { plugin, key, hue } if on => {
            // The colour keeps its saturation and brightness; with none set yet, the hue at its fullest
            let (saturation, value) = current_color(paths, view, plugin, key).map_or((1.0, 1.0), |rgb| {
                let (_, saturation, value) = rgb_to_hsv(rgb);
                (saturation, value)
            });
            write(paths, view, plugin, key, Value::String(format!("#{:06x}", hsv_to_rgb(f32::from(*hue), saturation, value))), draft)?;
            if let Some(state) = picker_of(view, plugin, key) {
                state.hue = hue % 360;
            }
            Ok(None)
        }
        Action::PickerMode if on => {
            if let Some(state) = view.picker.as_mut() {
                state.mode = state.mode.next();
            }
            Ok(None)
        }
        Action::Dropper if on => match view.picker.as_mut() {
            Some(state) => {
                state.dropping = true;
                Ok(Some(Effect::Dropper))
            }
            None => Ok(None),
        },
        Action::AutoUpdate => config_change(&|config| config.auto_update = on).map(|()| None),
        Action::Prereleases => config_change(&|config| config.prerelease_updates = on).map(|()| None),
        Action::StartOnLogin => config_change(&|config| config.start_on_login = on).map(|()| Some(Effect::Login)),
        Action::StartMinimized => config_change(&|config| config.start_minimized = on).map(|()| Some(Effect::Login)),
        Action::DebugLog => config_change(&|config| config.debug_log = on).map(|()| None),
        Action::CrashProbe => config_change(&|config| config.crash_probe = on).map(|()| None),
        Action::Location(location) if on => config_change(&|config| config.settings_location = *location).map(|()| Some(Effect::Location(*location))),
        Action::ClearCache if on => match fs::remove_dir_all(paths.cache()) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(None),
        },
        Action::Open(place) if on => place.target(paths).map(|target| Some(Effect::Open(target))),
        Action::Relaunch { plain } if on => Ok(Some(Effect::Relaunch { plain: *plain })),
        Action::Reload if on => Ok(Some(Effect::Reload)),
        Action::CheckUpdates if on => Ok(Some(Effect::CheckUpdates)),
        Action::Filter(filter) if on => {
            view.filter = *filter;
            Ok(None)
        }
        Action::Settings(plugin) if on => {
            view.settings = plugin.clone();
            view.picker = None;
            Ok(None)
        }
        Action::Search if on => {
            view.searching = true;
            Ok(Some(Effect::Search))
        }
        Action::ClearSearch if on => {
            view.query.clear();
            Ok(None)
        }
        Action::Dropdown(dropdown) if on => {
            view.dropdown = *dropdown;
            view.find.clear();
            Ok(None)
        }
        Action::Find(dropdown) if on => {
            if view.dropdown != Some(*dropdown) {
                view.find.clear();
            }
            view.dropdown = Some(*dropdown);
            view.finding = true;
            Ok(Some(Effect::Search))
        }
        Action::Edit { plugin, key, number, from, min, max } if on => {
            if typing_here {
                return Ok(Some(Effect::Search));
            }
            view.draft = from.clone();
            view.editing = Some(Editing {
                plugin: plugin.clone(),
                key: key.clone(),
                number: *number,
                min: min.clone(),
                max: max.clone(),
                from: from.clone(),
                part: None,
                draft,
            });
            Ok(Some(Effect::Search))
        }
        Action::Part { plugin, key, part, from } if on => {
            if typing_here {
                return Ok(Some(Effect::Search));
            }
            view.draft = from.clone();
            view.editing =
                Some(Editing { plugin: plugin.clone(), key: key.clone(), number: false, min: None, max: None, from: from.clone(), part: Some(*part), draft });
            Ok(Some(Effect::Search))
        }
        Action::PluginAction { plugin, key } if on => {
            // Inside a draft: the button works on the profile, so what was changed is saved first
            if draft && save_unsaved(paths, view, plugin)? {
                return Ok(Some(Effect::Saved { plugin: plugin.clone(), then: Some(key.clone()) }));
            }
            Ok(Some(Effect::PluginAction { plugin: plugin.clone(), key: key.clone() }))
        }
        Action::Page(page) if on => {
            view.settings = None;
            view.picker = None;
            Ok(Some(Effect::Page(page.clone())))
        }
        Action::Reset { plugin, keys } if on => {
            view.picker = None;
            if draft {
                for key in keys {
                    write(paths, view, plugin, key, Value::Null, true)?;
                }
                return Ok(None);
            }
            note_change(view, plugin, None);
            reset_settings(paths, plugin, keys).map(|()| None)
        }
        Action::Save(plugin) if on => Ok(save_unsaved(paths, view, plugin)?.then(|| Effect::Saved { plugin: plugin.clone(), then: None })),
        Action::Discard(plugin) if on => {
            view.unsaved.retain(|(owner, _, _)| owner != plugin);
            view.picker = None;
            view.saved = false;
            Ok(None)
        }
        Action::Tag(tag) if on => {
            match view.tags.iter().position(|picked| picked.eq_ignore_ascii_case(tag)) {
                Some(at) => _ = view.tags.remove(at),
                None => view.tags.push(tag.clone()),
            }
            Ok(None)
        }
        // A draft inside a draft is the same draft
        Action::Draft(inner) => act(paths, &Action::Draft(inner.clone()), on, view),
        // A picked choice stays picked, and a button only acts when pressed
        Action::Choice { .. }
        | Action::Location(_)
        | Action::ClearCache
        | Action::Open(_)
        | Action::Relaunch { .. }
        | Action::Reload
        | Action::CheckUpdates
        | Action::Filter(_)
        | Action::Settings(_)
        | Action::Search
        | Action::ClearSearch
        | Action::Dropdown(_)
        | Action::Tag(_)
        | Action::Edit { .. }
        | Action::PluginAction { .. }
        | Action::Page(_)
        | Action::Reset { .. }
        | Action::Save(_)
        | Action::Discard(_)
        | Action::Picker { .. }
        | Action::Pick { .. }
        | Action::Hue { .. }
        | Action::PickerMode
        | Action::Dropper
        | Action::Part { .. }
        | Action::Find(_) => Ok(None),
    }
}

/// Notes a plugin turned on or off (no key) or a setting written, so the pages can say when a restart is needed
fn note_change(view: &mut View, plugin: &str, key: Option<&str>) {
    let change = (plugin.to_owned(), key.map(str::to_owned));
    if !view.changed.contains(&change) {
        view.changed.push(change);
    }
}

/// Writes a setting, or with `draft` holds it unsaved (null: back to its default)
fn write(paths: &Paths, view: &mut View, plugin: &str, key: &str, value: Value, draft: bool) -> io::Result<()> {
    if draft {
        match view.unsaved.iter_mut().find(|(owner, name, _)| owner == plugin && name == key) {
            Some(entry) => entry.2 = value,
            None => view.unsaved.push((plugin.to_owned(), key.to_owned(), value)),
        }
        view.saved = false;
        return Ok(());
    }
    set_setting(paths, plugin, key, value)?;
    note_change(view, plugin, Some(key));
    Ok(())
}

/// Writes a plugin's unsaved changes into its settings file at once (a null one leaves the setting out, back to its
/// default). Returns whether there were any.
fn save_unsaved(paths: &Paths, view: &mut View, plugin: &str) -> io::Result<bool> {
    let changes: Vec<(String, Value)> =
        view.unsaved.iter().filter(|(owner, _, _)| owner == plugin).map(|(_, key, value)| (key.clone(), value.clone())).collect();
    if changes.is_empty() {
        return Ok(false);
    }
    if !valid_plugin_id(plugin) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a plugin id"));
    }
    let mut saved = saved_settings(paths, plugin);
    for (key, value) in &changes {
        if value.is_null() {
            saved.remove(key);
        } else {
            saved.insert(key.clone(), value.clone());
        }
    }
    write_settings(paths, plugin, saved)?;
    view.unsaved.retain(|(owner, _, _)| owner != plugin);
    for (key, _) in &changes {
        note_change(view, plugin, Some(key));
    }
    view.saved = true;
    view.picker = None;
    Ok(true)
}

/// The colour a setting holds now: its unsaved value when it has one, else what is saved
fn current_color(paths: &Paths, view: &View, plugin: &str, key: &str) -> Option<u32> {
    match view.unsaved_value(plugin, key) {
        Some(value) => value.as_str().and_then(parse_color),
        None => saved_settings(paths, plugin).get(key).and_then(Value::as_str).and_then(parse_color),
    }
}

/// The open picker, when it is this setting's
fn picker_of<'v>(view: &'v mut View, plugin: &str, key: &str) -> Option<&'v mut PickerState> {
    view.picker.as_mut().filter(|state| state.plugin == plugin && state.key == key)
}

/// A colour's hue in whole degrees, 0 to 359
fn hue_of(rgb: u32) -> u16 {
    (rgb_to_hsv(rgb).0.round() as u16) % 360
}

/// The colour with one number typed into its picker; None when what was typed isn't a number (or a colour, for hex).
/// `hue` stands in for the colour's own hue when it has none (a grey).
fn typed_part(current: Option<u32>, hue: f32, part: Part, text: &str) -> Option<u32> {
    let text = text.trim();
    if part == Part::Hex {
        return parse_typed_color(text);
    }
    let number = typed_number(text)?;
    let byte = |shift: u32| {
        let rgb = current.unwrap_or(0);
        (rgb & !(0xff << shift)) | ((number.round().clamp(0.0, 255.0) as u32) << shift)
    };
    let (own_hue, saturation, lightness) = current.map(rgb_to_hsl).unwrap_or((hue, 1.0, 0.5));
    let hue = if current.is_some_and(has_hue) { own_hue } else { hue };
    let percent = number.clamp(0.0, 100.0) / 100.0;
    Some(match part {
        Part::Red => byte(16),
        Part::Green => byte(8),
        Part::Blue => byte(0),
        Part::Hue => hsl_to_rgb(number.clamp(0.0, 360.0), saturation, lightness),
        Part::Saturation => hsl_to_rgb(hue, percent, lightness),
        Part::Lightness => hsl_to_rgb(hue, saturation, percent),
        Part::Hex => unreachable!("handled above"),
    })
}

/// A number typed into a colour's picker: a `%` or `°` after it is fine
fn typed_number(text: &str) -> Option<f32> {
    text.trim().trim_end_matches(['%', '°']).trim().parse::<f32>().ok().filter(|number| number.is_finite())
}

/// Puts `keys` of `plugin` back to their defaults, by leaving them out of its settings file
fn reset_settings(paths: &Paths, plugin: &str, keys: &[String]) -> io::Result<()> {
    if !valid_plugin_id(plugin) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a plugin id"));
    }
    let mut saved = saved_settings(paths, plugin);
    for key in keys {
        saved.remove(key);
    }
    write_settings(paths, plugin, saved)
}

/// What a key typed into the search box or a setting does to what it holds
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Backspace,
    /// Ctrl+Backspace: the last word
    DeleteWord,
    /// Enter, Tab or a click elsewhere: typing stops; a setting keeps what was typed
    Done,
    /// Escape: typing stops; a setting keeps what it had, a drop-down's search closes the drop-down
    Cancel,
}

/// The longest query the search box holds
pub const MAX_QUERY: usize = 64;
/// The longest text a setting takes from the keyboard
pub const MAX_DRAFT: usize = 2000;

/// Applies a key to what takes keys: the setting being typed into, else an open drop-down's search, else the search
/// box. A setting's text is saved when typing ends with Done. Returns whether anything changed.
pub fn type_key(paths: &Paths, view: &mut View, key: Key) -> bool {
    let editing = view.editing.is_some();
    let finding = !editing && view.finding;
    let (text, most) = if editing {
        (&mut view.draft, MAX_DRAFT)
    } else if finding {
        (&mut view.find, MAX_QUERY)
    } else {
        (&mut view.query, MAX_QUERY)
    };
    match key {
        Key::Char(c) if !c.is_control() && text.chars().count() < most => text.push(c),
        Key::Char(_) => return false,
        Key::Backspace => return text.pop().is_some(),
        Key::DeleteWord => {
            // Up to the last space, which may be more than one byte (a no-break or an ideographic space)
            let kept = text.trim_end().char_indices().rev().find(|(_, c)| c.is_whitespace()).map_or(0, |(at, c)| at + c.len_utf8());
            if kept == text.len() {
                return false;
            }
            text.truncate(kept);
        }
        Key::Done if editing => _ = save_draft(paths, view),
        Key::Cancel if editing => {
            view.editing = None;
            view.draft.clear();
        }
        Key::Done if finding => view.finding = false,
        Key::Cancel if finding => {
            view.finding = false;
            view.dropdown = None;
            view.find.clear();
        }
        Key::Done | Key::Cancel => view.searching = false,
    }
    true
}

/// Writes what was typed into the setting being typed into, if it is a value the setting takes (a number setting needs
/// a number, a colour's number a number), and stops typing into it. Held unsaved when its page saves with a button.
pub fn save_draft(paths: &Paths, view: &mut View) -> io::Result<()> {
    let Some(editing) = view.editing.take() else { return Ok(()) };
    let draft = std::mem::take(&mut view.draft);
    // Clicked and left as it was: nothing changes (a colour's rounded numbers would otherwise move it a little)
    if draft == editing.from {
        return Ok(());
    }
    let value = match editing.part {
        Some(part) => {
            let current = current_color(paths, view, &editing.plugin, &editing.key);
            let hue = view.picker.as_ref().filter(|state| state.plugin == editing.plugin && state.key == editing.key).map_or(0.0, |state| f32::from(state.hue));
            let Some(rgb) = typed_part(current, hue, part, &draft) else { return Ok(()) };
            if let Some(state) = picker_of(view, &editing.plugin, &editing.key) {
                if part == Part::Hue
                    && let Some(typed) = typed_number(&draft)
                {
                    state.hue = (typed.clamp(0.0, 360.0).round() as u16) % 360;
                } else if has_hue(rgb) {
                    state.hue = hue_of(rgb);
                }
            }
            Value::String(format!("#{rgb:06x}"))
        }
        None if editing.number => {
            let Some(mut number) = draft.trim().parse::<f64>().ok().filter(|number| number.is_finite()) else { return Ok(()) };
            // Past its limits, the nearest one: the plugin would refuse it, and the value it had would be lost
            if let Some(min) = editing.min.as_ref().and_then(serde_json::Number::as_f64) {
                number = number.max(min);
            }
            if let Some(max) = editing.max.as_ref().and_then(serde_json::Number::as_f64) {
                number = number.min(max);
            }
            match serde_json::Number::from_f64(number) {
                Some(number) => Value::Number(number),
                None => return Ok(()),
            }
        }
        None => Value::String(draft),
    };
    write(paths, view, &editing.plugin, &editing.key, value, editing.draft)
}

/// The colour under the eyedropper: it goes into the open picker's setting (held unsaved when its page saves with a
/// button), and the eyedropper is done. Returns whether there was a picker waiting for it.
pub fn dropped(paths: &Paths, view: &mut View, rgb: u32) -> io::Result<bool> {
    let Some(state) = view.picker.as_mut().filter(|state| state.dropping) else { return Ok(false) };
    state.dropping = false;
    if has_hue(rgb) {
        state.hue = hue_of(rgb);
    }
    let (plugin, key, draft) = (state.plugin.clone(), state.key.clone(), state.draft);
    write(paths, view, &plugin, &key, Value::String(format!("#{rgb:06x}")), draft)?;
    Ok(true)
}

/// The eyedropper was put away (Escape) without a colour
pub fn stop_dropping(view: &mut View) {
    if let Some(state) = view.picker.as_mut() {
        state.dropping = false;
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

    fn silent_typing() -> Catalog {
        let mut catalog = Catalog::new();
        catalog.insert(
            "silent-typing".into(),
            PluginMeta {
                name: "Silent Typing".into(),
                description: "Nobody shows as typing".into(),
                tags: vec!["popular".into()],
                settings: json!({
                    "where": { "type": "select", "default": "everywhere", "description": "Where to hide it",
                               "options": [{ "label": "Everywhere", "value": "everywhere" }, { "label": "Only in DMs", "value": "dms" }] },
                    "self": { "type": "boolean", "default": false, "description": "Hide your own too" },
                    "delay": { "type": "number", "default": 5, "min": 0, "max": 60, "description": "Seconds to wait" },
                    "note": { "type": "string", "default": "", "description": "A note" }
                }),
                actions: json!({ "share": { "label": "Copy", "description": "Copy what to share" } }),
                restart: false,
            },
        );
        catalog
    }

    fn grid(page: &Page) -> &Grid {
        page.blocks.iter().find_map(|block| if let Block::Grid(grid) = block { Some(grid) } else { None }).expect("a grid of plugins")
    }

    #[test]
    fn the_plugins_page_is_a_grid_of_cards_popular_first_and_stays_in_order() {
        let paths = scratch("plugins");
        let catalog = silent_typing();
        let mut view = View::default();
        let page = build(&paths, "plugins", &catalog, "0.1.0", &view);
        assert!(page.header.buttons.is_empty() && page.header.subtitle.is_empty(), "the counts say it all");
        let cards = &grid(&page).cards;
        assert_eq!((grid(&page).columns, cards.len()), (2, BUILTIN.len()));
        let Card::Plugin { action, name, on, tags, settings, .. } = &cards[0] else { panic!() };
        assert_eq!((action, name.as_str(), *on), (&Action::Plugin("silent-typing".into()), "Silent Typing", false), "popular plugins come first");
        assert_eq!(tags, &vec![line("POPULAR", Tone::Brand)]);
        assert_eq!(settings, &Some(Action::Settings(Some("silent-typing".into()))), "a plugin with settings has a gear");
        assert!(page.switches().iter().any(|(_, label, _, _)| *label == "Message Logger"), "unnamed plugins get a name from their id");
        let counts: Vec<&str> = page.header.filters.iter().map(|count| count.label.as_str()).collect();
        assert_eq!(counts, ["Enabled 0".to_owned(), format!("Disabled {}", BUILTIN.len()), format!("Total {}", BUILTIN.len())]);
        assert!(page.header.filters.iter().all(|count| !count.primary), "no count is picked while every plugin shows");
        assert!(matches!(page.control(0), Some(Control::Button(Action::Filter(Filter::Enabled)))), "the counts come first");
        assert!(matches!(page.control(3), Some(Control::Button(Action::Search))), "then the search box, outside the header");
        assert!(matches!(page.control(4), Some(Control::Toggle(Dropdown { id: DropdownId::Show, .. }))), "then the drop-downs");
        assert!(matches!(page.control(5), Some(Control::Toggle(Dropdown { id: DropdownId::Tags, .. }))));
        assert!(matches!(page.control(6), Some(Control::Button(Action::Settings(Some(_))))), "then a card's gear, left of its switch");
        assert!(matches!(page.control(7), Some(Control::Switch(Action::Plugin(_)))));
        let show = page.dropdown(DropdownId::Show).unwrap();
        assert_eq!((show.text.as_str(), show.placeholder, show.open), ("Show All", false, false));
        let tags = page.dropdown(DropdownId::Tags).unwrap();
        assert_eq!((tags.text.as_str(), tags.placeholder), ("Filter by Tags", true));
        assert!(tags.options.iter().all(|tag| !MARKS.contains(&tag.label.to_lowercase().as_str())), "popular and new aren't filter tags");
        let order = |page: &Page| -> Vec<String> {
            grid(page).cards.iter().filter_map(|card| if let Card::Plugin { name, .. } = card { Some(name.clone()) } else { None }).collect()
        };
        let before = order(&page);

        let last = grid(&page).cards.iter().rev().find_map(|card| if let Card::Plugin { action, .. } = card { Some(action.clone()) } else { None }).unwrap();
        act(&paths, &last, true, &mut view).unwrap();
        assert_eq!(order(&build(&paths, "plugins", &catalog, "0.1.0", &view)), before, "turning a plugin on doesn't move it");
        act(&paths, &last, false, &mut view).unwrap();

        act(&paths, action, true, &mut view).unwrap();
        act(&paths, &Action::Filter(Filter::Enabled), true, &mut view).unwrap();
        let page = build(&paths, "plugins", &catalog, "0.1.0", &view);
        assert_eq!(grid(&page).cards.len(), 1);
        assert!(matches!(&grid(&page).cards[0], Card::Plugin { on: true, .. }));
        assert!(page.header.filters[0].primary, "Enabled is the count in use");
        assert_eq!(page.dropdown(DropdownId::Show).unwrap().text, "Show Enabled", "the drop-down follows the count");
        assert_eq!(page.header.filters[0].action, Action::Filter(Filter::All), "picked again, it shows every plugin");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn the_drop_downs_open_pick_and_close() {
        let paths = scratch("dropdowns");
        let catalog = silent_typing();
        let mut view = View::default();
        let page = build(&paths, "plugins", &catalog, "0.1.0", &view);
        let show = page.dropdown(DropdownId::Show).unwrap();
        assert_eq!(show.toggle(), Action::Dropdown(Some(DropdownId::Show)));
        act(&paths, &show.toggle(), true, &mut view).unwrap();
        let page = build(&paths, "plugins", &catalog, "0.1.0", &view);
        let show = page.dropdown(DropdownId::Show).unwrap();
        assert!(show.open && show.toggle() == Action::Dropdown(None), "open, its field closes it");
        let labels: Vec<&str> = show.options.iter().map(|option| option.label.as_str()).collect();
        assert_eq!(labels, ["Show All", "Show Enabled", "Show Disabled", "Show New"], "UserPlugins only when there are some");
        assert!(matches!(page.control(6), Some(Control::Button(Action::Filter(Filter::All)))), "its choices follow both fields");
        act(&paths, &Action::Filter(Filter::Disabled), true, &mut view).unwrap();
        assert_eq!((view.filter, view.dropdown), (Filter::Disabled, None), "a pick closes it");

        act(&paths, &Action::Dropdown(Some(DropdownId::Tags)), true, &mut view).unwrap();
        let page = build(&paths, "plugins", &catalog, "0.1.0", &view);
        let tags: Vec<&str> = page.dropdown(DropdownId::Tags).unwrap().options.iter().map(|option| option.label.as_str()).collect();
        assert!(tags.is_empty(), "the stand-in catalog only has marks: {tags:?}");
        act(&paths, &Action::Tag("Privacy".into()), true, &mut view).unwrap();
        assert_eq!((view.tags.clone(), view.dropdown), (vec!["Privacy".to_owned()], Some(DropdownId::Tags)), "a tag keeps the list open");
        let page = build(&paths, "plugins", &catalog, "0.1.0", &view);
        let tags = page.dropdown(DropdownId::Tags).unwrap();
        assert_eq!((tags.text.as_str(), tags.placeholder), ("Privacy", false));
        assert!(tags.options.iter().any(|option| option.label == "Privacy" && option.primary), "a picked tag stays listed to unpick");
        assert!(page.notes().any(|note| note == "Nothing here."), "no plugin is tagged Privacy");
        act(&paths, &Action::Tag("privacy".into()), true, &mut view).unwrap();
        assert!(view.tags.is_empty(), "picked again, it goes");
        act(&paths, &Action::Search, true, &mut view).unwrap();
        assert_eq!(view.dropdown, None, "anything else closes it");

        act(&paths, &Action::Dropdown(Some(DropdownId::Location)), true, &mut view).unwrap();
        let page = build(&paths, "overview", &catalog, "0.1.0", &view);
        let location = page.dropdown(DropdownId::Location).unwrap();
        assert!(location.open && location.options.len() == SettingsLocation::ALL.len());
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn a_plugins_settings_open_over_the_cards_in_its_row() {
        let paths = scratch("options");
        let catalog = silent_typing();
        let mut view = View::default();
        act(&paths, &Action::Settings(Some("silent-typing".into())), true, &mut view).unwrap();
        let page = build(&paths, "plugins", &catalog, "0.1.0", &view);
        let grid = grid(&page);
        let popup = grid.popup.as_ref().expect("the settings are open");
        assert_eq!((popup.card, popup.title.as_str(), popup.description.as_str()), (0, "Silent Typing", "Nobody shows as typing"));
        assert_eq!(popup.close, Action::Settings(None));
        assert_eq!(grid.cards.len(), BUILTIN.len(), "the cards stay behind it");
        let Card::Plugin { settings, .. } = &grid.cards[0] else { panic!() };
        assert_eq!(settings, &Some(Action::Settings(None)), "the open plugin's gear closes it again");
        let rows = grid.rows();
        assert!(rows[0].1.is_some() && rows[1..].iter().all(|(_, popup)| popup.is_none()), "drawn in its card's row");
        assert!(matches!(page.control(8), Some(Control::Switch(Action::Plugin(_)))), "after the row's second card");
        assert!(matches!(page.control(9), Some(Control::Button(Action::Settings(None)))), "comes the popup's close button");

        let switches = page.switches();
        let flag = switches.iter().find(|(action, ..)| matches!(action, Action::Flag { key, .. } if key == "self")).unwrap();
        assert_eq!((flag.1, flag.3), ("Hide your own too", false));
        assert!(!switches.iter().any(|(action, ..)| matches!(action, Action::Choice { .. })), "a pick-one setting is a row of buttons");
        let choices = page.choices();
        let picked: Vec<&str> = choices.iter().filter(|(_, _, picked)| *picked).map(|(_, label, _)| *label).collect();
        assert_eq!(picked, vec!["Everywhere"], "the default is picked");
        assert_eq!(choices.len(), 2);
        let texts: Vec<(&str, &str, bool)> = popup
            .items
            .iter()
            .filter_map(|item| if let Item::Text { label, text, placeholder, .. } = item { Some((label.as_str(), text.as_str(), *placeholder)) } else { None })
            .collect();
        assert_eq!(texts, [("Seconds to wait", "5", false), ("A note", "Not set", true)], "text and number options are fields");
        assert!(
            popup.items.iter().any(|item| matches!(item, Item::Button { label, button, .. } if label == "Copy what to share" && button.action == Action::PluginAction { plugin: "silent-typing".into(), key: "share".into() })),
            "the plugin's own buttons come last"
        );

        act(&paths, flag.0, true, &mut view).unwrap();
        let dms = choices.iter().find(|(_, label, _)| *label == "Only in DMs").unwrap().0;
        act(&paths, dms, true, &mut view).unwrap();
        act(&paths, dms, false, &mut view).unwrap();
        let values = setting_values(&paths, "silent-typing", &catalog["silent-typing"].settings);
        assert_eq!(values["self"], json!(true));
        assert_eq!(values["where"], json!("dms"), "a choice pressed with `on` false changes nothing");
        assert_eq!(values["delay"], json!(5));

        fs::write(paths.settings("silent-typing"), br#"{"delay":500,"where":"nowhere","self":true}"#).unwrap();
        let values = setting_values(&paths, "silent-typing", &catalog["silent-typing"].settings);
        assert_eq!((values["delay"].clone(), values["where"].clone()), (json!(5), json!("everywhere")), "values the plugin wouldn't take read as the default");
        assert!(set_setting(&paths, "../x", "a", json!(1)).is_err());

        // Typing into the fields: a number is saved as one, Escape keeps what was there, another control keeps the text
        let delay =
            Action::Edit { plugin: "silent-typing".into(), key: "delay".into(), number: true, from: "5".into(), min: Some(0.into()), max: Some(60.into()) };
        assert_eq!(act(&paths, &delay, true, &mut view).unwrap(), Some(Effect::Search));
        assert!(view.takes_keys() && view.draft == "5");
        type_key(&paths, &mut view, Key::Backspace);
        for c in "12".chars() {
            type_key(&paths, &mut view, Key::Char(c));
        }
        let page = build(&paths, "plugins", &catalog, "0.1.0", &view);
        assert!(
            page.blocks.iter().any(|block| matches!(block, Block::Grid(Grid { popup: Some(popup), .. })
            if popup.items.iter().any(|item| matches!(item, Item::Text { text, active: true, .. } if text == "12")))),
            "the field shows what is typed"
        );
        type_key(&paths, &mut view, Key::Done);
        assert!(!view.takes_keys());
        assert_eq!(setting_values(&paths, "silent-typing", &catalog["silent-typing"].settings)["delay"], json!(12.0));
        let note = Action::Edit { plugin: "silent-typing".into(), key: "note".into(), number: false, from: String::new(), min: None, max: None };
        act(&paths, &note, true, &mut view).unwrap();
        type_key(&paths, &mut view, Key::Char('x'));
        type_key(&paths, &mut view, Key::Cancel);
        assert_eq!(setting_values(&paths, "silent-typing", &catalog["silent-typing"].settings)["note"], json!(""), "Escape keeps it as it was");
        act(&paths, &note, true, &mut view).unwrap();
        for c in "hey".chars() {
            type_key(&paths, &mut view, Key::Char(c));
        }
        act(&paths, &Action::Filter(Filter::All), true, &mut view).unwrap();
        assert_eq!(setting_values(&paths, "silent-typing", &catalog["silent-typing"].settings)["note"], json!("hey"), "another control keeps the text");
        assert_eq!(
            act(&paths, &Action::PluginAction { plugin: "silent-typing".into(), key: "share".into() }, true, &mut view).unwrap(),
            Some(Effect::PluginAction { plugin: "silent-typing".into(), key: "share".into() })
        );

        act(&paths, &Action::Settings(None), true, &mut view).unwrap();
        assert!(build(&paths, "plugins", &catalog, "0.1.0", &view).blocks.iter().all(|block| !matches!(block, Block::Grid(Grid { popup: Some(_), .. }))));
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn the_updater_page_checks_and_sets_the_update_options() {
        let paths = scratch("updates");
        let page = build(&paths, "updates", &Catalog::new(), "0.1.0", &View::default());
        assert_eq!(page.header.subtitle, format!("{NAME} v0.1.0"));
        assert_eq!(page.header.status, Some(line("Not checked yet", Tone::Muted)));
        assert_eq!(page.header.buttons[0].action, Action::CheckUpdates);
        let auto = page.switches().into_iter().find(|(action, ..)| **action == Action::AutoUpdate).unwrap();
        assert!(auto.3, "updates are on by default");
        let mut view = View::default();
        assert_eq!(act(&paths, &Action::CheckUpdates, true, &mut view).unwrap(), Some(Effect::CheckUpdates));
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
    fn the_endcord_page_is_about_endcord() {
        let paths = scratch("overview");
        let page = build(&paths, "overview", &silent_typing(), "0.1.0", &View::default());
        assert_eq!((page.header.title.as_str(), page.header.subtitle.as_str()), (NAME, "v0.1.0"));
        assert_eq!(page.header.status, None, "nothing to say while all is well");
        let titles: Vec<&str> =
            page.blocks.iter().filter_map(|block| if let Block::Section(section) = block { Some(section.title.as_str()) } else { None }).collect();
        assert_eq!(titles, ["General", "Developer", "Troubleshooting", "About"]);
        let actions: Vec<&Action> = page.buttons().into_iter().map(|button| &button.action).collect();
        for wanted in [
            Action::Reload,
            Action::Relaunch { plain: false },
            Action::Relaunch { plain: true },
            Action::Open(Place::Log),
            Action::Open(Place::Home),
            Action::Open(Place::Server),
            Action::ClearCache,
        ] {
            assert!(actions.contains(&&wanted), "{wanted:?}");
        }
        assert_eq!(Place::Server.target(&paths).unwrap(), "https://discord.gg/endcord", "the official Endcord server");
        let Some(Item::Dropdown { label, dropdown, .. }) = page.section("General").unwrap().items.iter().find(|item| matches!(item, Item::Dropdown { .. }))
        else {
            panic!("the place is a drop-down")
        };
        assert_eq!(label, "Where to put the Endcord settings section");
        assert_eq!((dropdown.text.as_str(), dropdown.open), ("Above the Nitro section", false), "the group sits above Nitro until moved");
        assert!(dropdown.options.iter().any(|option| option.action == Action::Location(SettingsLocation::Top)));

        let mut view = View::default();
        assert_eq!(act(&paths, &Action::StartOnLogin, true, &mut view).unwrap(), Some(Effect::Login));
        assert_eq!(act(&paths, &Action::Location(SettingsLocation::Top), true, &mut view).unwrap(), Some(Effect::Location(SettingsLocation::Top)));
        act(&paths, &Action::DebugLog, true, &mut view).unwrap();
        let config = Config::load(&paths);
        assert!(config.start_on_login && config.debug_log && !config.start_minimized);
        assert_eq!(config.settings_location, SettingsLocation::Top);
        let page = build(&paths, "overview", &silent_typing(), "0.1.0", &view);
        assert!(page.switches().iter().any(|(action, _, _, on)| **action == Action::StartOnLogin && *on));

        fs::create_dir_all(paths.cache()).unwrap();
        fs::write(paths.cache().join("x.json"), b"{}").unwrap();
        act(&paths, &Action::ClearCache, true, &mut view).unwrap();
        assert!(!paths.cache().exists());
        act(&paths, &Action::ClearCache, true, &mut view).expect("clearing nothing is fine");

        let status = Status { state: "refused".into(), problem: Some("unknown build".into()), ..Status::default() };
        status.save(&paths).unwrap();
        let page = build(&paths, "overview", &silent_typing(), "0.1.0", &View::default());
        assert_eq!(page.header.status, Some(line("unknown build", Tone::Bad)));
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn buttons_act_only_when_pressed_and_write_no_config() {
        let paths = scratch("buttons");
        let mut view = View::default();
        for name in ["overview", "plugins", "updates"] {
            let built = build(&paths, name, &Catalog::new(), "0.1.0", &view);
            assert!(!built.header.title.is_empty() && !built.blocks.is_empty(), "{name}");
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
        page.truncate_controls(10);
        assert_eq!(page.controls().len(), 10, "the three counts, the search box, two drop-downs, then two cards");
        assert_eq!(page.blocks.len(), 2);
        page.truncate_controls(4);
        assert_eq!(page.controls().len(), 4);
        assert!(page.search().is_some() && page.dropdowns().is_empty(), "drop-downs that don't fit go");
        assert_eq!(page.blocks.len(), 1, "an emptied grid goes");
        page.truncate_controls(3);
        assert!(page.search().is_none() && page.blocks.is_empty(), "so does a search box");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn the_search_box_narrows_the_plugins() {
        let paths = scratch("search");
        let catalog = silent_typing();
        let mut view = View::default();
        assert_eq!(act(&paths, &Action::Search, true, &mut view).unwrap(), Some(Effect::Search));
        assert!(view.searching);
        for c in "rN".chars() {
            assert!(type_key(&paths, &mut view, Key::Char(c)));
        }
        let page = build(&paths, "plugins", &catalog, "0.1.0", &view);
        let search = page.search().unwrap();
        assert!(search.active && search.clear && search.query == "rN");
        assert_eq!(search.placeholder, "Search plugins and their settings...");
        assert_eq!(grid(&page).cards.len(), 1, "\"rn\" is Relationship Notifier's initials");
        assert!(matches!(page.control(4), Some(Control::Button(Action::ClearSearch))), "the cross follows the box");

        type_key(&paths, &mut view, Key::DeleteWord);
        for c in "own too".chars() {
            type_key(&paths, &mut view, Key::Char(c));
        }
        assert_eq!(grid(&build(&paths, "plugins", &catalog, "0.1.0", &view)).cards.len(), 1, "a setting's description matches");
        type_key(&paths, &mut view, Key::Char('\u{7}'));
        assert_eq!(view.query, "own too", "control characters aren't typed");

        view.query = "nothing like this".into();
        let page = build(&paths, "plugins", &catalog, "0.1.0", &view);
        assert!(page.notes().any(|note| note.contains("nothing like this")));

        act(&paths, &Action::ClearSearch, true, &mut view).unwrap();
        assert!(view.query.is_empty() && !view.searching, "the cross empties it, and typing stops");
        act(&paths, &Action::Search, true, &mut view).unwrap();
        act(&paths, &Action::Filter(Filter::All), true, &mut view).unwrap();
        assert!(!view.searching, "any other control stops typing into the box");
        assert!(type_key(&paths, &mut view, Key::Char('x')) && type_key(&paths, &mut view, Key::Backspace) && !type_key(&paths, &mut view, Key::Backspace));
        _ = fs::remove_dir_all(&paths.root);
    }

    fn profile_catalog() -> Catalog {
        let mut catalog = silent_typing();
        let decorations: Vec<Value> = std::iter::once(json!({ "label": "None", "value": "" }))
            .chain((1..=60).map(|index| json!({ "label": format!("Deco {index}"), "value": format!("{}", 1000 + index) })))
            .collect();
        catalog.insert(
            PROFILE_PLUGIN.into(),
            PluginMeta {
                name: "CustomProfile".into(),
                description: "Your profile".into(),
                tags: vec!["popular".into()],
                settings: json!({
                    "showOthers": { "type": "boolean", "default": true, "description": "Show others' profiles" },
                    "username": { "type": "string", "default": "", "description": "Username", "page": "profile", "section": "Profile", "order": 0 },
                    "accent": { "type": "color", "default": "", "description": "Color 1", "page": "profile", "section": "Colors", "order": 1 },
                    "staff": { "type": "boolean", "default": false, "description": "Discord Staff", "page": "profile", "section": "Badges", "order": 2, "icon": "StaffBadge" },
                    "level": { "type": "select", "default": -1, "description": "Nitro", "page": "profile", "section": "Badges", "order": 3,
                               "options": [{ "label": "None", "value": -1 }, { "label": "A", "value": 0 }, { "label": "B", "value": 1 }, { "label": "C", "value": 2 }, { "label": "D", "value": 3 }] },
                    "decoration": { "type": "select", "default": "", "description": "Avatar decoration", "page": "profile", "section": "Collectibles", "order": 4,
                                    "noun": "decorations", "options": decorations }
                }),
                actions: json!({
                    "open": { "label": "Open Custom Profile", "opens": "profile", "page": "profile", "alsoInSettings": true },
                    "share": { "label": "Share", "page": "profile", "primary": true, "saves": true, "order": 1 },
                    "join": { "label": "Join", "page": "profile", "order": 2 }
                }),
                restart: true,
            },
        );
        catalog
    }

    fn color_item(page: &Page) -> (Option<u32>, Option<Picker>, Action, Option<Action>) {
        let Item::Color { value, picker, open, clear, .. } = &page.section("Colors").expect("the colours").items[0] else { panic!("a colour field") };
        (*value, picker.as_deref().cloned(), open.clone(), clear.clone())
    }

    fn saved(paths: &Paths, catalog: &Catalog) -> Map<String, Value> {
        setting_values(paths, PROFILE_PLUGIN, &catalog[PROFILE_PLUGIN].settings)
    }

    #[test]
    fn the_custom_profile_page_edits_the_profile_in_sections() {
        let paths = scratch("profile");
        let catalog = profile_catalog();
        let view = View::default();
        let page = build(&paths, "profile", &catalog, "0.1.0", &view);
        assert_eq!(page.header.title, "Custom Profile");
        assert_eq!(page.header.status, Some(line("CustomProfile is off", Tone::Bad)));
        let labels: Vec<&str> = page.header.buttons.iter().map(|button| button.label.as_str()).collect();
        assert_eq!(labels, ["Share", "Join", "Reset"], "its buttons for the page, the one that opens it left out; no Save with nothing to save");
        assert!(page.header.buttons[0].primary);
        assert!(page.switches().iter().any(|(action, ..)| **action == Action::Plugin(PROFILE_PLUGIN.into())), "off, a switch turns it on");
        let titles: Vec<&str> =
            page.blocks.iter().filter_map(|block| if let Block::Section(section) = block { Some(section.title.as_str()) } else { None }).collect();
        assert_eq!(titles, ["", "Profile", "Colors", "Badges", "Collectibles"], "in the order the plugin declared, not by key");
        assert!(
            page.switches().iter().all(|(action, ..)| !matches!(action, Action::Flag { key, .. } if key == "showOthers")),
            "the plugin's own settings stay in its panel"
        );
        let badges = page.section("Badges").unwrap();
        assert!(
            matches!(&badges.items[0], Item::Switch { icon: Some(icon), action: Action::Draft(_), .. } if icon == "StaffBadge"),
            "a badge with its icon, held unsaved"
        );
        assert!(
            matches!(&badges.items[1], Item::Dropdown { dropdown: Dropdown { id: DropdownId::Setting(_), searchable: false, .. }, .. }),
            "many choices are a drop-down"
        );
        let (value, picker, _, clear) = color_item(&page);
        assert_eq!((value, picker.is_none(), clear.is_none()), (None, true, true), "unset, the picker closed");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn changes_on_the_profile_page_wait_for_save() {
        let paths = scratch("profile-save");
        let catalog = profile_catalog();
        let mut view = View::default();
        let page = build(&paths, "profile", &catalog, "0.1.0", &view);
        let staff = page.section("Badges").unwrap().items[0].clone();
        let Item::Switch { action: staff, .. } = staff else { panic!() };
        assert_eq!(act(&paths, &staff, true, &mut view).unwrap(), None);
        assert_eq!(saved(&paths, &catalog)["staff"], json!(false), "nothing is written yet");
        let page = build(&paths, "profile", &catalog, "0.1.0", &view);
        assert_eq!(page.header.status, Some(line("Unsaved changes", Tone::Warning)));
        let labels: Vec<&str> = page.header.buttons.iter().map(|button| button.label.as_str()).collect();
        assert_eq!(labels, ["Save", "Discard", "Share", "Join", "Reset"]);
        assert!(page.header.buttons[0].primary && !page.header.buttons[2].primary, "Save is the one filled button");
        assert!(page.switches().iter().any(|(action, _, _, on)| **action == staff && *on), "the page shows the change");
        let Some(Block::Section(end)) = page.blocks.last() else { panic!() };
        assert!(matches!(&end.items[0], Item::Warning { button, .. } if button.action == Action::Save(PROFILE_PLUGIN.into())), "a Save card ends the page");

        // Discard forgets it
        act(&paths, &Action::Discard(PROFILE_PLUGIN.into()), true, &mut view).unwrap();
        assert!(!view.has_unsaved(PROFILE_PLUGIN));
        assert!(build(&paths, "profile", &catalog, "0.1.0", &view).switches().iter().any(|(action, _, _, on)| **action == staff && !*on));

        // Save writes everything at once, and asks no restart
        act(&paths, &staff, true, &mut view).unwrap();
        let name = Action::Draft(Box::new(Action::Edit {
            plugin: PROFILE_PLUGIN.into(),
            key: "username".into(),
            number: false,
            from: String::new(),
            min: None,
            max: None,
        }));
        act(&paths, &name, true, &mut view).unwrap();
        for c in "panda".chars() {
            type_key(&paths, &mut view, Key::Char(c));
        }
        assert_eq!(
            act(&paths, &Action::Save(PROFILE_PLUGIN.into()), true, &mut view).unwrap(),
            Some(Effect::Saved { plugin: PROFILE_PLUGIN.into(), then: None }),
            "what was being typed is saved with the rest"
        );
        let values = saved(&paths, &catalog);
        assert_eq!((values["staff"].clone(), values["username"].clone()), (json!(true), json!("panda")));
        let page = build(&paths, "profile", &catalog, "0.1.0", &view);
        assert_eq!(page.header.status, Some(line("CustomProfile is off", Tone::Bad)), "off says so even after a save");
        assert!(
            page.blocks.iter().all(|block| !matches!(block, Block::Section(section) if section.items.iter().any(|item| matches!(item, Item::Warning { .. })))),
            "no restart card and no save card"
        );
        assert_eq!(act(&paths, &Action::Save(PROFILE_PLUGIN.into()), true, &mut view).unwrap(), None, "nothing more to save");

        // Share saves what changed first, then goes to the plugin
        act(&paths, &staff, false, &mut view).unwrap();
        let share = page.header.buttons.iter().find(|button| button.label == "Share").unwrap().action.clone();
        assert_eq!(act(&paths, &share, true, &mut view).unwrap(), Some(Effect::Saved { plugin: PROFILE_PLUGIN.into(), then: Some("share".into()) }));
        assert_eq!(saved(&paths, &catalog)["staff"], json!(false));
        assert_eq!(act(&paths, &share, true, &mut view).unwrap(), Some(Effect::PluginAction { plugin: PROFILE_PLUGIN.into(), key: "share".into() }));

        // Reset shows the defaults, to be saved too; the plugin's own settings stay
        set_setting(&paths, PROFILE_PLUGIN, "showOthers", json!(false)).unwrap();
        let reset = page.header.buttons.iter().find(|button| button.label == "Reset").unwrap().action.clone();
        act(&paths, &reset, true, &mut view).unwrap();
        assert_eq!(saved(&paths, &catalog)["username"], json!("panda"), "not before Save");
        let page = build(&paths, "profile", &catalog, "0.1.0", &view);
        assert!(page.section("Profile").unwrap().items.iter().any(|item| matches!(item, Item::Text { placeholder: true, .. })), "the page shows the default");
        act(&paths, &Action::Save(PROFILE_PLUGIN.into()), true, &mut view).unwrap();
        let values = saved(&paths, &catalog);
        assert_eq!((values["username"].clone(), values["showOthers"].clone()), (json!(""), json!(false)));
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn a_colour_is_picked_from_its_square_hue_bar_numbers_or_presets() {
        let paths = scratch("picker");
        let catalog = profile_catalog();
        let mut view = View::default();
        let (_, _, open, _) = color_item(&build(&paths, "profile", &catalog, "0.1.0", &view));
        act(&paths, &open, true, &mut view).unwrap();
        let page = build(&paths, "profile", &catalog, "0.1.0", &view);
        let (_, picker, _, _) = color_item(&page);
        let picker = picker.expect("its field opens the picker");
        assert_eq!(
            (picker.cells.len(), picker.columns, picker.hues.len(), picker.presets.len()),
            (PICKER_COLUMNS * PICKER_ROWS, PICKER_COLUMNS, PICKER_HUES, PALETTE.len())
        );
        let fields: Vec<&str> = picker.fields.iter().map(|field| field.label.as_str()).collect();
        assert_eq!(fields, ["R", "G", "B"]);
        assert!(picker.cells.iter().all(|cell| !cell.picked), "nothing set, nothing marked");
        assert_eq!(picker.cells[PICKER_COLUMNS - 1].rgb, 0xff0000, "top right: the hue at its fullest");
        assert_eq!(picker.cells[PICKER_COLUMNS * (PICKER_ROWS - 1)].rgb, 0x000000, "bottom: black");
        // The controls go: the colour's field, the square, the eyedropper, the hues, the numbers, their switch, the presets
        let controls: Vec<Action> = page.controls().iter().map(Control::action).collect();
        let at = controls.iter().position(|action| *action == open).unwrap();
        assert_eq!(controls[at + 1], picker.cells[0].action);
        assert_eq!(controls[at + 1 + picker.cells.len()], Action::Dropper);
        assert_eq!(controls[at + 2 + picker.cells.len()], picker.hues[0].action);

        // The square: a shade of the hue shown
        act(&paths, &picker.cells[PICKER_COLUMNS - 1].action, true, &mut view).unwrap();
        let (value, picker, _, clear) = color_item(&build(&paths, "profile", &catalog, "0.1.0", &view));
        let picker = picker.expect("picking keeps it open");
        assert_eq!((value, clear.is_some()), (Some(0xff0000), true));
        assert!(picker.cells[PICKER_COLUMNS - 1].picked && picker.hues[0].picked);
        assert_eq!(picker.fields.iter().map(|field| field.text.as_str()).collect::<Vec<_>>(), ["255", "0", "0"]);

        // The hue bar: another hue, the same saturation and brightness
        act(&paths, &picker.hues[12].action, true, &mut view).unwrap();
        let (value, picker, _, _) = color_item(&build(&paths, "profile", &catalog, "0.1.0", &view));
        assert_eq!((value, picker.as_ref().unwrap().hue), (Some(hsv_to_rgb(125.0, 1.0, 1.0)), 125));

        // The numbers, as RGB, HSL and hex
        let picker = picker.unwrap();
        act(&paths, &picker.fields[2].action, true, &mut view).unwrap();
        type_key(&paths, &mut view, Key::DeleteWord);
        for c in "200".chars() {
            type_key(&paths, &mut view, Key::Char(c));
        }
        type_key(&paths, &mut view, Key::Done);
        assert_eq!(color_item(&build(&paths, "profile", &catalog, "0.1.0", &view)).0, Some(hsv_to_rgb(125.0, 1.0, 1.0) & 0xffff00 | 200));
        act(&paths, &Action::PickerMode, true, &mut view).unwrap();
        let picker = color_item(&build(&paths, "profile", &catalog, "0.1.0", &view)).1.unwrap();
        assert_eq!(picker.fields.iter().map(|field| field.label.as_str()).collect::<Vec<_>>(), ["H", "S", "L"]);
        act(&paths, &Action::PickerMode, true, &mut view).unwrap();
        let picker = color_item(&build(&paths, "profile", &catalog, "0.1.0", &view)).1.unwrap();
        assert_eq!(picker.fields.len(), 1, "one hex field");
        act(&paths, &picker.fields[0].action, true, &mut view).unwrap();
        view.draft.clear();
        for c in "#abc".chars() {
            type_key(&paths, &mut view, Key::Char(c));
        }
        let typing = color_item(&build(&paths, "profile", &catalog, "0.1.0", &view)).1.unwrap();
        assert!(typing.fields[0].active && typing.fields[0].text == "#abc", "the field shows what is typed");
        type_key(&paths, &mut view, Key::Done);
        assert_eq!(color_item(&build(&paths, "profile", &catalog, "0.1.0", &view)).0, Some(0xaabbcc), "#rgb is #rrggbb");

        // A preset, and its hue follows; the eyedropper's colour lands in the same setting
        act(&paths, &picker.presets[10].action, true, &mut view).unwrap();
        let picker = color_item(&build(&paths, "profile", &catalog, "0.1.0", &view)).1.unwrap();
        assert_eq!(picker.hue, (rgb_to_hsv(PALETTE[10]).0.round() as u16) % 360);
        assert_eq!(act(&paths, &Action::Dropper, true, &mut view).unwrap(), Some(Effect::Dropper));
        assert!(color_item(&build(&paths, "profile", &catalog, "0.1.0", &view)).1.unwrap().dropping);
        assert!(dropped(&paths, &mut view, 0x123456).unwrap());
        assert!(!dropped(&paths, &mut view, 0x654321).unwrap(), "one click, one colour");
        assert_eq!(color_item(&build(&paths, "profile", &catalog, "0.1.0", &view)).0, Some(0x123456));
        assert_eq!(saved(&paths, &catalog)["accent"], json!(""), "all of it unsaved until Save");
        act(&paths, &Action::Save(PROFILE_PLUGIN.into()), true, &mut view).unwrap();
        assert_eq!(saved(&paths, &catalog)["accent"], json!("#123456"));

        // Its field closes it again
        let (_, picker, open, _) = color_item(&build(&paths, "profile", &catalog, "0.1.0", &view));
        assert!(picker.is_none(), "saving closes it");
        act(&paths, &open, true, &mut view).unwrap();
        act(&paths, &open, true, &mut view).unwrap();
        assert!(view.picker.is_none());
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn colour_numbers_convert_both_ways() {
        for rgb in [0x000000, 0xffffff, 0xff0000, 0x00ff00, 0x0000ff, 0x5865f2, 0xeb459e, 0x808080, 0x123456] {
            let (h, s, v) = rgb_to_hsv(rgb);
            assert_eq!(hsv_to_rgb(h, s, v), rgb, "hsv {rgb:06x}");
            let (h, s, l) = rgb_to_hsl(rgb);
            assert_eq!(hsl_to_rgb(h, s, l), rgb, "hsl {rgb:06x}");
        }
        assert_eq!(parse_typed_color("#fA0"), Some(0xffaa00));
        assert_eq!(parse_color("3498DB"), Some(0x3498db));
        assert_eq!(parse_color("#12345"), None);
        assert_eq!(typed_part(Some(0x102030), 0.0, Part::Green, "300"), Some(0x10ff30), "a channel past 255 is 255");
        assert_eq!(typed_part(None, 0.0, Part::Lightness, "50%"), Some(0xff0000), "unset, a number starts from the full hue");
        assert_eq!(
            typed_part(Some(0x808080), 240.0, Part::Saturation, "100"),
            Some(hsl_to_rgb(240.0, 1.0, rgb_to_hsl(0x808080).2)),
            "a grey takes the square's hue"
        );
        assert_eq!(typed_part(Some(0x102030), 0.0, Part::Red, "x"), None);
    }

    #[test]
    fn a_drop_down_of_many_choices_has_a_search() {
        let paths = scratch("browse");
        let catalog = profile_catalog();
        let mut view = View::default();
        let page = build(&paths, "profile", &catalog, "0.1.0", &view);
        let Item::Dropdown { dropdown, .. } = &page.section("Collectibles").unwrap().items[0] else { panic!("a drop-down") };
        assert!(dropdown.searchable && dropdown.options.is_empty() && dropdown.search.is_none(), "closed, it carries only what is picked");
        assert_eq!(dropdown.text, "None");
        let find = dropdown.toggle();
        assert!(matches!(find, Action::Find(DropdownId::Setting(_))));
        assert_eq!(act(&paths, &find, true, &mut view).unwrap(), Some(Effect::Search), "opening it types into its search");
        assert!(view.takes_keys());
        let page = build(&paths, "profile", &catalog, "0.1.0", &view);
        let Item::Dropdown { dropdown, .. } = &page.section("Collectibles").unwrap().items[0] else { panic!() };
        let (search, again) = dropdown.search.clone().expect("open, its search shows");
        assert_eq!((search.placeholder.as_str(), search.active), ("Search 61 decorations…", true));
        assert_eq!((dropdown.options.len(), dropdown.more), (MAX_FOUND, 61 - MAX_FOUND));
        let controls: Vec<Action> = page.controls().iter().map(Control::action).collect();
        let at = controls.iter().position(|action| *action == Action::Dropdown(None)).expect("open, its field closes it");
        assert_eq!((controls[at + 1].clone(), controls[at + 2].clone()), (again.clone(), dropdown.options[0].action.clone()), "the search, then the choices");

        for c in "deco 1".chars() {
            type_key(&paths, &mut view, Key::Char(c));
        }
        let page = build(&paths, "profile", &catalog, "0.1.0", &view);
        let Item::Dropdown { dropdown, .. } = &page.section("Collectibles").unwrap().items[0] else { panic!() };
        let labels: Vec<&str> = dropdown.options.iter().map(|option| option.label.as_str()).collect();
        assert_eq!(labels.len(), 1 + 10 + 4, "Deco 1, 10 to 19, then 21, 31, 41 and 51: {labels:?}");
        assert_eq!(dropdown.more, 0);

        // A click elsewhere stops the typing and keeps the list; picking closes it
        type_key(&paths, &mut view, Key::Done);
        assert!(!view.finding && view.dropdown.is_some());
        act(&paths, &again, true, &mut view).unwrap();
        assert!(view.finding && view.find == "deco 1", "its search takes keys again, keeping what was typed");
        act(&paths, &dropdown.options[0].action, true, &mut view).unwrap();
        assert!(view.dropdown.is_none() && view.find.is_empty() && !view.takes_keys());
        let page = build(&paths, "profile", &catalog, "0.1.0", &view);
        let Item::Dropdown { dropdown, .. } = &page.section("Collectibles").unwrap().items[0] else { panic!() };
        assert_eq!(dropdown.text, "Deco 1");
        // Escape closes it
        act(&paths, &dropdown.toggle(), true, &mut view).unwrap();
        type_key(&paths, &mut view, Key::Cancel);
        assert!(view.dropdown.is_none() && !view.takes_keys());
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn a_plugin_can_open_its_page_from_its_settings_and_ask_for_a_restart() {
        let paths = scratch("profile-panel");
        let catalog = profile_catalog();
        let mut view = View { settings: Some(PROFILE_PLUGIN.into()), ..View::default() };
        let page = build(&paths, "plugins", &catalog, "0.1.0", &view);
        let popup = grid(&page).popup.as_ref().expect("its settings are open");
        assert_eq!(popup.items.len(), 2, "showOthers and the button that opens the page: {:?}", popup.items);
        let Item::Button { button, .. } = &popup.items[1] else { panic!() };
        assert_eq!((button.label.as_str(), button.action.clone(), button.primary), ("Open Custom Profile", Action::Page("profile".into()), true));
        assert_eq!(act(&paths, &button.action, true, &mut view).unwrap(), Some(Effect::Page("profile".into())));
        assert_eq!(view.settings, None, "the panel closes as the page opens");

        assert!(
            build(&paths, "plugins", &catalog, "0.1.0", &view)
                .blocks
                .iter()
                .all(|block| !matches!(block, Block::Section(section) if section.items.iter().any(|item| matches!(item, Item::Warning { .. }))))
        );
        act(&paths, &Action::Plugin(PROFILE_PLUGIN.into()), true, &mut view).unwrap();
        act(&paths, &Action::Plugin("silent-typing".into()), true, &mut view).unwrap();
        let page = build(&paths, "plugins", &catalog, "0.1.0", &view);
        let Some(Block::Section(card)) = page.blocks.first() else { panic!("the restart card is at the top") };
        let Item::Warning { text, .. } = &card.items[0] else { panic!() };
        assert!(text.contains("CustomProfile") && !text.contains("Silent Typing"), "only plugins that need it are named: {text}");
        assert!(matches!(page.blocks[1], Block::Search { .. }), "then the search, as before");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn typing_keeps_within_limits_and_leaves_alone_what_wasnt_changed() {
        let paths = scratch("typing-edges");
        let catalog = silent_typing();
        let mut view = View::default();
        let delay =
            Action::Edit { plugin: "silent-typing".into(), key: "delay".into(), number: true, from: "5".into(), min: Some(0.into()), max: Some(60.into()) };
        act(&paths, &delay, true, &mut view).unwrap();
        type_key(&paths, &mut view, Key::DeleteWord);
        for c in "500".chars() {
            type_key(&paths, &mut view, Key::Char(c));
        }
        type_key(&paths, &mut view, Key::Done);
        assert_eq!(setting_values(&paths, "silent-typing", &catalog["silent-typing"].settings)["delay"], json!(60.0), "past its max, its max");

        // A space of more than one byte, then Ctrl+Backspace: the word before it stays whole
        act(&paths, &Action::Search, true, &mut view).unwrap();
        for c in "a\u{a0}bc\u{3000}de".chars() {
            type_key(&paths, &mut view, Key::Char(c));
        }
        assert!(type_key(&paths, &mut view, Key::DeleteWord));
        assert_eq!(view.query, "a\u{a0}bc\u{3000}");
        type_key(&paths, &mut view, Key::Backspace);
        type_key(&paths, &mut view, Key::DeleteWord);
        assert_eq!(view.query, "a\u{a0}");

        // Clicked and left unchanged: nothing to save
        let catalog = profile_catalog();
        let name = Action::Draft(Box::new(Action::Edit {
            plugin: PROFILE_PLUGIN.into(),
            key: "username".into(),
            number: false,
            from: String::new(),
            min: None,
            max: None,
        }));
        act(&paths, &name, true, &mut view).unwrap();
        type_key(&paths, &mut view, Key::Done);
        assert!(!view.has_unsaved(PROFILE_PLUGIN));
        assert!(build(&paths, "profile", &catalog, "0.1.0", &view).header.buttons.iter().all(|button| button.label != "Save"));
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn the_updater_only_offers_a_newer_version() {
        let paths = scratch("updater-stale");
        let check = update::Check {
            current: "0.1.0".into(),
            latest: Some("0.2.0".into()),
            available: true,
            notes: None,
            page: None,
            archive: None,
            checked_at: now_millis(),
            problem: None,
        };
        update::save_check(&paths, &check).unwrap();
        let status = |version: &str| build(&paths, "updates", &Catalog::new(), version, &View::default()).header.status.unwrap();
        assert_eq!(status("0.1.0").text, "0.2.0 is ready to install");
        assert!(status("0.2.0").text.starts_with("Up to date"), "installed since the check: {:?}", status("0.2.0"));
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn a_settings_file_that_doesnt_read_is_kept_before_it_is_written() {
        let paths = scratch("unreadable");
        fs::create_dir_all(paths.settings("silent-typing").parent().unwrap()).unwrap();
        fs::write(paths.settings("silent-typing"), b"\xEF\xBB\xBF{\"delay\": 7}").unwrap();
        assert_eq!(setting_values(&paths, "silent-typing", &silent_typing()["silent-typing"].settings)["delay"], json!(7), "a byte-order mark is fine");
        fs::write(paths.settings("silent-typing"), b"{\"delay\": 7,}").unwrap();
        set_setting(&paths, "silent-typing", "self", json!(true)).unwrap();
        let mut kept = paths.settings("silent-typing").into_os_string();
        kept.push(".unreadable");
        assert_eq!(fs::read(kept).unwrap(), b"{\"delay\": 7,}", "the broken file is kept");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn ids_read_well() {
        assert_eq!(prettify("message-logger"), "Message Logger");
        assert_eq!(prettify("show_all"), "Show All");
    }
}
