//! Endcord's pages in Discord's settings (Endcord, Plugins, Custom Profile, Updater) as plain data, so they can be
//! tested without Discord. The loader draws them with Discord's own components. Switches write the files the loader
//! watches, so a change applies within a second.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};

use crate::{Config, NAME, Paths, PluginStatus, SettingsLocation, Status, guard, tab, update, valid_plugin_id, write_atomic};

/// Something a button opens: a folder or file in Explorer, or a page in the browser
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Home,
    Plugins,
    /// The local log file
    Log,
    /// The source repository on GitHub
    Source,
    Releases,
    /// The official Endcord server's invite
    Server,
}

impl Place {
    /// The path or URL to open. Folders are created first so Explorer has something to open.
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
                let path = paths.log();
                if !fs::symlink_metadata(paths.logs()).is_ok_and(|meta| meta.is_dir()) || !fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_file()) {
                    return Err(io::Error::other("no regular log file"));
                }
                Ok(path.display().to_string())
            }
            Place::Source => Ok(format!("https://github.com/{}", repository())),
            Place::Releases => Ok(format!("https://github.com/{}/releases", repository())),
            Place::Server => Ok(SERVER_INVITE.to_owned()),
        }
    }
}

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
    /// The label in the Plugins page's Show drop-down
    pub fn label(self) -> &'static str {
        match self {
            Filter::All => "Show all",
            Filter::Enabled => "Show enabled",
            Filter::Disabled => "Show disabled",
            Filter::New => "Show new",
            Filter::Yours => "Show your plugins",
        }
    }
}

/// The page's drop-downs, so the view can say which one is open
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropdownId {
    Language,
    /// Where the Endcord Settings group sits (Endcord page)
    Location,
    LogRetention,
    /// Which plugins show (Plugins page)
    Show,
    /// Which tags a plugin must have (Plugins page)
    Tags,
    /// A select setting on the Custom Profile page, by its index in the plugin's settings
    Setting(u16),
}

/// Page state that isn't in the files. The loader keeps it while Discord runs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct View {
    pub filter: Filter,
    /// The plugin whose settings are open on the Plugins page
    pub settings: Option<String>,
    /// A named settings page owned by one plugin, within the Plugins sidebar entry
    pub plugin_page: Option<(String, String)>,
    /// The Plugins page's search text
    pub query: String,
    /// Typing goes into the search box
    pub searching: bool,
    pub dropdown: Option<DropdownId>,
    /// Tags picked in the tag filter. A plugin must have all of them to be listed.
    pub tags: Vec<String>,
    /// The text or number setting being typed into, and the text so far
    pub editing: Option<Editing>,
    pub draft: String,
    /// Plugins toggled and settings changed while Discord runs, as (plugin, setting), for the restart card
    pub changed: Vec<(String, Option<String>)>,
    /// Changes not written yet on a page with a Save button (Custom Profile), as (plugin, setting, value). Null puts the
    /// setting back to its default.
    pub unsaved: Vec<(String, String, Value)>,
    /// That page was saved and nothing changed since
    pub saved: bool,
    pub picker: Option<PickerState>,
    /// The open drop-down's search text, and whether keys go there
    pub find: String,
    pub finding: bool,
    /// A data deletion request waiting for a second, explicit confirmation.
    pub privacy_confirmation: Option<crate::privacy_data::Purge>,
    pub diagnostic_preview: Option<String>,
}

/// A plugin setting being typed into
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Editing {
    pub plugin: String,
    pub key: String,
    /// Parsed as a number when saved, and clamped to `min` and `max`
    pub number: bool,
    pub multiline: bool,
    pub min: Option<serde_json::Number>,
    pub max: Option<serde_json::Number>,
    /// The value when typing started. Saving it unchanged writes nothing.
    pub from: String,
    /// One number of a colour, typed into its picker
    pub part: Option<Part>,
    /// Held unsaved until the page's Save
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
    /// The next mode, as the picker's switch cycles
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

/// The open colour picker. Its hue is kept apart from the colour so a grey keeps the hue it was picked in. `dropping`
/// means the next click picks a colour off the screen.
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
    /// Whether keys go to the search box, a setting being typed into, or a drop-down's search
    pub fn takes_keys(&self) -> bool {
        self.searching || self.editing.is_some() || self.finding
    }

    /// A setting's unsaved value. Null means back to its default.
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
    /// Enable/disable a third-party plugin; the approval is tied to the exact source shown.
    PluginSource {
        id: String,
        hash: String,
    },
    /// Allow a reviewed third-party source to start with the listed capabilities.
    PluginPermissions {
        id: String,
        hash: String,
        permissions: Vec<String>,
        network_hosts: Vec<String>,
    },
    /// A plugin's on/off option
    Flag {
        plugin: String,
        key: String,
    },
    /// One choice of a plugin's select option. Switching it on picks it.
    Choice {
        plugin: String,
        key: String,
        value: Value,
    },
    /// Update when `endcord-launch` starts Discord
    AutoUpdate,
    /// Count pre-releases as updates
    Prereleases,
    /// Open a folder, file or page
    Open(Place),
    /// Restart Discord through `endcord-launch`. `plain` starts it without Endcord.
    Relaunch {
        plain: bool,
    },
    /// Load every plugin again from its file
    Reload,
    /// List only some plugins
    Filter(Filter),
    /// Open a plugin's settings, or close them
    Settings(Option<String>),
    /// Ask GitHub for a newer release now
    CheckUpdates,
    /// Start typing into the Plugins page's search box
    Search,
    /// Empty the search box
    ClearSearch,
    /// Start Discord with Endcord when Windows starts
    StartOnLogin,
    /// Start minimized when started with Windows
    StartMinimized,
    Language(crate::i18n::Language),
    /// Where the Endcord Settings group sits in the sidebar
    Location(SettingsLocation),
    /// Open a drop-down, or close it
    Dropdown(Option<DropdownId>),
    /// Pick or unpick a tag in the tag filter. The list stays open.
    Tag(String),
    /// Start typing into a text or number setting. A number is clamped to `min` and `max`.
    Edit {
        plugin: String,
        key: String,
        number: bool,
        multiline: bool,
        from: String,
        min: Option<serde_json::Number>,
        max: Option<serde_json::Number>,
    },
    /// A plugin's own button (`actions` in its definition)
    PluginAction {
        plugin: String,
        key: String,
    },
    /// Log event metadata and request decisions, never bodies
    DebugLog,
    LogRetention(crate::LogRetention),
    SessionOnlyStorage,
    /// Log where Discord crashes, from the next start
    CrashProbe,
    /// Block Discord's native `/science`, `/metrics`, `/track`, and crash-report telemetry requests
    BlockTelemetry,
    /// Strip tracking parameters from links opened in the browser
    CleanLinks,
    /// Block all external network requests made by Endcord itself
    OfflineMode,
    /// Forget the in-memory host and request counts shown on the Privacy section
    ClearNetworkActivity,
    /// Delete the locator cache so the next start scans Discord again
    ClearCache,
    /// Ask for confirmation before scheduling a data purge.
    PrivacyRequest(crate::privacy_data::Purge),
    PrivacyConfirm(crate::privacy_data::Purge),
    PrivacyCancel,
    /// Forget this build's crashes, so what they turned off comes back at the next start
    TurnBackOn,
    /// Install the plugin whose link is on the clipboard
    InstallFromLink,
    /// Put back the snapshot taken at this time
    RestoreSnapshot(u64),
    /// Go back to the version the last update replaced, and restart Discord on it
    RollBack,
    PreviewDiagnostics,
    /// Copy the exact report being previewed to the clipboard
    CopyDiagnostics,
    CloseDiagnostics,
    /// Download the plugins installed from links again
    UpdateLinked,
    /// Put these settings of a plugin back to their defaults
    Reset {
        plugin: String,
        keys: Vec<String>,
    },
    /// Show another of Endcord's pages: `overview`, `plugins`, `profile` or `updates`
    Page(String),
    PluginPage {
        plugin: String,
        page: String,
    },
    ClosePluginPage,
    /// Holds the inner change unsaved until the page's Save. A plugin's own button inside saves first.
    Draft(Box<Action>),
    /// Write a plugin's unsaved changes
    Save(String),
    /// Drop a plugin's unsaved changes
    Discard(String),
    /// Open or close a colour setting's picker
    Picker {
        plugin: String,
        key: String,
    },
    /// A colour from the picker's square, with the hue it was picked in
    Pick {
        plugin: String,
        key: String,
        hue: u16,
        rgb: u32,
    },
    /// A hue from the picker's bar. The colour keeps its saturation and brightness.
    Hue {
        plugin: String,
        key: String,
        hue: u16,
    },
    /// Cycle the picker's numbers between RGB, HSL and hex
    PickerMode,
    /// The eyedropper. The next click in Discord picks the colour under the mouse.
    Dropper,
    /// Start typing into one number field of a colour picker
    Part {
        plugin: String,
        key: String,
        part: Part,
        from: String,
    },
    /// Open a searchable drop-down, typing into its search
    Find(DropdownId),
}

/// What the loader does after a switch or a button, beyond the files [`act`] wrote
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Open this path or URL
    Open(String),
    Relaunch {
        plain: bool,
    },
    Reload,
    /// Run `endcord-launch --check-update`
    CheckUpdates,
    /// Keys now go to the page
    Search,
    /// Write or remove the Windows Run entry to match the config
    Login,
    /// Move the Endcord Settings group in the sidebar
    Location(SettingsLocation),
    /// Hand a button press to the plugin
    PluginAction {
        plugin: String,
        key: String,
    },
    /// Show another of Endcord's pages
    Page(String),
    /// The next click in Discord picks a colour for the open picker
    Dropper,
    /// Download the plugin whose https link is on the clipboard into the plugins folder
    InstallFromLink,
    /// Run `endcord-launch --rollback --restart`
    RollBack,
    /// Put this text on the clipboard
    Copy(String),
    /// Check linked plugins for changed bytes. Never evaluate or install an update automatically.
    UpdateLinked,
    /// A plugin's unsaved changes were written. Once it has them, send it `then` (one of its buttons) or `saved`.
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
    /// Gold, for warnings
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

/// A colour square that picks its colour with one click
#[derive(Debug, Clone, PartialEq)]
pub struct Swatch {
    /// `0xRRGGBB`
    pub rgb: u32,
    pub action: Action,
    /// The colour currently set
    pub picked: bool,
}

/// One thing in a section's card
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// A setting with a switch at the end. `icon` names one of Discord's icons, drawn before the label.
    Switch {
        action: Action,
        label: String,
        description: String,
        on: bool,
        icon: Option<String>,
    },
    /// Label and description, with a button at the end
    Button {
        label: String,
        description: String,
        button: Button,
    },
    /// A select setting as a row of buttons, the picked one primary
    Choices {
        label: String,
        description: String,
        choices: Vec<Button>,
    },
    /// Label and description, with a drop-down at the end
    Dropdown {
        label: String,
        description: String,
        dropdown: Dropdown,
    },
    /// A text field showing the value or a faint placeholder. A click starts typing.
    Text {
        label: String,
        description: String,
        text: String,
        placeholder: bool,
        active: bool,
        multiline: bool,
        action: Action,
    },
    /// A colour field with a swatch and `#rrggbb`. Clicking it opens or closes the picker, and `clear` empties it.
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
    /// A gold card with a title, a line of text and a button, such as Restart required
    Warning {
        title: String,
        text: String,
        button: Button,
    },
    /// A line of text
    Note(String),
    Static {
        line: Line,
        strong: bool,
    },
    KeyValue {
        key: String,
        value: String,
    },
}

/// Laid out like a browser's colour picker. The square shows one hue, saturation rising to the right and brightness
/// falling downward. Under it come the eyedropper, the current colour and the hue bar, then the numbers with an
/// RGB/HSL/hex switch, then presets.
#[derive(Debug, Clone, PartialEq)]
pub struct Picker {
    /// The hue the square shows, 0 to 360
    pub hue: u16,
    /// The square's cells row by row. The one nearest the current colour is picked.
    pub columns: usize,
    pub cells: Vec<Swatch>,
    pub dropper: Action,
    /// The next click picks a colour
    pub dropping: bool,
    /// The hue bar, left to right. Each swatch shows the hue where it starts.
    pub hues: Vec<Swatch>,
    /// R G B, H S L, or the hex
    pub fields: Vec<PickerField>,
    /// Cycles the numbers between RGB, HSL and hex
    pub mode: Action,
    pub presets: Vec<Swatch>,
}

/// One number field of a picker, its label drawn under it
#[derive(Debug, Clone, PartialEq)]
pub struct PickerField {
    pub label: String,
    pub text: String,
    pub active: bool,
    pub action: Action,
}

pub const PICKER_COLUMNS: usize = 21;
pub const PICKER_ROWS: usize = 12;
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
    /// Name and tags, a settings gear and the switch, then the description
    Plugin { action: Action, name: String, description: String, on: bool, tags: Vec<Line>, settings: Option<Action> },
    /// A number: a small label, the value large, a line under it
    Stat { label: String, value: String, detail: Line },
}

/// A plugin's settings panel, drawn over the grid in its card's row
#[derive(Debug, Clone, PartialEq)]
pub struct Popup {
    /// Index of the card it opens from
    pub card: usize,
    pub title: String,
    pub description: String,
    pub close: Action,
    pub permissions: Vec<String>,
    pub warning: Option<String>,
    pub items: Vec<Item>,
}

/// A small title over cards side by side, `columns` to a row, and maybe a popup over them
#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    pub title: String,
    pub columns: usize,
    pub cards: Vec<Card>,
    pub popup: Option<Box<Popup>>,
}

impl Grid {
    /// The cards row by row, with the popup in the row it opens from
    pub fn rows(&self) -> Vec<(&[Card], Option<&Popup>)> {
        let columns = self.columns.max(1);
        self.cards.chunks(columns).enumerate().map(|(row, cards)| (cards, self.popup.as_deref().filter(|popup| popup.card / columns == row))).collect()
    }
}

/// A field showing the pick (or a faint placeholder) with a chevron. Clicking the field opens or closes the list of
/// choices under it. With many choices a search field comes first and only the first [`MAX_FOUND`] matches show.
#[derive(Debug, Clone, PartialEq)]
pub struct Dropdown {
    pub id: DropdownId,
    pub text: String,
    /// `text` is a faint placeholder because nothing is picked
    pub placeholder: bool,
    pub open: bool,
    /// The choices, picked ones `primary`. A searchable one lists only matches, and only while open.
    pub options: Vec<Button>,
    pub searchable: bool,
    /// The search while open, and the action that puts typing back into it
    pub search: Option<(Search, Action)>,
    /// How many more choices match than are listed
    pub more: usize,
}

impl Dropdown {
    /// What a click on the field does. Opening a searchable one starts typing into its search.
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
    /// Search and filters share a toolbar outside the list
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
    /// Right of the title
    pub buttons: Vec<Button>,
    /// Filter buttons under the title, the active one primary
    pub filters: Vec<Button>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Search {
    pub placeholder: String,
    pub query: String,
    /// Typing goes into it, so it shows a caret
    pub active: bool,
    /// Show a cross that empties it
    pub clear: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    pub header: Header,
    pub blocks: Vec<Block>,
}

/// A switch or button. Callbacks name a control by its index in drawing order.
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
            Item::Note(_) | Item::Static { .. } | Item::KeyValue { .. } => {}
        }
    }
}

/// Drawing order: the square row by row, eyedropper, hue bar, numbers, mode switch, presets
fn picker_controls<'a>(picker: &'a Picker, out: &mut Vec<Control<'a>>) {
    out.extend(picker.cells.iter().map(|cell| Control::Button(&cell.action)));
    out.push(Control::Button(&picker.dropper));
    out.extend(picker.hues.iter().map(|hue| Control::Button(&hue.action)));
    out.extend(picker.fields.iter().map(|field| Control::Button(&field.action)));
    out.push(Control::Button(&picker.mode));
    out.extend(picker.presets.iter().map(|preset| Control::Button(&preset.action)));
}

fn picker_count(picker: &Picker) -> usize {
    picker.cells.len() + 1 + picker.hues.len() + picker.fields.len() + 1 + picker.presets.len()
}

/// Side-by-side drop-downs: every field first, then the open one's search and choices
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
    /// Every switch, button and drop-down field in drawing order. The header's buttons and filters come first, then the
    /// blocks top to bottom. A search block is its box, the cross, then its drop-downs. A grid goes row by row, each
    /// card's gear before its switch, followed by that row's popup (close button, then items).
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
        let notes = self.items().filter_map(|item| match item {
            Item::Note(text) => Some(text.as_str()),
            Item::Static { line, .. } => Some(line.text.as_str()),
            _ => None,
        });
        let notices = self
            .blocks
            .iter()
            .filter_map(|block| match block {
                Block::Grid(grid) => grid.popup.as_deref(),
                _ => None,
            })
            .flat_map(|popup| popup.warning.iter().chain(&popup.permissions).map(String::as_str));
        notes.chain(notices)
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

    /// Keeps at most `limit` controls. The popup is dropped first, then everything past the limit, then empty blocks.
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
                    Item::Note(_) | Item::Static { .. } | Item::KeyValue { .. } => true,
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
                        // An empty placeholder marks the box as dropped, removed below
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
    pub ui: Value,
    /// Toggling it needs a Discord restart (`restartNeeded`)
    pub restart: bool,
    /// The permissions it declared, by name: `gateway`, `requests`, `net`, `users`, `clipboard`, `open`
    pub permissions: Vec<String>,
    pub network_hosts: Vec<String>,
    pub source_hash: Option<String>,
    /// Plugin ids it doesn't combine with
    pub conflicts: Vec<String>,
    /// What can go wrong for the account if it's on
    pub warning: Option<String>,
}

pub fn plugin_settings_allowed(paths: &Paths, id: &str, meta: &PluginMeta) -> bool {
    if crate::plugin_ui::parse(&meta.ui, &meta.settings, &meta.actions).is_err() {
        return false;
    }
    if tab::plugin_platform_reason(id).is_some() {
        return false;
    }
    if crate::BUILTIN.iter().any(|builtin| builtin.id == id) {
        return true;
    }
    if !crate::valid_plugin_id(id) {
        return false;
    }
    let Some(hash) = meta.source_hash.as_ref() else { return false };
    let Ok(source) = std::fs::read_to_string(paths.plugins().join(format!("{id}.js"))) else { return false };
    if &crate::sha256::hex(source.as_bytes()) != hash {
        return false;
    }
    let config = Config::load(paths);
    config.source_enabled(id, &source, false) && config.permissions_approved(id, &meta.permissions) && config.network_hosts_approved(id, &meta.network_hosts)
}

/// The plugins `id` doesn't combine with, whichever of the two declared it
pub fn conflicts_of(catalog: &Catalog, id: &str) -> Vec<String> {
    let mut found: Vec<String> = catalog.get(id).map(|meta| meta.conflicts.clone()).unwrap_or_default();
    found.extend(catalog.iter().filter(|(other, meta)| *other != id && meta.conflicts.iter().any(|named| named == id)).map(|(other, _)| other.clone()));
    found.sort();
    found.dedup();
    found.retain(|other| other != id);
    found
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

/// What a bug report needs, as plain text. Paths under the user's folder are shortened to `~`, so the name in them
/// stays out. Raw logs and free-form error details may contain private messages and are never copied.
pub fn diagnostics(paths: &Paths) -> String {
    let mut out = String::new();
    let mut line = |text: String| {
        out.push_str(&text);
        out.push('\n');
    };
    match Status::load(paths) {
        Some(status) => {
            line(format!("Endcord {} ({} {}), {}", status.loader_version, std::env::consts::OS, std::env::consts::ARCH, status.state));
            if let Some(held) = &status.held {
                let suspects =
                    if held.suspects.is_empty() { String::new() } else { format!("; turned on since the last good start: {}", held.suspects.join(", ")) };
                line(format!("Plugins held back after {} early ends{suspects}", held.failed));
            }
            let tested = crate::TESTED_BUILDS.contains(&status.discord.fingerprint.as_str());
            line(format!("Discord build {}{}", status.discord.fingerprint, if tested { ", tested" } else { ", not tested" }));
            if status.problem.is_some() {
                line("Problem reported (details omitted)".into());
            }
            for hook in &status.hooks {
                let state = if hook.active { "on" } else { "off" };
                let problem = if hook.problem.is_some() { " (problem reported)" } else { "" };
                line(format!("  hook {} {state}{problem}", hook.name));
            }
            for tripped in &status.tripped {
                line(format!("  turned off after a crash: {}", tripped.id));
            }
            let mut slow: Vec<&PluginStatus> = status.plugins.iter().filter(|plugin| plugin.running && plugin.millis >= SLOW_START_MS).collect();
            slow.sort_by_key(|plugin| std::cmp::Reverse(plugin.millis));
            if !slow.is_empty() {
                let listed: Vec<String> = slow.iter().take(5).map(|plugin| format!("{} {} ms", plugin.id, plugin.millis)).collect();
                line(format!("Slowest plugin starts: {}", listed.join(", ")));
            }
            let mut heavy: Vec<&PluginStatus> = status.plugins.iter().filter(|plugin| plugin.memory_kb > 0).collect();
            heavy.sort_by_key(|plugin| std::cmp::Reverse(plugin.memory_kb));
            if !heavy.is_empty() {
                let listed: Vec<String> = heavy.iter().take(5).map(|plugin| format!("{} {} KiB", plugin.id, plugin.memory_kb)).collect();
                line(format!("Most memory: {}", listed.join(", ")));
            }
            let mut busy: Vec<&PluginStatus> = status.plugins.iter().filter(|plugin| plugin.busy_ms > 0).collect();
            busy.sort_by_key(|plugin| std::cmp::Reverse(plugin.busy_ms));
            if !busy.is_empty() {
                let listed: Vec<String> = busy.iter().take(5).map(|plugin| format!("{} {} ms", plugin.id, plugin.busy_ms)).collect();
                line(format!("Most time running: {}", listed.join(", ")));
            }
            for plugin in status.plugins.iter().filter(|plugin| plugin.error.is_some() || plugin.errors > 0) {
                let error = if plugin.error.is_some() { ", load/start problem reported" } else { "" };
                line(format!("  plugin {}: {} errors{error}", plugin.id, plugin.errors));
            }
        }
        None => line("Endcord hasn't written a status yet".into()),
    }
    line("Raw logs omitted for privacy; review them locally before sharing anything else.".into());
    match std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        Ok(home) if home.len() > 3 => out.replace(&home, "~").replace(&home.replace('\\', "/"), "~"),
        _ => out,
    }
}

/// What this start cost: finding Discord's code, and the plugins that are on
fn start_cost(status: &Status, lang: crate::i18n::Language) -> String {
    let scan = if status.from_cache { format!("{} ms, from the cache", status.scan_ms) } else { format!("{} ms", status.scan_ms) };
    let running: Vec<&PluginStatus> = status.plugins.iter().filter(|plugin| plugin.running).collect();
    let millis: u32 = running.iter().map(|plugin| plugin.millis).sum();
    if lang != crate::i18n::Language::En {
        let cache = if status.from_cache { lang.text(" (cached)") } else { "" };
        return lang.render(
            "Scan: {0} ms{1}. Plugins started: {2} in {3} ms.",
            &[&status.scan_ms.to_string(), cache, &running.len().to_string(), &millis.to_string()],
        );
    }
    format!("This start: Discord's code found in {scan}; {} started in {millis} ms", plural(running.len(), "plugin", "plugins"))
}

/// A plugin that takes this long to load and start is named in diagnostics
const SLOW_START_MS: u32 = 50;

/// Snapshots listed on the Endcord page, newest first
const SNAPSHOTS_SHOWN: usize = 5;

fn ago(millis: u64, lang: crate::i18n::Language) -> String {
    let minutes = now_millis().saturating_sub(millis) / 60_000;
    match minutes {
        0 => lang.text("just now").into(),
        1..=59 => lang.render("{0} min ago", &[&minutes.to_string()]),
        60..=1439 => lang.render("{0} h ago", &[&(minutes / 60).to_string()]),
        _ => lang.render("{0} days ago", &[&(minutes / 1440).to_string()]),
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

/// Whether `setting` accepts `value`, by the same rule as the engine
fn accepts(setting: &Value, value: &Value) -> bool {
    match setting.get("type").and_then(Value::as_str) {
        Some("boolean") => value.is_boolean(),
        Some("number") => value.as_f64().is_some_and(|number| {
            number.is_finite()
                && setting.get("min").and_then(Value::as_f64).is_none_or(|min| number >= min)
                && setting.get("max").and_then(Value::as_f64).is_none_or(|max| number <= max)
        }),
        Some("select") => choices(setting).iter().any(|(_, choice)| choice == value),
        Some("multiline") => value.as_str().is_some_and(|text| {
            text.chars().count() <= MAX_DRAFT && text.split('\n').count() <= MAX_MULTILINE_LINES && text.chars().all(|c| c == '\n' || !c.is_control())
        }),
        Some("password") => value.as_str().is_some_and(|text| text.chars().count() <= MAX_DRAFT && !text.chars().any(char::is_control)),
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

/// Keeps an unreadable settings file as `<id>.json.unreadable` before writing over it
fn write_settings(paths: &Paths, plugin: &str, settings: Map<String, Value>) -> io::Result<()> {
    crate::keep_unreadable(&paths.settings(plugin));
    write_atomic(&paths.settings(plugin), &serde_json::to_vec_pretty(&Value::Object(settings)).map_err(io::Error::other)?)
}

/// Each declared setting's saved value if valid, else its default
pub fn setting_values(paths: &Paths, plugin: &str, schema: &Value) -> Map<String, Value> {
    let saved = saved_settings(paths, plugin);
    let mut values = Map::new();
    for (key, setting) in schema.as_object().into_iter().flatten() {
        let value = saved.get(key).filter(|value| accepts(setting, value)).or_else(|| setting.get("default")).cloned().unwrap_or(Value::Null);
        values.insert(key.clone(), value);
    }
    values
}

/// Writes one setting, keeping the rest. The loader applies it within a second.
pub fn set_setting(paths: &Paths, plugin: &str, key: &str, value: Value) -> io::Result<()> {
    if !valid_plugin_id(plugin) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a plugin id"));
    }
    let mut saved = saved_settings(paths, plugin);
    saved.insert(key.to_owned(), value);
    write_settings(paths, plugin, saved)
}

fn shown(value: &Value) -> String {
    match value {
        Value::String(text) if text.is_empty() => "empty".into(),
        Value::String(text) if text.chars().count() > 60 => format!("\"{}…\"", text.chars().take(60).collect::<String>()),
        Value::String(text) => format!("\"{text}\""),
        other => other.to_string(),
    }
}

/// Picker presets: Discord's role colours, its brand colours, white and black
pub const PALETTE: [u32; 24] = [
    0x1abc9c, 0x2ecc71, 0x3498db, 0x9b59b6, 0xe91e63, 0xf1c40f, 0xe67e22, 0xe74c3c, 0x95a5a6, 0x607d8b, 0x5865f2, 0xeb459e, 0x11806a, 0x1f8b4c, 0x206694,
    0x71368a, 0xad1457, 0xc27c0e, 0xa84300, 0x992d22, 0x979c9f, 0x546e7a, 0xffffff, 0x000000,
];

/// `#rrggbb` (the `#` optional) as `0xRRGGBB`
pub fn parse_color(text: &str) -> Option<u32> {
    let hex = text.trim().strip_prefix('#').unwrap_or(text.trim());
    (hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then(|| u32::from_str_radix(hex, 16).ok()).flatten()
}

/// Like [`parse_color`], also taking `#rgb`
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

/// Whether a colour is saturated and bright enough for the picker's square to follow its hue
fn has_hue(rgb: u32) -> bool {
    let (_, saturation, value) = rgb_to_hsv(rgb);
    saturation > 0.08 && value > 0.08
}

/// The open picker of a colour setting. A number field being typed into shows the typed text.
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

/// Settings or buttons in declared order. JSON objects come back sorted by key, so each entry may carry an `order`,
/// and the rest follow by key.
fn ordered(schema: &Value) -> Vec<(&String, &Value)> {
    let mut settings: Vec<(&String, &Value)> = schema.as_object().into_iter().flatten().collect();
    settings.sort_by(|a, b| {
        let place = |setting: &Value| setting.get("order").and_then(Value::as_f64).unwrap_or(f64::MAX);
        place(a.1).total_cmp(&place(b.1))
    });
    settings
}

/// The page a setting or button belongs to, if not the plugin's settings panel
fn page_of(entry: &Value) -> Option<&str> {
    entry.get("page").and_then(Value::as_str).filter(|page| !page.is_empty())
}

/// One setting as an item. A select with more than four choices becomes a drop-down when `index` is given, searchable
/// past [`SEARCH_FROM`]. With `draft`, changes are held unsaved.
fn setting_item(id: &str, key: &str, setting: &Value, value: &Value, view: &View, dropdown: Option<(u16, crate::i18n::Language)>, draft: bool) -> Item {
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
            match dropdown {
                Some((index, language)) if buttons.len() > SEARCH_FROM => {
                    let what = setting.get("noun").and_then(Value::as_str).unwrap_or("choices");
                    Item::Dropdown { label: title, description: note, dropdown: browse(DropdownId::Setting(index), view, buttons, what, language) }
                }
                Some((index, _)) if buttons.len() > 4 => {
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
            let multiline = kind == Some("multiline");
            let active = view.editing.as_ref().is_some_and(|editing| editing.plugin == id && editing.key == key);
            let secret = kind == Some("password") || setting.get("secret").and_then(Value::as_bool).unwrap_or(false);
            let held = match value {
                Value::String(text) => text.clone(),
                Value::Null => String::new(),
                other => other.to_string(),
            };
            let (text, placeholder) = if active {
                let text = if secret { "•".repeat(view.draft.chars().count().min(24)) } else { view.draft.clone() };
                (text, false)
            } else if held.is_empty() {
                (setting.get("placeholder").and_then(Value::as_str).unwrap_or("Not set").to_owned(), true)
            } else if secret {
                ("•".repeat(8), false)
            } else {
                (held.clone(), false)
            };
            let description = if multiline {
                if note.is_empty() { "Shift+Enter for a new line. Enter finishes editing.".to_owned() } else { format!("{note} · Shift+Enter for a new line") }
            } else {
                note
            };
            Item::Text {
                label: title,
                description,
                text,
                placeholder,
                active,
                multiline,
                action: wrap(Action::Edit {
                    plugin: id.into(),
                    key: key.into(),
                    number,
                    multiline,
                    from: held,
                    min: setting.get("min").and_then(Value::as_number).cloned(),
                    max: setting.get("max").and_then(Value::as_number).cloned(),
                }),
            }
        }
    }
}

/// A page belongs to its plugin; only Custom Profile has its own native sidebar entry.
fn plugin_layout(meta: &PluginMeta) -> Option<crate::plugin_ui::Layout> {
    crate::plugin_ui::parse(&meta.ui, &meta.settings, &meta.actions).ok().flatten()
}

fn plugin_pages(id: &str, meta: &PluginMeta) -> Vec<String> {
    let mut pages: Vec<String> = plugin_layout(meta).into_iter().flat_map(|layout| layout.pages.into_iter().map(|page| page.id)).collect();
    pages.retain(|page| !(id == PROFILE_PLUGIN && page == "profile"));
    for (_, entry) in ordered(&meta.settings).into_iter().chain(ordered(&meta.actions)) {
        if let Some(page) = page_of(entry)
            && valid_plugin_id(page)
            && !(id == PROFILE_PLUGIN && page == "profile")
            && !pages.iter().any(|known| known == page)
        {
            pages.push(page.to_owned());
        }
    }
    pages
}

fn plugin_page_action(id: &str, page: &str) -> Action {
    if id == PROFILE_PLUGIN && page == "profile" { Action::Page(page.to_owned()) } else { Action::PluginPage { plugin: id.to_owned(), page: page.to_owned() } }
}

/// A plugin's settings, then its own buttons, leaving out those that belong to another page
fn plugin_options(section: &mut Section, paths: &Paths, id: &str, meta: &PluginMeta, view: &View) {
    // The old built-in options remain editable for another platform, but nothing can be run there.
    let unavailable_builtin = meta.ui.is_null() && crate::BUILTIN.iter().any(|builtin| builtin.id == id) && tab::plugin_platform_reason(id).is_some();
    if !unavailable_builtin && !plugin_settings_allowed(paths, id, meta) {
        return;
    }
    let schema = &meta.settings;
    let actions = &meta.actions;
    let layout = plugin_layout(meta);
    let values = setting_values(paths, id, schema);
    for (key, setting) in ordered(schema) {
        if page_of(setting).is_some() {
            continue;
        }
        let value = values.get(key).cloned().unwrap_or(Value::Null);
        section.items.push(setting_item(id, key, setting, &value, view, None, false));
    }
    if unavailable_builtin {
        return;
    }
    for page in plugin_pages(id, meta) {
        let explicit = ordered(actions).iter().any(|(_, action)| {
            action.get("opens").and_then(Value::as_str) == Some(page.as_str())
                && (page_of(action).is_none() || action.get("alsoInSettings").and_then(Value::as_bool) == Some(true))
        });
        if !explicit {
            let description = if view.has_unsaved(id) { "Open your plugin's settings. Unsaved changes are kept." } else { "Open a dedicated settings page." };
            let label = layout.as_ref().and_then(|layout| layout.page(&page)).map_or_else(|| prettify(&page), |page| page.title.clone());
            section.button(label, description, button("Open", plugin_page_action(id, &page)));
        }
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
            Some(page) if (id == PROFILE_PLUGIN && page == "profile") || plugin_pages(id, meta).iter().any(|name| name == page) => plugin_page_action(id, page),
            Some(_) => continue,
            // A button like Share saves pending changes first, here too
            None if action.get("saves").and_then(Value::as_bool) == Some(true) => {
                Action::Draft(Box::new(Action::PluginAction { plugin: id.into(), key: key.clone() }))
            }
            None => Action::PluginAction { plugin: id.into(), key: key.clone() },
        };
        section.button(row, "", Button { label, action: pressed, primary: target.is_some() });
    }
}

/// Names of the plugins whose changes this session need a restart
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

/// The Restart required card from Endcord's plugin page
fn restart_block(catalog: &Catalog, view: &View, language: crate::i18n::Language) -> Option<Block> {
    let names = restart_names(catalog, view);
    if names.is_empty() {
        return None;
    }
    let mut section = Section::new("");
    section.items.push(Item::Warning {
        title: "Restart required".into(),
        text: language.render("Restart Discord to apply changes to {0}", &[&names.join(", ")]),
        button: Button { label: "Restart".into(), action: Action::Relaunch { plain: false }, primary: true },
    });
    Some(Block::Section(section))
}

/// Whether its gear opens anything: options, buttons or permissions to list
fn has_panel(meta: Option<&PluginMeta>) -> bool {
    let any = |value: &Value| value.as_object().is_some_and(|map| !map.is_empty());
    meta.is_some_and(|meta| {
        any(&meta.settings)
            || any(&meta.actions)
            || plugin_layout(meta).is_some()
            || !meta.permissions.is_empty()
            || meta.warning.is_some()
            || !meta.conflicts.is_empty()
    })
}

/// A line in a plugin's settings for each permission it declared
fn permission_label(plugin: &str, name: &str) -> String {
    match name {
        "gateway" => "Can read and change gateway events (legacy)".into(),
        "gateway-read" => "Can observe gateway events, including messages".into(),
        "gateway-write" => "Can intercept and change supported gateway events".into(),
        "ui-actions" => "Can register commands and menus, show notifications or change client UI".into(),
        "state" => "Can read observed guilds, channels, public users, relationships, presence and voice state".into(),
        "requests" => "Can read and change supported Discord request hooks".into(),
        "discord-api" => "Can read and post Endcord profiles with your consent".into(),
        "net" => match plugin {
            "moyai" | "webcam-start-notifier" => "Can download declared sounds from raw.githubusercontent.com".into(),
            "anti-snitch" => "Can download the declared alarm from www.myinstants.com".into(),
            _ => crate::plugin_fetch_host(plugin).map_or_else(|| "No approved external fetch destination".into(), |host| format!("Can connect to {host}")),
        },
        "users" => "Can change how users and profiles look".into(),
        "clipboard" => "Can put text on your clipboard".into(),
        "open" => "Can open links in your browser".into(),
        other => format!("Can use {other}"),
    }
}

/// A red header line when the loader's report shows a problem
fn problem(status: Option<&Status>) -> Option<Line> {
    let status = status?;
    if status.state != "running" {
        return Some(line(status.problem.clone().unwrap_or_else(|| format!("Endcord is {}", status.state)), Tone::Bad));
    }
    if status.held.is_some() {
        return Some(line("Plugins are off for this start", Tone::Bad));
    }
    // The crash guard's card explains the hooks it held back
    let off: Vec<&str> =
        status.hooks.iter().filter(|hook| !hook.active && hook.problem.as_deref() != Some(guard::TURNED_OFF)).map(|hook| hook.name.as_str()).collect();
    let failed = status.plugins.iter().filter(|plugin| plugin.error.is_some()).count();
    match (off.len(), failed) {
        (0, 0) => None,
        (0, failed) => Some(line(format!("{} failed to start", plural(failed, "plugin", "plugins")), Tone::Bad)),
        (_, _) => Some(line(format!("Not working on this Discord build: {}", off.join(", ")), Tone::Bad)),
    }
}

/// A pick-one drop-down whose field shows the picked label
fn pick_one(id: DropdownId, view: &View, options: Vec<Button>) -> Dropdown {
    let text = options.iter().find(|option| option.primary).map(|option| option.label.clone()).unwrap_or_default();
    Dropdown { id, text, placeholder: false, open: view.dropdown == Some(id), options, searchable: false, search: None, more: 0 }
}

/// A pick-one drop-down with a search. Closed, it carries only the picked label. Open, it lists the first [`MAX_FOUND`]
/// choices whose label holds every typed word, ignoring case. `what` names the choices in the placeholder.
fn browse(id: DropdownId, view: &View, options: Vec<Button>, what: &str, language: crate::i18n::Language) -> Dropdown {
    let open = view.dropdown == Some(id);
    let total = options.len();
    let text = options.iter().find(|option| option.primary).map(|option| option.label.clone()).unwrap_or_default();
    if !open {
        return Dropdown { id, text, placeholder: false, open, options: Vec::new(), searchable: true, search: None, more: 0 };
    }
    let query = searchable(&view.find, language);
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut found: Vec<Button> = options
        .into_iter()
        .filter(|option| {
            let label = searchable(&option.label, language);
            let localized = searchable(language.text(&option.label), language);
            words.iter().all(|word| label.contains(word) || localized.contains(word))
        })
        .collect();
    let more = found.len().saturating_sub(MAX_FOUND);
    found.truncate(MAX_FOUND);
    let search = Search { placeholder: format!("Search {total} {what}…"), query: view.find.clone(), active: view.finding, clear: false };
    Dropdown { id, text, placeholder: false, open, options: found, searchable: true, search: Some((search, Action::Find(id))), more }
}

/// "A", "A and B", "A, B and C"
fn listed(names: &[&str], lang: crate::i18n::Language) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => lang.render("{0} and {1}", &[&rest.join(", "), last]),
    }
}

/// The card for a start that runs with plugins off, after starts that ended early
fn held_block(status: Option<&Status>, lang: crate::i18n::Language) -> Option<Block> {
    let held = status?.held.as_ref()?;
    let mut text = lang.render("Discord closed early {0} times in a row, so plugins that are on stay off until a relaunch.", &[&held.failed.to_string()]);
    if !held.suspects.is_empty() {
        let names: Vec<&str> = held.suspects.iter().map(String::as_str).collect();
        text.push(' ');
        let list = listed(&names, lang);
        text.push_str(&lang.render("Turned on since Discord last stayed up: {0}.", &[&list]));
    }
    let mut section = Section::new("");
    section.items.push(Item::Warning {
        title: "Plugins are off for this start".into(),
        text,
        button: Button { label: "Relaunch".into(), action: Action::Relaunch { plain: false }, primary: true },
    });
    Some(Block::Section(section))
}

/// The crash guard's card: what it keeps off on this build, what comes back after a relaunch, or a crash in Endcord's
/// own code
fn guard_block(paths: &Paths, status: Option<&Status>, lang: crate::i18n::Language) -> Option<Block> {
    let status = status?;
    let fingerprint = &status.discord.fingerprint;
    let saved = guard::Guard::load(paths);
    let item = if !status.tripped.is_empty() {
        if status.tripped.iter().any(|tripped| saved.strikes(fingerprint, &tripped.id) > 0) {
            let names: Vec<&str> = status.tripped.iter().map(|tripped| tripped.name.as_str()).collect();
            Item::Warning {
                title: "Turned off after a crash".into(),
                text: lang.render("{0} crashed Discord on this build", &[&listed(&names, lang)]),
                button: Button { label: "Turn back on".into(), action: Action::TurnBackOn, primary: true },
            }
        } else {
            Item::Warning {
                title: "Turned back on".into(),
                text: "Takes effect after a relaunch".into(),
                button: Button { label: "Relaunch".into(), action: Action::Relaunch { plain: false }, primary: true },
            }
        }
    } else if saved.strikes(fingerprint, guard::ENDCORD) > 0 {
        Item::Warning {
            title: "Crash in Endcord".into(),
            text: "Discord crashed in Endcord's own code on this build. Nothing was turned off".into(),
            button: button("Dismiss", Action::TurnBackOn),
        }
    } else {
        return None;
    };
    let mut section = Section::new("");
    section.items.push(item);
    Some(Block::Section(section))
}

/// A plugin that logs this many errors is listed as having trouble
const TROUBLE_ERRORS: u32 = 5;

/// Plugins that didn't load or start, or keep failing, and what went wrong
fn health_block(status: Option<&Status>, lang: crate::i18n::Language) -> Option<Block> {
    let troubled: Vec<String> = status?
        .plugins
        .iter()
        .filter_map(|plugin| match &plugin.error {
            Some(error) => Some(lang.render("{0} didn't start ({1})", &[&plugin.name, error.trim_start_matches(&format!("{}: ", plugin.id))])),
            None if plugin.errors >= TROUBLE_ERRORS => Some(lang.render("{0} logged {1} errors", &[&plugin.name, &plugin.errors.to_string()])),
            None => None,
        })
        .collect();
    if troubled.is_empty() {
        return None;
    }
    let mut section = Section::new("");
    section.items.push(Item::Warning {
        title: if troubled.len() == 1 { "A plugin has trouble".into() } else { lang.render("{0} plugins have trouble", &[&troubled.len().to_string()]) },
        text: troubled.join(". "),
        button: button("Open log", Action::Open(Place::Log)),
    });
    Some(Block::Section(section))
}

fn endcord(paths: &Paths, version: &str, view: &View, config: &Config) -> Page {
    let lang = config.language;
    let status = Status::load(paths);
    let header = Header {
        title: NAME.into(),
        subtitle: format!("v{version}"),
        status: problem(status.as_ref()),
        buttons: vec![button("Relaunch Discord", Action::Relaunch { plain: false })],
        filters: Vec::new(),
    };

    let mut general = Section::new("General");
    #[cfg(windows)]
    {
        general.switch(Action::StartOnLogin, "Start with Windows", "Opens Discord with Endcord when you sign in", config.start_on_login);
        general.switch(Action::StartMinimized, "Start minimized", "Starts in the taskbar when opened with Windows", config.start_minimized);
    }
    #[cfg(not(windows))]
    general.switch(Action::StartOnLogin, "Start on login", "Opens Discord with Endcord when you sign in", config.start_on_login);
    let languages = crate::i18n::Language::ALL
        .into_iter()
        .map(|language| Button { label: language.label().into(), action: Action::Language(language), primary: language == config.language })
        .collect();
    let locations = SettingsLocation::ALL
        .iter()
        .map(|&location| Button { label: location.label().into(), action: Action::Location(location), primary: location == config.settings_location })
        .collect();
    general.dropdown("Position in the settings sidebar", "", pick_one(DropdownId::Location, view, locations));
    general.dropdown("Language", "", pick_one(DropdownId::Language, view, languages));
    let mut files = Section::new("Files and plugins");
    files.button("Endcord folder", "Plugins, settings and logs", button("Open", Action::Open(Place::Home)));
    files.button("Plugins folder", "Add your own .js plugins here", button("Open", Action::Open(Place::Plugins)));
    files.button(
        "Install a plugin from a link",
        "Copy the HTTPS link to a .js file first. New and updated plugins require review and approval before enabling.",
        button("Install", Action::InstallFromLink),
    );
    let linked = tab::linked_plugins(paths).len();
    if linked > 0 {
        files.button(
            "Check for linked plugin updates",
            format!("{}. Changed files are reported by hash, never run or replaced automatically.", plural(linked, "plugin", "plugins")),
            button("Check", Action::UpdateLinked),
        );
    }

    let mut privacy = Section::new("Privacy");
    privacy.switch(Action::BlockTelemetry, "Block Discord telemetry", "Block analytics and crash reports sent to Discord.", config.block_telemetry);
    privacy.switch(Action::CleanLinks, "Strip tracking from opened links", "Remove tracking parameters before opening links.", config.clean_links);
    privacy.switch(
        Action::OfflineMode,
        "Offline mode",
        "Stop Endcord network requests, including updates and plugin downloads. Discord's own traffic continues.",
        config.offline_mode,
    );
    privacy.switch(
        Action::SessionOnlyStorage,
        "Session-only plugin storage",
        "Applies after restart. Plugins start with empty storage, writes stay in memory until exit; existing disk files and plugin settings are kept.",
        config.session_only_storage,
    );
    privacy.items.push(Item::Dropdown {
        label: "Log retention".into(),
        description: "Older or undated lines are removed on start, when changed, and hourly. Size limits still apply.".into(),
        dropdown: pick_one(
            DropdownId::LogRetention,
            view,
            crate::LogRetention::ALL
                .into_iter()
                .map(|retention| Button {
                    label: retention.label().into(),
                    action: Action::LogRetention(retention),
                    primary: retention == config.log_retention,
                })
                .collect(),
        ),
    });
    let activity = crate::activity::entries();
    if activity.is_empty() {
        privacy.note("No plugin network requests recorded since Discord started. Only hosts and counts stay in memory, never URLs or content.");
    } else {
        let allowed: u64 = activity.iter().map(|entry| entry.allowed).sum();
        let blocked: u64 = activity.iter().map(|entry| entry.blocked).sum();
        let bytes: u64 = activity.iter().map(|entry| entry.bytes).sum();
        let plugins: std::collections::BTreeSet<&str> = activity.iter().map(|entry| entry.plugin.as_str()).collect();
        let hosts: std::collections::BTreeSet<&str> = activity.iter().map(|entry| entry.host.as_str()).collect();
        if lang != crate::i18n::Language::En {
            privacy.note(lang.render(
                "Session: {0} allowed, {1} blocked. Hosts: {2}. Plugins: {3} ({4}). Only hosts and counts stay in memory, never URLs or content.",
                &[&allowed.to_string(), &blocked.to_string(), &hosts.len().to_string(), &plugins.len().to_string(), &crate::activity::format_bytes(bytes)],
            ));
        } else {
            privacy.note(format!(
                "This session: {allowed} allowed, {blocked} blocked across {} and {} ({}). Only hosts and counts stay in memory, never URLs or content.",
                plural(hosts.len(), "host", "hosts"),
                plural(plugins.len(), "plugin", "plugins"),
                crate::activity::format_bytes(bytes)
            ));
        }
        let mut shown = activity;
        shown.sort_by(|a, b| (b.allowed + b.blocked).cmp(&(a.allowed + a.blocked)).then_with(|| a.plugin.cmp(&b.plugin)).then_with(|| a.host.cmp(&b.host)));
        for entry in shown.iter().take(8) {
            privacy.note(lang.render(
                "{0} -> {1}: {2} allowed, {3} blocked, {4}",
                &[&entry.plugin, &entry.host, &entry.allowed.to_string(), &entry.blocked.to_string(), &crate::activity::format_bytes(entry.bytes)],
            ));
        }
        if shown.len() > 8 {
            privacy.note(lang.render("and {0} more plugin-host pairs.", &[&(shown.len() - 8).to_string()]));
        }
        privacy.button("Clear network activity", "Forget these hosts and counts until Discord restarts.", button("Clear", Action::ClearNetworkActivity));
    }
    use crate::privacy_data::Purge;
    if let Some(purge) = &view.privacy_confirmation {
        privacy.note(match purge {
            Purge::Storage => "Permanently remove every plugin's local storage on restart, including cached profiles and logged messages. Settings remain.".into(),
            Purge::PluginStorage(id) => lang.render("Permanently remove saved storage for {0} on restart. Other plugins and all settings remain.", &[id]),
            Purge::Logs => "Permanently remove Endcord's current and rotated logs on restart. New logs will be created during the next session.".into(),
            Purge::LegacyBackups => "Permanently remove old installer backup folders on restart. The current installation and update rollback are kept.".into(),
            Purge::All => "Permanently remove Endcord settings, plugins, storage, snapshots, logs, caches and old backups on restart. Discord and Endcord binaries stay installed.".into(),
        });
        privacy.button(
            "Confirm permanent deletion",
            "Discord will be restarted before any files are removed.",
            button("Delete and restart", Action::PrivacyConfirm(purge.clone())),
        );
        privacy.button("Keep data", "Cancel the deletion", button("Cancel", Action::PrivacyCancel));
    } else {
        match crate::privacy_data::stored_plugins(paths) {
            Ok(plugins) if plugins.is_empty() => privacy.note("No plugin storage files on disk."),
            Ok(plugins) => {
                privacy.note("Saved plugin storage (file size and last write, not contents). Enabled plugins may create new storage after restart.");
                for plugin in plugins {
                    let bytes = crate::activity::format_bytes(plugin.bytes);
                    let modified = plugin.modified_at.map(|at| ago(at, lang)).unwrap_or_else(|| lang.text("unknown").into());
                    privacy.button(
                        plugin.id.clone(),
                        lang.render("{0}, last written {1}", &[&bytes, &modified]),
                        button("Clear", Action::PrivacyRequest(Purge::PluginStorage(plugin.id))),
                    );
                }
            }
            Err(_) => privacy.note("Could not inspect plugin storage safely."),
        }
        privacy.button(
            "Clear plugin storage",
            "Remove locally saved plugin data, including message history and profile caches.",
            button("Clear", Action::PrivacyRequest(Purge::Storage)),
        );
        privacy.button("Clear logs", "Remove current and rotated logs on restart.", button("Clear", Action::PrivacyRequest(Purge::Logs)));
        match crate::privacy_data::legacy_backups(paths) {
            Ok(backups) if !backups.is_empty() => privacy.button(
                "Remove legacy installer backups",
                format!("{}; the active update rollback is kept.", plural(backups.len(), "old backup", "old backups")),
                button("Delete", Action::PrivacyRequest(Purge::LegacyBackups)),
            ),
            Err(_) => privacy.note("Could not inspect legacy installer backups safely."),
            _ => {}
        }
        privacy.button(
            "Delete Endcord data",
            "Reset local Endcord data and remove old backups. This cannot be undone.",
            button("Delete", Action::PrivacyRequest(Purge::All)),
        );
    }

    let mut developer = Section::new("Developer");
    developer.switch(Action::DebugLog, "Debug logging", "Logs event metadata and request decisions, not messages or URLs", config.debug_log);
    #[cfg(windows)]
    developer.switch(Action::CrashProbe, "Crash probe", "Logs where Discord crashes. Takes effect after a relaunch.", config.crash_probe);
    developer.button("Log", "Inspect the local log; old logs may contain private content. Do not share raw logs.", button("Open", Action::Open(Place::Log)));
    if fs::symlink_metadata(paths.logs()).is_ok_and(|meta| meta.is_dir()) {
        for (label, path) in [("Current log", paths.log()), ("Previous log", paths.log().with_extension("old.log"))] {
            if let Ok(meta) = fs::symlink_metadata(path)
                && meta.is_file()
            {
                developer.note(format!("{}: {}", lang.text(label), crate::activity::format_bytes(meta.len())));
            }
        }
    }
    developer.button("Reload plugins", "Reads every plugin file again", button("Reload", Action::Reload));
    developer.button("Clear cache", "Rescans Discord's code on the next start", button("Clear", Action::ClearCache));
    if let Some(report) = &view.diagnostic_preview {
        for line in report.lines() {
            developer.note(line);
        }
        developer.button("Copy reviewed report", "Only the preview above will be copied.", button("Copy", Action::CopyDiagnostics));
        developer.button("Close preview", "", button("Close", Action::CloseDiagnostics));
    } else {
        developer.button(
            "Preview diagnostics",
            "Review a bug report containing versions, hooks and plugin health, without raw logs or error details.",
            button("Preview", Action::PreviewDiagnostics),
        );
    }
    if let Some(status) = status.as_ref().filter(|status| status.state == "running") {
        developer.note(start_cost(status, lang));
    }

    let mut trouble = Section::new("Troubleshooting");
    trouble.button("Safe mode", "Restarts Discord without Endcord", button("Restart", Action::Relaunch { plain: true }));
    for snapshot in crate::snapshot::list(paths).into_iter().take(SNAPSHOTS_SHOWN) {
        let kind = match snapshot.kind.as_str() {
            "daily" => "Daily",
            "profile" => "Before switching profiles",
            "restore" => "Before restoring",
            "pack" => "Before adding a pack",
            _ => "Saved",
        };
        let on = plural(snapshot.plugins_on(), "plugin", "plugins");
        trouble.button(
            format!("{}, {}", lang.text(kind), ago(snapshot.at, lang)),
            if lang == crate::i18n::Language::En {
                format!("{on} on (settings unchanged)")
            } else {
                lang.render("Enabled plugins: {0} (settings unchanged)", &[&snapshot.plugins_on().to_string()])
            },
            button("Restore", Action::RestoreSnapshot(snapshot.at)),
        );
    }

    let mut about = Section::new("About");
    about.button("Endcord server", "Help, news and CustomProfile sharing", Button { label: "Join".into(), action: Action::Open(Place::Server), primary: true });
    about.button("Source code", "", button("GitHub", Action::Open(Place::Source)));
    if let Some(fingerprint) = status.as_ref().map(|status| status.discord.fingerprint.as_str()).filter(|fingerprint| !fingerprint.is_empty()) {
        if crate::TESTED_BUILDS.contains(&fingerprint) {
            about.note(lang.render("Discord build {0}, tested with this Endcord", &[fingerprint]));
        } else {
            about.note(format!("Discord build {fingerprint} is newer than this Endcord was tested on. endcord-check lists what works on it."));
        }
    }

    let mut blocks: Vec<Block> = held_block(status.as_ref(), lang).into_iter().collect();
    blocks.extend(guard_block(paths, status.as_ref(), lang));
    blocks.extend(health_block(status.as_ref(), lang));
    blocks.extend([
        Block::Section(general),
        Block::Section(privacy),
        Block::Section(files),
        Block::Section(developer),
        Block::Section(trouble),
        Block::Section(about),
    ]);
    Page { header, blocks }
}

/// The first letters of a name's words, lowercase: "Message Logger" is "ml"
fn initials(name: &str) -> String {
    name.split_whitespace().filter_map(|word| word.chars().next()).flat_map(char::to_lowercase).collect()
}

/// Whether every word of the query is found in a plugin's name, initials, id, description or tags, or, from three
/// letters on, its settings' descriptions. Ignores case.
fn matches_localized(language: crate::i18n::Language, query: &str, id: &str, name: &str, meta: Option<&PluginMeta>) -> bool {
    let query = searchable(query.trim(), language);
    if query.is_empty() {
        return true;
    }
    // Keep exact searches for legacy unspaced names without adding spurious short substring matches.
    if query == id.replace('-', "") {
        return true;
    }
    let mut text = format!("{} {} {}", searchable(name, language), id, initials(name));
    if let Some(meta) = meta {
        text.push(' ');
        text.push_str(&searchable(&meta.description, language));
        text.push(' ');
        text.push_str(&searchable(language.text(&meta.description), language));
        for tag in &meta.tags {
            text.push(' ');
            text.push_str(&searchable(tag, language));
            text.push(' ');
            text.push_str(&searchable(language.text(tag), language));
        }
        if query.chars().count() >= 3 {
            for setting in meta.settings.as_object().into_iter().flat_map(|settings| settings.values()) {
                if let Some(description) = setting.get("description").and_then(Value::as_str) {
                    text.push(' ');
                    text.push_str(&searchable(description, language));
                    text.push(' ');
                    text.push_str(&searchable(language.text(description), language));
                }
            }
        }
    }
    query.split_whitespace().all(|word| text.contains(word))
}

/// Tags shown as badges instead of in the tag filter
const MARKS: [&str; 2] = ["popular", "new"];

/// Plugin cards two to a row, popular first, then by name, so toggling a plugin doesn't move it
fn plugins(paths: &Paths, catalog: &Catalog, view: &View, config: &Config) -> Page {
    let rows = tab::plugin_rows_with_config(paths, config);
    let has_tag = |id: &str, tag: &str| catalog.get(id).is_some_and(|meta| meta.tags.iter().any(|t| t.eq_ignore_ascii_case(tag)));
    let name_of =
        |row: &tab::PluginRow| catalog.get(&row.id).map(|meta| meta.name.clone()).filter(|name| !name.is_empty()).unwrap_or_else(|| prettify(&row.id));

    let total = rows.len();
    let enabled = rows.iter().filter(|row| row.enabled).count();
    let fresh = rows.iter().filter(|row| has_tag(&row.id, "new")).count();
    let yours = rows.iter().any(|row| !row.builtin);
    let count = |label: &str, value: usize, which: Filter| Button {
        label: format!("{label} {value}"),
        // Picking the active count again shows every plugin
        action: Action::Filter(if view.filter == which { Filter::All } else { which }),
        primary: view.filter == which,
    };
    let mut counts = vec![count("All", total, Filter::All), count("Enabled", enabled, Filter::Enabled), count("Disabled", total - enabled, Filter::Disabled)];
    if fresh > 0 {
        counts.push(count("New", fresh, Filter::New));
    }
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
    // A picked tag stays listed even when no plugin has it any more, so it can be unpicked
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
        text: if view.tags.is_empty() { "Filter by tags".into() } else { view.tags.iter().map(|tag| config.language.text(tag)).collect::<Vec<_>>().join(", ") },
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
            placeholder: "Search plugins and settings…".into(), query: view.query.clone(), active: view.searching, clear: !view.query.is_empty()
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
        .filter(|(_, name, row)| matches_localized(config.language, &view.query, &row.id, name, catalog.get(&row.id)))
        .collect();
    listed.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));

    let mut popup = None;
    let mut cards = Vec::with_capacity(listed.len());
    for (index, (popular, name, row)) in listed.into_iter().enumerate() {
        let meta = catalog.get(&row.id).filter(|meta| row.builtin || (row.enabled && meta.source_hash == row.approval_hash));
        let platform_reason = tab::plugin_platform_reason(&row.id);
        let permission_pending = !row.builtin
            && row.enabled
            && meta
                .is_some_and(|meta| !config.permissions_approved(&row.id, &meta.permissions) || !config.network_hosts_approved(&row.id, &meta.network_hosts));
        let mut tags = Vec::new();
        if permission_pending {
            tags.push(line("Review permissions", Tone::Warning));
        }
        if platform_reason.is_some() {
            tags.push(line("Unavailable", Tone::Warning));
        }
        if row.approval_hash.is_some() && !row.enabled {
            tags.push(line("Review source", Tone::Warning));
        }
        let warning = meta.and_then(|m| m.warning.as_deref()).or(match row.id.as_str() {
            "fake-mute" | "fake-nitro" => Some("This plugin can violate Discord's terms and put your account at risk."),
            _ => None,
        });
        if warning.is_some() {
            tags.push(line(if matches!(row.id.as_str(), "fake-mute" | "fake-nitro") { "Account risk" } else { "Notice" }, Tone::Warning));
        }
        if popular {
            tags.push(line("Popular", Tone::Muted));
        }
        if has_tag(&row.id, "new") {
            tags.push(line("New", Tone::Good));
        }
        if !row.builtin {
            tags.push(line("Yours", Tone::Muted));
        }
        let open = view.settings.as_deref() == Some(row.id.as_str());
        if open && let Some(meta) = meta {
            let mut options = Section::new("");
            if let Some(reason) = platform_reason {
                options.note(reason);
            }
            if permission_pending && let Some(hash) = row.approval_hash.as_ref() {
                options.button(
                    "Requested permissions",
                    "Review the listed capabilities and exact HTTPS hosts. The plugin has not been started.",
                    button(
                        "Allow and start",
                        Action::PluginPermissions {
                            id: row.id.clone(),
                            hash: hash.clone(),
                            permissions: meta.permissions.clone(),
                            network_hosts: meta.network_hosts.clone(),
                        },
                    ),
                );
            } else {
                plugin_options(&mut options, paths, &row.id, meta, view);
            }
            let conflicts: Vec<String> =
                conflicts_of(catalog, &row.id).iter().map(|other| catalog.get(other).map_or_else(|| prettify(other), |meta| meta.name.clone())).collect();
            if !conflicts.is_empty() {
                options.note(config.language.render("Doesn't combine with {0}. Turning it on turns that off.", &[&conflicts.join(", ")]));
            }
            popup = Some(Box::new(Popup {
                card: index,
                title: name.clone(),
                description: meta.description.clone(),
                close: Action::Settings(None),
                permissions: meta
                    .permissions
                    .iter()
                    .map(|name| {
                        if !row.builtin && name == "net" && !meta.network_hosts.is_empty() {
                            "Can send HTTPS requests to the listed hosts only".into()
                        } else {
                            permission_label(&row.id, name)
                        }
                    })
                    .chain(meta.network_hosts.iter().filter(|_| !row.builtin).map(|host| format!("HTTPS host: {host}")))
                    .collect(),
                warning: meta.warning.clone(),
                items: options.items,
            }));
        }
        let mut description = meta.map(|meta| config.language.text(&meta.description).to_owned()).unwrap_or_default();
        if let Some(hash) = row.approval_hash.as_ref()
            && !row.enabled
        {
            description =
                format!("{} {hash}", config.language.text("Review the plugin file and its permissions before enabling. Turning it on approves this SHA-256:"));
        }
        if permission_pending {
            description = format!("{} {description}", config.language.text("Not running until you review permissions in its settings."));
        }
        if let Some(reason) = platform_reason {
            description = reason.to_owned();
        }
        if let Some(warning) = warning {
            description = format!("{} {description}", config.language.text(warning));
        }
        cards.push(Card::Plugin {
            action: row
                .approval_hash
                .as_ref()
                .map_or_else(|| Action::Plugin(row.id.clone()), |hash| Action::PluginSource { id: row.id.clone(), hash: hash.clone() }),
            name,
            description,
            on: row.enabled,
            tags,
            // The open plugin's gear closes its settings
            settings: has_panel(meta).then(|| Action::Settings((!open).then(|| row.id.clone()))),
        });
    }
    let block = if cards.is_empty() {
        let mut empty = Section::new("");
        let query = view.query.trim();
        empty.title = "No results".into();
        empty.note(if query.is_empty() {
            "No plugins match these filters. Try removing a tag or selecting Show all.".to_owned()
        } else {
            config.language.text("No plugins match \"{query}\". Try another name or change the filters.").replace("{query}", query)
        });
        Block::Section(empty)
    } else {
        let title = if !view.query.trim().is_empty() || view.filter != Filter::All || !view.tags.is_empty() {
            config.language.results(cards.len())
        } else {
            String::new()
        };
        Block::Grid(Grid { title, columns: 2, cards, popup })
    };
    let mut blocks: Vec<Block> = restart_block(catalog, view, config.language).into_iter().collect();
    blocks.push(search);
    blocks.push(block);
    Page { header, blocks }
}

/// The plugin the Custom Profile page edits
pub const PROFILE_PLUGIN: &str = "custom-profile";

/// CustomProfile's `page: "profile"` settings, grouped by section in declared order, with its page buttons in the
/// header. Changes are held unsaved until Save, like Endcord's Custom Profile window, and apply without a restart. A
/// Save card at the bottom saves too, and Reset loads the defaults to be saved the same way.
fn profile(paths: &Paths, catalog: &Catalog, view: &View, config: &Config) -> Page {
    let language = config.language;
    let meta = catalog.get(PROFILE_PLUGIN);
    let enabled = tab::plugin_rows_with_config(paths, config).iter().any(|row| row.id == PROFILE_PLUGIN && row.enabled);
    let unsaved = view.has_unsaved(PROFILE_PLUGIN);
    let status = if unsaved {
        Some(line("Unsaved changes", Tone::Warning))
    } else if !enabled {
        Some(line("CustomProfile is off", Tone::Bad))
    } else if view.saved {
        Some(line("Saved", Tone::Good))
    } else {
        None
    };
    let mut header = Header {
        title: "Custom Profile".into(),
        subtitle: "Share your profile in #profiles to make it visible to other Endcord users.".into(),
        status,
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
        // Only Save is filled while there are unsaved changes
        let primary = action.get("primary").and_then(Value::as_bool).unwrap_or(false) && !unsaved;
        let pressed = Action::PluginAction { plugin: PROFILE_PLUGIN.into(), key: key.clone() };
        // Share and the like save pending changes first
        let pressed = if action.get("saves").and_then(Value::as_bool) == Some(true) { Action::Draft(Box::new(pressed)) } else { pressed };
        header.buttons.push(Button { label, action: pressed, primary });
    }
    let keys: Vec<String> =
        meta.settings.as_object().into_iter().flatten().filter(|(_, setting)| page_of(setting) == Some("profile")).map(|(key, _)| key.clone()).collect();
    header.buttons.push(button("Reset", Action::Draft(Box::new(Action::Reset { plugin: PROFILE_PLUGIN.into(), keys }))));

    let mut blocks: Vec<Block> = restart_block(catalog, view, language).into_iter().collect();
    if !enabled {
        let mut off = Section::new("");
        off.switch(Action::Plugin(PROFILE_PLUGIN.into()), "CustomProfile", "Turn on to show this profile", false);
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
        let item = setting_item(PROFILE_PLUGIN, key, setting, &value, view, u16::try_from(index).ok().map(|index| (index, language)), true);
        if let Some(section) = sections.last_mut() {
            section.items.push(item);
        }
    }
    blocks.extend(sections.into_iter().map(Block::Section));
    if unsaved {
        let mut end = Section::new("");
        end.items.push(Item::Warning { title: "Unsaved changes".into(), text: "Save to apply them. No restart needed.".into(), button: save() });
        blocks.push(Block::Section(end));
    }
    Page { header, blocks }
}

/// Declarative plugin pages use the same verified native section, input, button and dropdown builders as Custom Profile.
/// The plugin's own page names are never routes into Discord's sidebar or another plugin.
struct LayoutRender<'a> {
    language: crate::i18n::Language,
    id: &'a str,
    meta: &'a PluginMeta,
    view: &'a View,
    values: &'a Map<String, Value>,
    pages: &'a [String],
    page: &'a str,
    enabled: bool,
    unsaved: bool,
    sections: Vec<Section>,
}

impl LayoutRender<'_> {
    fn flush(&mut self, section: &mut Section) {
        if !section.items.is_empty() {
            self.sections.push(std::mem::take(section));
        }
    }

    fn value(&self, key: &str, setting: &Value) -> Value {
        self.view
            .unsaved_value(self.id, key)
            .map(|value| if value.is_null() { setting.get("default").cloned().unwrap_or(Value::Null) } else { value.clone() })
            .unwrap_or_else(|| self.values.get(key).cloned().unwrap_or(Value::Null))
    }

    fn action_button(&self, key: &str) -> Option<Button> {
        let action = self.meta.actions.get(key)?;
        let label = action.get("label").and_then(Value::as_str).filter(|text| !text.is_empty()).map(str::to_owned).unwrap_or_else(|| prettify(key));
        let pressed = if let Some(target) = action.get("opens").and_then(Value::as_str).filter(|target| !target.is_empty()) {
            if target == self.page || !self.pages.iter().any(|name| name == target) {
                return None;
            }
            plugin_page_action(self.id, target)
        } else if self.enabled {
            let pressed = Action::PluginAction { plugin: self.id.to_owned(), key: key.to_owned() };
            if action.get("saves").and_then(Value::as_bool) == Some(true) { Action::Draft(Box::new(pressed)) } else { pressed }
        } else {
            return None;
        };
        let primary = !self.unsaved && action.get("primary").and_then(Value::as_bool) == Some(true);
        Some(Button { label, action: pressed, primary })
    }

    fn nodes(&mut self, nodes: &[crate::plugin_ui::Node], section: &mut Section) {
        use crate::plugin_ui::{Node, NoticeStyle};
        let tone = |style: NoticeStyle| match style {
            NoticeStyle::Info => Tone::Brand,
            NoticeStyle::Success => Tone::Good,
            NoticeStyle::Warning => Tone::Warning,
            NoticeStyle::Error => Tone::Bad,
        };

        for node in nodes {
            let item = match node {
                Node::Heading { text } => Item::Static { line: line(text, Tone::Plain), strong: true },
                Node::Text { text } => Item::Static { line: line(text, Tone::Muted), strong: false },
                Node::Code { text } => Item::Static { line: line(text, Tone::Plain), strong: true },
                Node::Notice { text, style } => Item::Static { line: line(text, tone(style.unwrap_or(NoticeStyle::Warning))), strong: false },
                Node::Badge { text, style } => Item::Static { line: line(text, tone(style.unwrap_or(NoticeStyle::Info))), strong: true },
                Node::List { items, ordered } => {
                    for (index, text) in items.iter().enumerate() {
                        let marker = if *ordered { format!("{}.", index + 1) } else { "•".to_owned() };
                        section.items.push(Item::Static { line: line(format!("{marker} {}", self.language.text(text)), Tone::Plain), strong: false });
                    }
                    continue;
                }
                Node::KeyValue { rows } => {
                    section.items.extend(rows.iter().map(|row| Item::KeyValue { key: row.key.clone(), value: self.language.text(&row.value).to_owned() }));
                    continue;
                }
                Node::Card { title, nodes } => {
                    self.flush(section);
                    let mut group = Section::new(title);
                    self.nodes(nodes, &mut group);
                    self.flush(&mut group);
                    continue;
                }
                Node::Setting { key } => {
                    let Some((index, (_, setting))) = ordered(&self.meta.settings).into_iter().enumerate().find(|(_, (name, _))| *name == key) else {
                        continue;
                    };
                    let value = self.value(key, setting);
                    setting_item(self.id, key, setting, &value, self.view, u16::try_from(index).ok().map(|index| (index, self.language)), true)
                }
                Node::Stepper { key, step } => {
                    let Some(setting) = self.meta.settings.get(key) else { continue };
                    let Some((min, max, default)) = crate::plugin_ui::stepper_bounds(setting, *step) else { continue };
                    let value = self.value(key, setting).as_f64().filter(|value| *value >= min && *value <= max).unwrap_or(default);
                    let choices = [(format!("-{step}"), (value - f64::from(*step)).max(min)), (format!("+{step}"), (value + f64::from(*step)).min(max))]
                        .into_iter()
                        .filter(|(_, next)| *next != value)
                        .map(|(label, next)| {
                            let next = if next.fract() == 0.0 { serde_json::json!(next as i64) } else { serde_json::json!(next) };
                            button(label, Action::Draft(Box::new(Action::Choice { plugin: self.id.into(), key: key.clone(), value: next })))
                        })
                        .collect();
                    let label = setting.get("description").and_then(Value::as_str).filter(|text| !text.is_empty()).map_or_else(|| prettify(key), str::to_owned);
                    Item::Choices { label, description: format!("Current: {value} (min {min}, max {max})"), choices }
                }
                Node::Button { key } => {
                    let Some(button) = self.action_button(key) else { continue };
                    let description = self.meta.actions.get(key).and_then(|action| action.get("description")).and_then(Value::as_str).unwrap_or_default();
                    Item::Button { label: button.label.clone(), description: description.into(), button }
                }
                Node::ButtonGroup { label, keys } => {
                    let choices: Vec<Button> = keys.iter().filter_map(|key| self.action_button(key)).collect();
                    if choices.is_empty() {
                        continue;
                    }
                    Item::Choices { label: label.clone(), description: String::new(), choices }
                }
            };
            section.items.push(item);
        }
    }
}

fn plugin_page(paths: &Paths, catalog: &Catalog, view: &View, id: &str, page: &str, config: &Config) -> Page {
    let language = config.language;
    let unsaved = view.has_unsaved(id) || view.editing.as_ref().is_some_and(|editing| editing.plugin == id && editing.draft && editing.from != view.draft);
    let mut header = Header {
        title: prettify(id),
        subtitle: prettify(page),
        status: None,
        buttons: vec![button(if unsaved { "Back to plugins (keep drafts)" } else { "Back to plugins" }, Action::ClosePluginPage)],
        filters: Vec::new(),
    };
    let Some(meta) = catalog.get(id).filter(|meta| plugin_settings_allowed(paths, id, meta)) else {
        header.status = Some(line("Plugin settings unavailable", Tone::Warning));
        if unsaved {
            header.buttons.push(button("Discard all drafts", Action::Discard(id.to_owned())));
        }
        return Page { header, blocks: Vec::new() };
    };
    let pages = plugin_pages(id, meta);
    if !pages.iter().any(|name| name == page) {
        header.status = Some(line("This page no longer exists", Tone::Warning));
        if unsaved {
            header.buttons.push(button("Discard all drafts", Action::Discard(id.to_owned())));
        }
        return Page { header, blocks: Vec::new() };
    }
    header.title = if meta.name.is_empty() { prettify(id) } else { meta.name.clone() };
    let layout = plugin_layout(meta);
    let custom = layout.as_ref().and_then(|layout| layout.page(page));
    if let Some(custom) = custom {
        header.subtitle = custom.title.clone();
    }
    let enabled = tab::plugin_rows_with_config(paths, config).iter().any(|row| row.id == id && row.enabled);
    header.status = if unsaved {
        Some(line("Unsaved changes", Tone::Warning))
    } else if !enabled {
        Some(line("Plugin is off. Settings can be edited; actions only run when it's on.", Tone::Muted))
    } else if view.saved {
        Some(line("Saved", Tone::Good))
    } else {
        None
    };
    let save = || Button { label: "Save".into(), action: Action::Save(id.to_owned()), primary: true };
    if unsaved {
        header.buttons.push(save());
        header.buttons.push(button("Discard all drafts", Action::Discard(id.to_owned())));
    }
    if pages.len() > 1 {
        header.filters = pages
            .iter()
            .map(|name| Button {
                label: layout.as_ref().and_then(|layout| layout.page(name)).map_or_else(|| prettify(name), |page| page.title.clone()),
                action: plugin_page_action(id, name),
                primary: name == page,
            })
            .collect();
    }
    for (key, action) in ordered(&meta.actions) {
        if page_of(action) != Some(page) || custom.is_some_and(|custom| custom.contains_button(key)) {
            continue;
        }
        let label = action.get("label").and_then(Value::as_str).filter(|text| !text.is_empty()).map(str::to_owned).unwrap_or_else(|| prettify(key));
        if let Some(target) = action.get("opens").and_then(Value::as_str) {
            if pages.iter().any(|name| name == target) && target != page {
                header.buttons.push(button(label, plugin_page_action(id, target)));
            }
        } else if enabled {
            let pressed = Action::PluginAction { plugin: id.to_owned(), key: key.clone() };
            let primary = !unsaved && action.get("primary").and_then(Value::as_bool) == Some(true);
            let action = if action.get("saves").and_then(Value::as_bool) == Some(true) { Action::Draft(Box::new(pressed)) } else { pressed };
            header.buttons.push(Button { label, action, primary });
        }
    }
    let keys: Vec<String> = ordered(&meta.settings).into_iter().filter(|(_, s)| page_of(s) == Some(page)).map(|(key, _)| key.clone()).collect();
    if !keys.is_empty() {
        header.buttons.push(button("Reset this page", Action::Draft(Box::new(Action::Reset { plugin: id.to_owned(), keys }))));
    }
    let values = setting_values(paths, id, &meta.settings);
    let mut sections: Vec<Section> = Vec::new();
    if let Some(custom) = custom {
        let mut renderer = LayoutRender { language, id, meta, view, values: &values, pages: &pages, page, enabled, unsaved, sections: Vec::new() };
        let mut section = Section::new("");
        renderer.nodes(&custom.nodes, &mut section);
        renderer.flush(&mut section);
        sections = renderer.sections;
    } else {
        for (index, (key, setting)) in ordered(&meta.settings).into_iter().enumerate() {
            if page_of(setting) != Some(page) {
                continue;
            }
            let section = setting.get("section").and_then(Value::as_str).unwrap_or_default();
            let group = sections.iter().position(|current| current.title == section).unwrap_or_else(|| {
                sections.push(Section::new(section));
                sections.len() - 1
            });
            let value = match view.unsaved_value(id, key) {
                Some(value) if value.is_null() => setting.get("default").cloned().unwrap_or(Value::Null),
                Some(value) => value.clone(),
                None => values.get(key).cloned().unwrap_or(Value::Null),
            };
            sections[group].items.push(setting_item(id, key, setting, &value, view, u16::try_from(index).ok().map(|index| (index, language)), true));
        }
    }
    let mut blocks: Vec<Block> = restart_block(catalog, view, language).into_iter().collect();
    blocks.extend(sections.into_iter().map(Block::Section));
    if unsaved {
        let mut section = Section::new("");
        section.items.push(Item::Warning { title: "Unsaved changes".into(), text: "Save applies changes across this plugin's pages.".into(), button: save() });
        blocks.push(Block::Section(section));
    }
    Page { header, blocks }
}

fn updater(paths: &Paths, version: &str, config: &Config) -> Page {
    let check = update::load_check(paths);
    let status = match &check {
        // A check from before this version was installed may still say available, so compare versions
        Some(check) if check.available && check.latest.as_deref().is_some_and(|latest| update::is_newer(latest, version)) => {
            line(config.language.render("{0} is ready to install", &[check.latest.as_deref().unwrap_or_default()]), Tone::Brand)
        }
        Some(check) if check.problem.is_some() => line(config.language.render("Failed {0}", &[&ago(check.checked_at, config.language)]), Tone::Bad),
        Some(check) => line(config.language.render("Up to date · checked {0}", &[&ago(check.checked_at, config.language)]), Tone::Good),
        None => line("Not checked yet", Tone::Muted),
    };
    let header = Header {
        title: "Updater".into(),
        subtitle: format!("{NAME} v{version}"),
        status: Some(status),
        buttons: vec![
            Button { label: "Check for updates".into(), action: Action::CheckUpdates, primary: true },
            button("What's new", Action::Open(Place::Releases)),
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
        updates.note(config.language.render("v{0} installs when Discord restarts", &[&staged.version]));
    }
    if let Some(skipped) = &config.skip_version {
        updates.note(
            config.language.render(
                "v{0} is skipped since you went back from it. Newer releases install as usual once updates are on.",
                &[skipped.trim_start_matches('v')],
            ),
        );
    }
    if let Some(previous) = update::previous(paths) {
        updates.button(
            config.language.render("Go back to v{0}", &[&previous.version]),
            "If this version broke something. Discord restarts on it.",
            button("Go back", Action::RollBack),
        );
    }
    Page { header, blocks: vec![Block::Section(updates), Block::Section(safety(paths, version, config.language))] }
}

/// What protects updates, each from a check that ran. None reads as passed before it has (Electron Endcord's ADR 0005).
fn safety(paths: &Paths, version: &str, lang: crate::i18n::Language) -> Section {
    let mut section = Section::new("Safety");
    section.note(if update::SIGNING_KEYS.is_empty() {
        "Signature: waiting. No release key is set up yet, so updates are checked against the release's SHA256SUMS only".to_owned()
    } else {
        "Signature: every update must be signed with Endcord's release key, or nothing is installed".to_owned()
    });
    section.note(match update::integrity(paths).filter(|integrity| integrity.version.trim_start_matches('v') == version.trim_start_matches('v')) {
        Some(integrity) => match integrity.changed {
            None => {
                lang.render("Installed files: checked, they match the v{0} release ({1})", &[version.trim_start_matches('v'), &ago(integrity.checked_at, lang)])
            }
            Some(file) => lang.render("Installed files: failed. {0} changed after the update put it in. Reinstall Endcord", &[&file]),
        },
        None => "Installed files: waiting. They're checked from the first update on".to_owned(),
    });
    section.note(match update::previous(paths) {
        Some(previous) => lang.render(
            "Going back: v{0} is kept for the button above, and comes back on its own if an update keeps closing early",
            &[previous.version.trim_start_matches('v')],
        ),
        None => "Going back: waiting. The first update keeps the version it replaces".to_owned(),
    });
    section
}

/// The page for `page`: `overview`, `plugins`, `profile` or `updates`
pub fn build(paths: &Paths, page: &str, catalog: &Catalog, version: &str, view: &View) -> Page {
    build_with_config(paths, page, catalog, version, view, &Config::load(paths))
}

pub fn build_with_config(paths: &Paths, page: &str, catalog: &Catalog, version: &str, view: &View, config: &Config) -> Page {
    let language = config.language;
    let mut result = match page {
        "plugins" => match view.plugin_page.as_ref() {
            Some((id, page)) => plugin_page(paths, catalog, view, id, page, config),
            None => plugins(paths, catalog, view, config),
        },
        "updates" => updater(paths, version, config),
        "profile" => profile(paths, catalog, view, config),
        _ => endcord(paths, version, view, config),
    };
    language.translate(&mut result);
    result
}

fn searchable(text: &str, language: crate::i18n::Language) -> String {
    if language == crate::i18n::Language::Tr {
        return text.to_lowercase().replace('\u{307}', "").replace('ı', "i");
    }
    text.to_lowercase()
}

/// Carries out a switch (`on` is its new state) or a button (`on` is true) and returns what the loader still has to do.
/// Any control but the search box stops typing into it, and any but a drop-down's own controls closes the open
/// drop-down. An action inside [`Action::Draft`] is held unsaved in `view` instead of written.
pub fn act(paths: &Paths, action: &Action, on: bool, view: &mut View) -> io::Result<Option<Effect>> {
    act_in(paths, &Catalog::new(), action, on, view)
}

fn settings_owner<'a>(action: &'a Action, view: &'a View) -> Option<&'a str> {
    match action {
        Action::Draft(inner) => settings_owner(inner, view),
        Action::Flag { plugin, .. }
        | Action::Choice { plugin, .. }
        | Action::Edit { plugin, .. }
        | Action::Picker { plugin, .. }
        | Action::Pick { plugin, .. }
        | Action::Hue { plugin, .. }
        | Action::Part { plugin, .. }
        | Action::Reset { plugin, .. }
        | Action::Save(plugin)
        | Action::PluginAction { plugin, .. } => Some(plugin),
        Action::PickerMode | Action::Dropper => view.picker.as_ref().map(|picker| picker.plugin.as_str()),
        _ => None,
    }
}

/// [`act`] with what the loaded plugins declared, so turning one on turns off those it conflicts with
pub fn act_in(paths: &Paths, catalog: &Catalog, action: &Action, on: bool, view: &mut View) -> io::Result<Option<Effect>> {
    // A cached page must not keep controls alive after a plugin's source or permissions have been revoked.
    if let Some((id, _)) = view.plugin_page.as_ref()
        && settings_owner(action, view) == Some(id.as_str())
    {
        if !catalog.get(id).is_some_and(|meta| plugin_settings_allowed(paths, id, meta)) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the plugin's page is unavailable"));
        }
        let inner = match action {
            Action::Draft(inner) => inner.as_ref(),
            action => action,
        };
        if matches!(inner, Action::PluginAction { .. }) && !tab::plugin_rows(paths).iter().any(|row| row.id == *id && row.enabled) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the plugin is off"));
        }
    }
    if let Action::PluginPage { plugin, page } = action
        && on
        && !catalog.get(plugin).is_some_and(|meta| plugin_settings_allowed(paths, plugin, meta) && plugin_pages(plugin, meta).contains(page))
    {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the plugin's page is unavailable"));
    }
    if let Action::PluginPermissions { id, hash, permissions, network_hosts } = action
        && on
        && catalog
            .get(id)
            .is_none_or(|meta| meta.source_hash.as_ref() != Some(hash) || &meta.permissions != permissions || &meta.network_hosts != network_hosts)
    {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the plugin's permission declaration changed; review again"));
    }
    if let Action::Plugin(id) | Action::PluginSource { id, .. } = action
        && on
    {
        if let Some(reason) = tab::plugin_platform_reason(id) {
            return Err(io::Error::new(io::ErrorKind::Unsupported, reason));
        }
        let config = Config::load(paths);
        for other in conflicts_of(catalog, id).into_iter().filter(|other| config.enabled(other)) {
            note_change(view, &other, None);
            tab::set_plugin(paths, &other, false)?;
        }
    }
    act_inner(paths, action, on, view)
}

fn act_inner(paths: &Paths, action: &Action, on: bool, view: &mut View) -> io::Result<Option<Effect>> {
    let (action, draft) = match action {
        Action::Draft(inner) => (inner.as_ref(), true),
        other => (other, false),
    };
    if !matches!(action, Action::PrivacyRequest(_) | Action::PrivacyConfirm(_) | Action::PrivacyCancel) {
        view.privacy_confirmation = None;
    }
    if !matches!(action, Action::PreviewDiagnostics | Action::CopyDiagnostics | Action::CloseDiagnostics) {
        view.diagnostic_preview = None;
    }
    if *action != Action::Search {
        view.searching = false;
    }
    // Any other control ends typing into a setting and keeps the text, like a field losing focus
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
        Action::PluginSource { id, hash } => {
            note_change(view, id, None);
            tab::set_plugin_source(paths, id, hash, on).map(|()| None)
        }
        Action::PluginPermissions { id, hash, permissions, network_hosts } if on => {
            tab::set_plugin_capabilities(paths, id, hash, permissions, network_hosts).map(|()| None)
        }
        Action::PluginPermissions { .. } => Ok(None),
        Action::Flag { plugin, key } => write(paths, view, plugin, key, Value::Bool(on), draft).map(|()| None),
        Action::Choice { plugin, key, value } if on => {
            write(paths, view, plugin, key, value.clone(), draft)?;
            // The open picker's square follows the picked colour's hue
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
            // Keep saturation and brightness, or use the full hue when nothing is set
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
        Action::Language(language) => {
            if on {
                config_change(&|config| config.language = *language)?;
            }
            Ok(None)
        }
        Action::StartMinimized => config_change(&|config| config.start_minimized = on).map(|()| Some(Effect::Login)),
        Action::DebugLog => config_change(&|config| config.debug_log = on).map(|()| None),
        Action::LogRetention(retention) if on => config_change(&|config| config.log_retention = *retention).map(|()| None),
        Action::SessionOnlyStorage => config_change(&|config| config.session_only_storage = on).map(|()| None),
        Action::CrashProbe => config_change(&|config| config.crash_probe = on).map(|()| None),
        Action::BlockTelemetry => config_change(&|config| config.block_telemetry = on).map(|()| None),
        Action::CleanLinks => config_change(&|config| config.clean_links = on).map(|()| None),
        Action::OfflineMode => config_change(&|config| config.offline_mode = on).map(|()| None),
        Action::ClearNetworkActivity if on => {
            crate::activity::clear();
            Ok(None)
        }
        Action::ClearNetworkActivity => Ok(None),
        Action::Location(location) if on => config_change(&|config| config.settings_location = *location).map(|()| Some(Effect::Location(*location))),
        Action::ClearCache if on => match fs::remove_dir_all(paths.cache()) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(None),
        },
        Action::PrivacyRequest(purge) if on => {
            view.privacy_confirmation = Some(purge.clone());
            Ok(None)
        }
        Action::PrivacyCancel if on => {
            view.privacy_confirmation = None;
            Ok(None)
        }
        Action::PrivacyConfirm(purge) if on && view.privacy_confirmation.as_ref() == Some(purge) => {
            crate::privacy_data::request(paths, purge.clone())?;
            view.privacy_confirmation = None;
            Ok(Some(Effect::Relaunch { plain: false }))
        }
        Action::InstallFromLink if on => Ok(Some(Effect::InstallFromLink)),
        Action::RestoreSnapshot(at) if on => crate::snapshot::restore(paths, *at, now_millis()).map(|()| None),
        Action::RollBack if on => Ok(Some(Effect::RollBack)),
        Action::PreviewDiagnostics if on => {
            view.diagnostic_preview = Some(diagnostics(paths));
            Ok(None)
        }
        Action::CopyDiagnostics if on => Ok(view.diagnostic_preview.take().map(Effect::Copy)),
        Action::CloseDiagnostics if on => {
            view.diagnostic_preview = None;
            Ok(None)
        }
        Action::UpdateLinked if on => Ok(Some(Effect::UpdateLinked)),
        Action::TurnBackOn if on => {
            let fingerprint = Status::load(paths).map(|status| status.discord.fingerprint).filter(|fingerprint| !fingerprint.is_empty());
            guard::turn_back_on(paths, fingerprint.as_deref()).map(|_| None)
        }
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
        Action::Edit { plugin, key, number, multiline, from, min, max } if on => {
            if typing_here {
                return Ok(Some(Effect::Search));
            }
            view.draft = from.clone();
            view.editing = Some(Editing {
                plugin: plugin.clone(),
                key: key.clone(),
                number: *number,
                multiline: *multiline,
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
            view.editing = Some(Editing {
                plugin: plugin.clone(),
                key: key.clone(),
                number: false,
                multiline: false,
                min: None,
                max: None,
                from: from.clone(),
                part: Some(*part),
                draft,
            });
            Ok(Some(Effect::Search))
        }
        Action::PluginAction { plugin, key } if on => {
            // In a draft, pending changes are saved before the plugin gets the press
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
        Action::PluginPage { plugin, page } if on => {
            if view.plugin_page.as_ref().is_none_or(|(id, _)| id != plugin) {
                view.saved = false;
            }
            view.plugin_page = Some((plugin.clone(), page.clone()));
            view.settings = None;
            view.picker = None;
            Ok(None)
        }
        Action::ClosePluginPage if on => {
            view.plugin_page = None;
            view.settings = None;
            view.picker = None;
            Ok(None)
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
        | Action::LogRetention(_)
        | Action::ClearCache
        | Action::PrivacyRequest(_)
        | Action::PrivacyConfirm(_)
        | Action::PrivacyCancel
        | Action::TurnBackOn
        | Action::InstallFromLink
        | Action::RestoreSnapshot(_)
        | Action::RollBack
        | Action::PreviewDiagnostics
        | Action::CopyDiagnostics
        | Action::CloseDiagnostics
        | Action::UpdateLinked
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
        | Action::PluginPage { .. }
        | Action::ClosePluginPage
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

/// Records a plugin toggle (no key) or a written setting for the restart card
fn note_change(view: &mut View, plugin: &str, key: Option<&str>) {
    let change = (plugin.to_owned(), key.map(str::to_owned));
    if !view.changed.contains(&change) {
        view.changed.push(change);
    }
}

/// Writes a setting, or holds it unsaved with `draft`. Null means back to the default.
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

/// Writes a plugin's unsaved changes in one go, leaving out nulls so they fall back to defaults. Returns whether there
/// were any.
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

/// A colour setting's unsaved value if it has one, else the saved one
fn current_color(paths: &Paths, view: &View, plugin: &str, key: &str) -> Option<u32> {
    match view.unsaved_value(plugin, key) {
        Some(value) => value.as_str().and_then(parse_color),
        None => saved_settings(paths, plugin).get(key).and_then(Value::as_str).and_then(parse_color),
    }
}

/// The open picker, if it is this setting's
fn picker_of<'v>(view: &'v mut View, plugin: &str, key: &str) -> Option<&'v mut PickerState> {
    view.picker.as_mut().filter(|state| state.plugin == plugin && state.key == key)
}

/// A colour's hue in whole degrees, 0 to 359
fn hue_of(rgb: u32) -> u16 {
    (rgb_to_hsv(rgb).0.round() as u16) % 360
}

/// The colour with one typed number applied, or None if the text doesn't parse. `hue` stands in for a grey's missing
/// hue.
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

/// A picker number, allowing a trailing `%` or `°`
fn typed_number(text: &str) -> Option<f32> {
    text.trim().trim_end_matches(['%', '°']).trim().parse::<f32>().ok().filter(|number| number.is_finite())
}

/// Resets `keys` to their defaults by removing them from the settings file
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

/// A key typed into the search box or a setting
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    /// Shift+Enter in a multiline field, otherwise the same as Enter
    LineBreak,
    Backspace,
    /// Ctrl+Backspace
    DeleteWord,
    /// Enter, Tab or a click elsewhere. A setting keeps what was typed.
    Done,
    /// Escape. A setting keeps its old value, and a drop-down's search closes the drop-down.
    Cancel,
}

/// The longest query the search box holds
pub const MAX_QUERY: usize = 64;
/// The longest text a setting takes from the keyboard
pub const MAX_DRAFT: usize = 2000;
pub const MAX_MULTILINE_LINES: usize = 20;

/// Applies a key to the setting being typed into, else an open drop-down's search, else the search box. Done saves a
/// setting's text. Returns whether anything changed.
pub fn type_key(paths: &Paths, view: &mut View, key: Key) -> bool {
    let editing = view.editing.is_some();
    let multiline = view.editing.as_ref().is_some_and(|e| e.multiline);
    let finding = !editing && view.finding;
    let (text, most) = if editing {
        (&mut view.draft, MAX_DRAFT)
    } else if finding {
        (&mut view.find, MAX_QUERY)
    } else {
        (&mut view.query, MAX_QUERY)
    };
    match key {
        Key::Char('\n') | Key::LineBreak if multiline => {
            if text.chars().count() >= most || text.split('\n').count() >= MAX_MULTILINE_LINES {
                return false;
            }
            text.push('\n');
        }
        Key::Char(c) if !c.is_control() && text.chars().count() < most => text.push(c),
        Key::Char(_) => return false,
        Key::Backspace => return text.pop().is_some(),
        Key::DeleteWord => {
            // The last space may be several bytes (a no-break or ideographic space)
            let kept = text.trim_end().char_indices().rev().find(|(_, c)| c.is_whitespace()).map_or(0, |(at, c)| at + c.len_utf8());
            if kept == text.len() {
                return false;
            }
            text.truncate(kept);
        }
        Key::Done | Key::LineBreak if editing => _ = save_draft(paths, view),
        Key::Cancel if editing => {
            view.editing = None;
            view.draft.clear();
        }
        Key::Done | Key::LineBreak if finding => view.finding = false,
        Key::Cancel if finding => {
            view.finding = false;
            view.dropdown = None;
            view.find.clear();
        }
        Key::Done | Key::LineBreak | Key::Cancel => view.searching = false,
    }
    true
}

/// Paste every line into a multiline field, but keep the first line for ordinary fields and search boxes.
pub fn paste_text(paths: &Paths, view: &mut View, text: &str) -> bool {
    let text = if view.editing.as_ref().is_some_and(|editing| editing.multiline) { text } else { text.lines().next().unwrap_or_default() };
    let mut changed = false;
    for c in text.chars() {
        changed |= type_key(paths, view, Key::Char(c));
    }
    changed
}

/// Ends typing and writes the text if the setting takes it (numbers must parse). Held unsaved on a page with a Save
/// button.
pub fn save_draft(paths: &Paths, view: &mut View) -> io::Result<()> {
    let Some(editing) = view.editing.take() else { return Ok(()) };
    let draft = std::mem::take(&mut view.draft);
    // Unchanged text writes nothing, or a colour's rounded numbers would nudge it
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
            // Clamp, since the plugin would refuse an out-of-range value and the old one would be lost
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

/// Puts the eyedropper's colour into the open picker's setting and ends the eyedropper. Returns whether a picker was
/// waiting.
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

/// Cancels the eyedropper (Escape)
pub fn stop_dropping(view: &mut View) {
    if let Some(state) = view.picker.as_mut() {
        state.dropping = false;
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{BUILTIN, DiscordBuild, Held, HookStatus};

    fn scratch(name: &str) -> Paths {
        let root = std::env::temp_dir().join(format!("endcord-page-{name}-{}", std::process::id()));
        _ = fs::remove_dir_all(&root);
        Paths::at(root)
    }

    #[test]
    fn language_selector_roundtrip() {
        let paths = scratch("language");
        let mut view = View::default();
        for (index, label) in ["English (English)", "Türkçe (Turkish)", "Русский (Russian)", "Español (Spanish)", "Français (French)"].iter().enumerate()
        {
            let current = build(&paths, "endcord", &Catalog::new(), "1", &view);
            let selector = current.dropdowns().into_iter().find(|d| d.options.iter().any(|b| b.label == *label)).expect("language selector");
            act(&paths, &selector.options[index].action, true, &mut view).unwrap();
            let changed = build(&paths, "endcord", &Catalog::new(), "1", &View::default());
            assert_eq!(changed.dropdown(selector.id).unwrap().text, *label);
            let Block::Section(section) = &changed.blocks[0] else { panic!() };
            assert_eq!(section.title, ["General", "Genel", "Основные", "General", "Général"][index]);
        }
        fs::remove_dir_all(paths.root).unwrap();
    }

    #[test]
    fn localized_search_keeps_the_english_description() {
        let catalog = silent_typing();
        let mut meta = catalog.get("silent-typing").unwrap().clone();
        meta.description = "Hide that you are typing".into();
        for query in ["печатаете", "typing"] {
            assert!(matches_localized(crate::i18n::Language::Ru, query, "example", "Example", Some(&meta)));
        }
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
                ui: Value::Null,
                restart: false,
                permissions: Vec::new(),
                network_hosts: Vec::new(),
                source_hash: None,
                conflicts: Vec::new(),
                warning: None,
            },
        );
        catalog
    }

    fn grid(page: &Page) -> &Grid {
        page.blocks.iter().find_map(|block| if let Block::Grid(grid) = block { Some(grid) } else { None }).expect("a grid of plugins")
    }

    #[cfg(not(windows))]
    #[test]
    fn unavailable_platform_plugins_cannot_be_enabled() {
        let paths = scratch("unavailable_platform");
        let mut view = View::default();
        let catalog = silent_typing();
        for id in ["title", "oneko"] {
            let error = act_in(&paths, &catalog, &Action::Plugin(id.into()), true, &mut view).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::Unsupported);
            assert!(!Config::load(&paths).enabled(id));
        }
        _ = std::fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn third_party_host_review_displays_and_approves_the_exact_manifest() {
        let paths = scratch("network-host-review");
        let source = "// example local plugin source";
        fs::create_dir_all(paths.plugins()).unwrap();
        fs::write(paths.plugins().join("network-plugin.js"), source).unwrap();
        let hash = crate::sha256::hex(source.as_bytes());
        let permissions = vec!["net".into()];
        let hosts = vec!["api.example.com".into(), "other.example.net".into()];
        tab::set_plugin_source(&paths, "network-plugin", &hash, true).unwrap();
        let mut catalog = Catalog::new();
        let meta = PluginMeta {
            name: "Network plugin".into(),
            description: "test".into(),
            permissions: permissions.clone(),
            network_hosts: hosts.clone(),
            source_hash: Some(hash.clone()),
            ..PluginMeta::default()
        };
        catalog.insert("network-plugin".into(), meta.clone());
        let mut view = View { settings: Some("network-plugin".into()), ..View::default() };
        let page = build(&paths, "plugins", &catalog, "0.1.0", &view);
        let popup = grid(&page).popup.as_ref().unwrap();
        assert!(popup.permissions.iter().any(|line| line == "HTTPS host: api.example.com"));
        assert!(popup.permissions.iter().any(|line| line == "HTTPS host: other.example.net"));
        let action =
            Action::PluginPermissions { id: "network-plugin".into(), hash: hash.clone(), permissions: permissions.clone(), network_hosts: hosts.clone() };
        assert!(popup.items.iter().any(|item| matches!(item, Item::Button { button, .. } if button.action == action)));
        assert!(!plugin_settings_allowed(&paths, "network-plugin", &meta));
        act_in(&paths, &catalog, &action, true, &mut view).unwrap();
        assert!(plugin_settings_allowed(&paths, "network-plugin", &meta));
        let mut updated = meta.clone();
        updated.network_hosts.push("new.example.com".into());
        catalog.insert("network-plugin".into(), updated);
        assert!(act_in(&paths, &catalog, &action, true, &mut view).is_err());
        fs::write(paths.plugins().join("network-plugin.js"), "changed").unwrap();
        assert!(!plugin_settings_allowed(&paths, "network-plugin", &meta));
        let _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn turning_a_plugin_on_turns_off_what_it_conflicts_with() {
        let paths = scratch("conflicts");
        let mut catalog = Catalog::new();
        let meta = |name: &str, conflicts: &[&str]| PluginMeta {
            name: name.into(),
            conflicts: conflicts.iter().map(|id| (*id).to_owned()).collect(),
            ..PluginMeta::default()
        };
        catalog.insert("strip".into(), meta("Strip Themes", &[]));
        catalog.insert("fake".into(), meta("Fake Themes", &["strip"]));
        catalog.insert("other".into(), meta("Other", &[]));
        assert_eq!(conflicts_of(&catalog, "strip"), ["fake"], "either side declaring it is enough");
        tab::set_plugin(&paths, "fake", true).unwrap();
        tab::set_plugin(&paths, "other", true).unwrap();
        let mut view = View::default();
        act_in(&paths, &catalog, &Action::Plugin("strip".into()), true, &mut view).unwrap();
        let config = Config::load(&paths);
        assert!(config.enabled("strip") && !config.enabled("fake") && config.enabled("other"));
        // Turning one off leaves the others alone
        act_in(&paths, &catalog, &Action::Plugin("strip".into()), false, &mut view).unwrap();
        assert!(!Config::load(&paths).enabled("fake"));
        _ = std::fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn the_plugins_page_is_a_stable_list_with_popular_plugins_first() {
        let paths = scratch("plugins");
        let catalog = silent_typing();
        let mut view = View::default();
        let page = build(&paths, "plugins", &catalog, "0.1.0", &view);
        assert!(page.header.buttons.is_empty() && page.header.subtitle.is_empty(), "the counts say it all");
        let cards = &grid(&page).cards;
        assert_eq!((grid(&page).columns, cards.len()), (2, BUILTIN.len()));
        let Card::Plugin { action, name, on, tags, settings, .. } = &cards[0] else { panic!() };
        assert_eq!((action, name.as_str(), *on), (&Action::Plugin("silent-typing".into()), "Silent Typing", false), "popular plugins come first");
        assert_eq!(tags, &vec![line("Popular", Tone::Muted)]);
        assert_eq!(settings, &Some(Action::Settings(Some("silent-typing".into()))), "a plugin with settings has a gear");
        assert!(page.switches().iter().any(|(_, label, _, _)| *label == "Message Logger"), "unnamed plugins get a name from their id");
        let counts: Vec<&str> = page.header.filters.iter().map(|count| count.label.as_str()).collect();
        assert_eq!(counts, [format!("All {}", BUILTIN.len()), "Enabled 0".to_owned(), format!("Disabled {}", BUILTIN.len())]);
        assert!(page.header.filters[0].primary && page.header.filters.iter().skip(1).all(|count| !count.primary), "only All is selected");
        assert!(matches!(page.control(0), Some(Control::Button(Action::Filter(Filter::All)))), "the counts come first");
        assert!(matches!(page.control(3), Some(Control::Button(Action::Search))), "then the search box, outside the header");
        assert!(matches!(page.control(4), Some(Control::Toggle(Dropdown { id: DropdownId::Show, .. }))), "then the drop-downs");
        assert!(matches!(page.control(5), Some(Control::Toggle(Dropdown { id: DropdownId::Tags, .. }))));
        assert!(matches!(page.control(6), Some(Control::Button(Action::Settings(Some(_))))), "then a card's gear, left of its switch");
        assert!(matches!(page.control(7), Some(Control::Switch(Action::Plugin(_)))));
        let show = page.dropdown(DropdownId::Show).unwrap();
        assert_eq!((show.text.as_str(), show.placeholder, show.open), ("Show all", false, false));
        let tags = page.dropdown(DropdownId::Tags).unwrap();
        assert_eq!((tags.text.as_str(), tags.placeholder), ("Filter by tags", true));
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
        assert!(page.header.filters[1].primary, "Enabled is the count in use");
        assert_eq!(page.dropdown(DropdownId::Show).unwrap().text, "Show enabled", "the drop-down follows the count");
        assert_eq!(page.header.filters[1].action, Action::Filter(Filter::All), "picked again, it shows every plugin");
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
        assert_eq!(labels, ["Show all", "Show enabled", "Show disabled", "Show new"], "\"Show your plugins\" only when there are some");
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
        assert!(page.notes().any(|note| note.starts_with("No plugins match these filters")), "no plugin is tagged Privacy");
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
        assert_eq!(rows[0].0.len(), 2);
        assert!(matches!(page.control(8), Some(Control::Switch(Action::Plugin(_)))));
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
        let delay = Action::Edit {
            plugin: "silent-typing".into(),
            key: "delay".into(),
            number: true,
            multiline: false,
            from: "5".into(),
            min: Some(0.into()),
            max: Some(60.into()),
        };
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
        let note =
            Action::Edit { plugin: "silent-typing".into(), key: "note".into(), number: false, multiline: false, from: String::new(), min: None, max: None };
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
    fn plugin_pages_have_scoped_navigation_and_keep_drafts_across_tabs() {
        let paths = scratch("plugin-pages");
        let id = "silent-typing";
        let mut catalog = silent_typing();
        let meta = catalog.get_mut(id).unwrap();
        meta.settings = json!({
            "rules": {"type":"multiline", "default":"first", "description":"Rules", "page":"rules", "section":"Filters"},
            "token": {"type":"password", "default":"", "description":"Token", "page":"advanced", "section":"Auth"},
            "legacy": {"type":"string", "default":"legacy-secret", "description":"Legacy", "secret":true, "page":"advanced", "section":"Auth"}
        });
        meta.actions = json!({"open": {"label":"Advanced", "opens":"advanced"},
            "apply": {"label":"Apply", "page":"advanced", "saves":true}});
        tab::set_plugin(&paths, id, true).unwrap();
        let mut view = View { settings: Some(id.into()), ..View::default() };
        let page = build(&paths, "plugins", &catalog, "0.1.0", &view);
        let popup = grid(&page).popup.as_ref().unwrap();
        let rules = popup
            .items
            .iter()
            .find_map(|item| match item {
                Item::Button { button, .. } if button.action == plugin_page_action(id, "rules") => Some(button.action.clone()),
                _ => None,
            })
            .expect("pages without explicit buttons get navigation automatically");
        assert!(popup.items.iter().any(|item| matches!(item, Item::Button { button, .. } if button.label == "Advanced"
            && button.action == plugin_page_action(id, "advanced"))));
        assert!(act_in(&paths, &catalog, &plugin_page_action(id, "updates"), true, &mut view).is_err(), "cannot open an undeclared page");
        act_in(&paths, &catalog, &rules, true, &mut view).unwrap();
        let page = build(&paths, "plugins", &catalog, "0.1.0", &view);
        assert_eq!(page.header.title, "Silent Typing");
        assert!(page.header.filters.iter().any(|button| button.label == "Rules" && button.primary));
        let action = page
            .section("Filters")
            .unwrap()
            .items
            .iter()
            .find_map(|item| match item {
                Item::Text { action, multiline: true, text, .. } if text == "first" => Some(action.clone()),
                _ => None,
            })
            .unwrap();
        act_in(&paths, &catalog, &action, true, &mut view).unwrap();
        type_key(&paths, &mut view, Key::LineBreak);
        assert!(paste_text(&paths, &mut view, "second\r\nthird"));
        assert_eq!(view.draft, "first\nsecond\nthird");
        type_key(&paths, &mut view, Key::Done);
        assert!(view.has_unsaved(id));
        assert_eq!(setting_values(&paths, id, &catalog[id].settings)["rules"], "first");

        let advanced = plugin_page_action(id, "advanced");
        act_in(&paths, &catalog, &advanced, true, &mut view).unwrap();
        let page = build(&paths, "plugins", &catalog, "0.1.0", &view);
        let field = |page: &Page, label: &str| {
            page.section("Auth")
                .unwrap()
                .items
                .iter()
                .find_map(|item| match item {
                    Item::Text { label: name, text, action, .. } if name == label => Some((text.clone(), action.clone())),
                    _ => None,
                })
                .unwrap()
        };
        assert_eq!(field(&page, "Legacy").0, "••••••••");
        act_in(&paths, &catalog, &field(&page, "Legacy").1, true, &mut view).unwrap();
        let active = build(&paths, "plugins", &catalog, "0.1.0", &view);
        assert!(!field(&active, "Legacy").0.contains("legacy-secret"));
        type_key(&paths, &mut view, Key::Cancel);
        act_in(&paths, &catalog, &field(&page, "Token").1, true, &mut view).unwrap();
        for c in "test-password".chars() {
            type_key(&paths, &mut view, Key::Char(c));
        }
        let active = build(&paths, "plugins", &catalog, "0.1.0", &view);
        assert!(!field(&active, "Token").0.contains("test-password"));
        type_key(&paths, &mut view, Key::Done);
        let page = build(&paths, "plugins", &catalog, "0.1.0", &view);
        let apply = page.header.buttons.iter().find(|b| b.label == "Apply").unwrap();
        assert_eq!(act_in(&paths, &catalog, &apply.action, true, &mut view).unwrap(), Some(Effect::Saved { plugin: id.into(), then: Some("apply".into()) }));
        let values = setting_values(&paths, id, &catalog[id].settings);
        assert_eq!(values["rules"], "first\nsecond\nthird");
        assert_eq!(values["token"], "test-password");
        assert!(!view.has_unsaved(id));
        act_in(&paths, &catalog, &Action::ClosePluginPage, true, &mut view).unwrap();
        assert!(view.plugin_page.is_none());
        assert_eq!(build(&paths, "plugins", &catalog, "0.1.0", &view).header.title, "Plugins");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn declarative_pages_render_content_and_draft_controls_in_order() {
        let paths = scratch("declarative-ui");
        let id = "silent-typing";
        let mut catalog = silent_typing();
        let meta = catalog.get_mut(id).unwrap();
        meta.settings = json!({"flag":{"type":"boolean","default":false,"description":"Toggle","page":"home"}});
        meta.actions = json!({"apply":{"label":"Apply","page":"home","saves":true}});
        meta.ui = json!({"pages":[
            {"id":"home","title":"Home Panel","nodes":[
                {"type":"heading","text":"Local controls"},
                {"type":"card","title":"Options","nodes":[
                    {"type":"notice","text":"No network"},
                    {"type":"setting","key":"flag"},
                    {"type":"badge","text":"Local"},
                    {"type":"button","key":"apply"}
                ]}]},
            {"id":"help","title":"Help","nodes":[{"type":"code","text":"example\nline"}]}
        ]});
        tab::set_plugin(&paths, id, true).unwrap();
        let mut view = View { settings: Some(id.into()), ..View::default() };
        let open = plugin_page_action(id, "home");
        act_in(&paths, &catalog, &open, true, &mut view).unwrap();
        let page = build(&paths, "plugins", &catalog, "0.1.0", &view);
        assert_eq!(page.header.subtitle, "Home Panel");
        assert!(page.header.filters.iter().any(|button| button.label == "Help"));
        let items = &page.section("Options").unwrap().items;
        assert!(matches!(&items[0], Item::Static { line, .. } if line.tone == Tone::Warning && line.text == "No network"));
        let Item::Switch { action, .. } = &items[1] else { panic!("bound setting") };
        assert!(matches!(&items[2], Item::Static { line, .. } if line.tone == Tone::Brand));
        let Item::Button { button, .. } = &items[3] else { panic!("bound action") };
        assert_eq!(page.buttons().iter().filter(|button| button.label == "Apply").count(), 1);
        act_in(&paths, &catalog, action, true, &mut view).unwrap();
        assert_eq!(setting_values(&paths, id, &catalog[id].settings)["flag"], false);
        assert_eq!(act_in(&paths, &catalog, &button.action, true, &mut view).unwrap(), Some(Effect::Saved { plugin: id.into(), then: Some("apply".into()) }));
        assert_eq!(setting_values(&paths, id, &catalog[id].settings)["flag"], true);
        act_in(&paths, &catalog, &plugin_page_action(id, "help"), true, &mut view).unwrap();
        let page = build(&paths, "plugins", &catalog, "0.1.0", &view);
        assert!(page.notes().any(|note| note == "example\nline"));
        assert!(act_in(&paths, &catalog, &plugin_page_action(id, "missing"), true, &mut view).is_err());
        let meta = catalog.get_mut(id).unwrap();
        meta.ui = json!({"pages":[{"id":"help","title":"Help","nodes":[{"type":"image","url":"https://example.test/a"}]}]});
        assert!(build(&paths, "plugins", &catalog, "0.1.0", &view).blocks.is_empty());
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn rich_layout_uses_local_rows_and_bounded_draft_controls() {
        let paths = scratch("rich-declarative-ui");
        let id = "silent-typing";
        let mut catalog = silent_typing();
        let meta = catalog.get_mut(id).unwrap();
        meta.settings = json!({"limit":{"type":"number","description":"Limit","default":1.5,"min":0,"max":4,"page":"home"}});
        meta.actions = json!({"apply":{"label":"Apply","page":"home","saves":true},"peek":{"label":"Peek","page":"home"}});
        meta.ui = json!({"pages":[{"id":"home","title":"Home","nodes":[
            {"type":"list","items":["First","Second","Profile"],"ordered":true},
            {"type":"key-value","rows":[{"key":"Scope","value":"Profile"}]},
            {"type":"notice","text":"Ready","style":"success"},
            {"type":"card","title":"Tools","nodes":[
                {"type":"stepper","key":"limit","step":2},
                {"type":"button-group","label":"Actions","keys":["apply","peek"]}
            ]}
        ]}]});
        tab::set_plugin(&paths, id, true).unwrap();
        let mut view = View::default();
        act_in(&paths, &catalog, &plugin_page_action(id, "home"), true, &mut view).unwrap();
        let current = build(&paths, "plugins", &catalog, "0.1.0", &view);
        let items: Vec<_> = current.items().collect();
        assert!(matches!(items[0], Item::Static { line, .. } if line.text == "1. First"));
        assert!(matches!(items[1], Item::Static { line, .. } if line.text == "2. Second"));
        assert!(matches!(items[3], Item::KeyValue { key, value } if key == "Scope" && value == "Profile"));
        let localized = build_with_config(&paths, "plugins", &catalog, "0.1.0", &view, &Config { language: crate::i18n::Language::Ru, ..Config::default() });
        let translated: Vec<_> = localized.items().collect();
        assert!(matches!(translated[2], Item::Static { line, .. } if line.text == "3. Профиль"));
        assert!(matches!(translated[3], Item::KeyValue { value, .. } if value == "Профиль"));
        assert!(matches!(items[4], Item::Static { line, .. } if line.text == "Ready" && line.tone == Tone::Good));
        assert_eq!(current.buttons().iter().filter(|button| button.label == "Apply").count(), 1);
        let click = |page: &Page, label: &str| page.buttons().into_iter().find(|button| button.label == label).unwrap().action.clone();
        let plus = click(&current, "+2");
        assert!(
            matches!(&plus, Action::Draft(inner) if matches!(inner.as_ref(), Action::Choice { plugin, key, value } if plugin == id && key == "limit" && *value == json!(3.5)))
        );
        act_in(&paths, &catalog, &plus, true, &mut view).unwrap();
        let current = build(&paths, "plugins", &catalog, "0.1.0", &view);
        act_in(&paths, &catalog, &click(&current, "+2"), true, &mut view).unwrap();
        let at_max = build(&paths, "plugins", &catalog, "0.1.0", &view);
        assert!(at_max.buttons().iter().all(|button| button.label != "+2"));
        assert_eq!(setting_values(&paths, id, &catalog[id].settings)["limit"], 1.5);
        assert_eq!(
            act_in(&paths, &catalog, &click(&at_max, "Apply"), true, &mut view).unwrap(),
            Some(Effect::Saved { plugin: id.into(), then: Some("apply".into()) })
        );
        assert_eq!(setting_values(&paths, id, &catalog[id].settings)["limit"], 4);
        tab::set_plugin(&paths, id, false).unwrap();
        let disabled = build(&paths, "plugins", &catalog, "0.1.0", &view);
        assert!(disabled.buttons().iter().all(|button| button.label != "Apply" && button.label != "Peek"));
        assert!(disabled.buttons().iter().any(|button| button.label == "-2"));
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn log_retention_and_session_storage_are_opt_in() {
        let paths = scratch("retention-controls");
        let mut view = View::default();
        let page = build(&paths, "overview", &Catalog::new(), "0.1.0", &view);
        let drop = page.dropdown(DropdownId::LogRetention).unwrap();
        assert_eq!(drop.text, "Size limit only");
        assert!(page.switches().iter().any(|(action, _, _, on)| **action == Action::SessionOnlyStorage && !on));
        act(&paths, &Action::LogRetention(crate::LogRetention::Week), true, &mut view).unwrap();
        act(&paths, &Action::SessionOnlyStorage, true, &mut view).unwrap();
        let saved = Config::load(&paths);
        assert_eq!(saved.log_retention, crate::LogRetention::Week);
        assert!(saved.session_only_storage);
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn a_plugin_page_cannot_save_or_act_after_source_revocation() {
        let paths = scratch("stale-page");
        let source = "// example local plugin source";
        let id = "local-notes";
        fs::create_dir_all(paths.plugins()).unwrap();
        fs::write(paths.plugins().join("local-notes.js"), source).unwrap();
        let hash = crate::sha256::hex(source.as_bytes());
        tab::set_plugin_source(&paths, id, &hash, true).unwrap();
        tab::set_plugin_capabilities(&paths, id, &hash, &[], &[]).unwrap();
        let meta = PluginMeta {
            name: "Notes".into(),
            source_hash: Some(hash),
            settings: json!({"flag":{"type":"boolean", "default":false, "page":"details"}}),
            actions: json!({"apply":{"page":"details", "label":"Apply"}}),
            ..PluginMeta::default()
        };
        let catalog = Catalog::from([(id.into(), meta)]);
        let mut view = View::default();
        act_in(&paths, &catalog, &plugin_page_action(id, "details"), true, &mut view).unwrap();
        let flag = Action::Draft(Box::new(Action::Flag { plugin: id.into(), key: "flag".into() }));
        act_in(&paths, &catalog, &flag, true, &mut view).unwrap();
        fs::write(paths.plugins().join("local-notes.js"), "changed").unwrap();
        assert!(act_in(&paths, &catalog, &flag, false, &mut view).is_err());
        assert!(act_in(&paths, &catalog, &Action::Save(id.into()), true, &mut view).is_err());
        assert!(act_in(&paths, &catalog, &Action::PluginAction { plugin: id.into(), key: "apply".into() }, true, &mut view).is_err());
        assert!(!paths.settings(id).exists());
        assert!(build(&paths, "plugins", &catalog, "0.1.0", &view).blocks.is_empty());
        act_in(&paths, &catalog, &Action::ClosePluginPage, true, &mut view).unwrap();
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn multiline_fields_limit_newlines_in_typing_and_saved_values() {
        let paths = scratch("multiline-limits");
        let mut view = View::default();
        let action =
            Action::Edit { plugin: "silent-typing".into(), key: "lines".into(), number: false, multiline: true, from: "".into(), min: None, max: None };
        act(&paths, &action, true, &mut view).unwrap();
        for _ in 1..MAX_MULTILINE_LINES {
            assert!(type_key(&paths, &mut view, Key::LineBreak));
        }
        assert!(!type_key(&paths, &mut view, Key::Char('\n')));
        assert_eq!(view.draft.split('\n').count(), MAX_MULTILINE_LINES);
        let multiline = json!({"type":"multiline"});
        let password = json!({"type":"password"});
        assert!(accepts(&multiline, &json!("one\ntwo")));
        assert!(!accepts(&multiline, &json!("\n".repeat(MAX_MULTILINE_LINES))));
        assert!(!accepts(&password, &json!("one\ntwo")));
        type_key(&paths, &mut view, Key::Cancel);
        view.searching = true;
        assert!(paste_text(&paths, &mut view, "only the first\nnot this"));
        assert_eq!(view.query, "only the first");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn plugin_network_labels_show_the_approved_destination() {
        assert_eq!(permission_label("translate", "net"), "Can connect to translate.googleapis.com");
        assert_eq!(permission_label("anti-snitch", "net"), "Can download the declared alarm from www.myinstants.com");
        assert_eq!(permission_label("third-party", "net"), "No approved external fetch destination");
    }

    #[test]
    fn a_plugins_permissions_are_listed_in_its_settings() {
        let paths = scratch("permissions");
        let mut catalog = silent_typing();
        catalog.get_mut("silent-typing").unwrap().permissions = vec!["requests".into()];
        let hop_on = PluginMeta {
            name: "HopOn".into(),
            description: "Opens a link".into(),
            permissions: vec!["gateway-read".into(), "gateway-write".into(), "ui-actions".into(), "open".into()],
            ..PluginMeta::default()
        };
        catalog.insert("hop-on".into(), hop_on);
        let gear = |catalog: &Catalog| {
            let page = build(&paths, "plugins", catalog, "0.1.0", &View::default());
            grid(&page).cards.iter().find_map(|card| match card {
                Card::Plugin { name, settings, .. } if name == "HopOn" => Some(settings.clone()),
                _ => None,
            })
        };
        assert_eq!(gear(&catalog), Some(Some(Action::Settings(Some("hop-on".into())))), "permissions alone give it settings to open");

        let open = |id: &str| build(&paths, "plugins", &catalog, "0.1.0", &View { settings: Some(id.into()), ..View::default() });
        let page = open("hop-on");
        let lines = &grid(&page).popup.as_ref().unwrap().permissions;
        assert_eq!(
            lines,
            &[
                "Can observe gateway events, including messages",
                "Can intercept and change supported gateway events",
                "Can register commands and menus, show notifications or change client UI",
                "Can open links in your browser"
            ]
        );
        assert_eq!(permission_label("hop-on", "gateway"), "Can read and change gateway events (legacy)");
        let page = open("silent-typing");
        let popup = grid(&page).popup.as_ref().unwrap();
        assert!(!popup.items.is_empty());
        assert_eq!(popup.permissions, ["Can read and change supported Discord request hooks"]);

        catalog.get_mut("hop-on").unwrap().permissions.clear();
        assert_eq!(gear(&catalog), Some(None), "nothing to show, no gear");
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
        assert!(!auto.3, "automatic updates are opt-in");
        let mut view = View::default();
        assert_eq!(act(&paths, &Action::CheckUpdates, true, &mut view).unwrap(), Some(Effect::CheckUpdates));
        act(&paths, &Action::AutoUpdate, true, &mut view).unwrap();
        assert!(Config::load(&paths).auto_update);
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
        assert_eq!(titles, ["General", "Privacy", "Files and plugins", "Developer", "Troubleshooting", "About"]);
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
        assert_eq!(label, "Position in the settings sidebar");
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
    fn privacy_section_shows_bounded_network_hosts_and_clears_them() {
        let _guard = crate::activity::TEST_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let paths = scratch("network-activity");
        crate::activity::clear();
        crate::activity::record_allowed("clear-urls", "raw.githubusercontent.com", 2048);
        crate::activity::record_blocked("clear-urls", "example.com");
        let page = build(&paths, "overview", &silent_typing(), "0.1.0", &View::default());
        let privacy = page.section("Privacy").unwrap();
        let notes: Vec<&str> = privacy.items.iter().filter_map(|item| if let Item::Note(text) = item { Some(text.as_str()) } else { None }).collect();
        assert!(notes.iter().any(|note| note.contains("1 allowed, 1 blocked") && note.contains("2 hosts") && note.contains("1 plugin")), "{notes:?}");
        assert!(notes.iter().any(|note| note.contains("clear-urls -> raw.githubusercontent.com: 1 allowed, 0 blocked, 2.0 KiB")), "{notes:?}");
        assert!(notes.iter().any(|note| note.contains("clear-urls -> example.com: 0 allowed, 1 blocked, 0 B")), "{notes:?}");
        let mut view = View::default();
        assert_eq!(act(&paths, &Action::ClearNetworkActivity, true, &mut view).unwrap(), None);
        assert!(crate::activity::entries().is_empty());
        let page = build(&paths, "overview", &silent_typing(), "0.1.0", &View::default());
        assert!(page.notes().any(|note| note.starts_with("No plugin network requests recorded")));
        _ = std::fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn the_crash_card_names_what_is_off_and_turns_it_back_on() {
        let paths = scratch("guard");
        let tripped = |id: &str, name: &str| guard::Tripped { id: id.into(), name: name.into() };
        let status = Status {
            state: "running".into(),
            discord: DiscordBuild { fingerprint: "build-a".into(), ..DiscordBuild::default() },
            hooks: vec![HookStatus { name: "client.send_message".into(), active: false, problem: Some(guard::TURNED_OFF.into()) }],
            tripped: vec![tripped("settings-page", "Settings page"), tripped("messages", "Message hooks")],
            ..Status::default()
        };
        status.save(&paths).unwrap();
        let crash = |feature: &str, fingerprint: &str| guard::Crash { feature: feature.into(), fingerprint: fingerprint.into(), ..guard::Crash::default() };
        let mut saved = guard::Guard::default();
        saved.fold(crash("settings-page", "build-a"));
        saved.fold(crash("messages", "build-a"));
        saved.fold(crash("typing", "build-b"));
        saved.save(&paths).unwrap();
        let card = |paths: &Paths| {
            let page = build(paths, "overview", &Catalog::new(), "0.1.0", &View::default());
            match page.blocks.first() {
                Some(Block::Section(section)) if section.title.is_empty() => Some((page.header.status.clone(), section.items[0].clone())),
                _ => None,
            }
        };

        let (header, Item::Warning { title, text, button }) = card(&paths).expect("a card on top") else { panic!("a warning card") };
        assert_eq!(header, None, "the card explains the hooks it held back");
        assert_eq!(title, "Turned off after a crash");
        assert_eq!(text, "Settings page and Message hooks crashed Discord on this build");
        let localized = guard_block(&paths, Some(&status), crate::i18n::Language::Ru).unwrap();
        assert!(
            matches!(localized, Block::Section(section) if matches!(&section.items[0], Item::Warning { text, .. } if text == "Сбой Discord в этой сборке вызвали: Settings page и Message hooks"))
        );
        assert_eq!((button.label.as_str(), button.action), ("Turn back on", Action::TurnBackOn));

        assert_eq!(act(&paths, &Action::TurnBackOn, true, &mut View::default()).unwrap(), None);
        let left = guard::Guard::load(&paths);
        assert!(left.tripped("build-a").is_empty());
        assert_eq!(left.tripped("build-b"), ["typing"], "only this build's crashes are forgotten");
        let (_, Item::Warning { title, text, button }) = card(&paths).unwrap() else { panic!() };
        assert_eq!((title.as_str(), text.as_str()), ("Turned back on", "Takes effect after a relaunch"));
        assert_eq!(button.action, Action::Relaunch { plain: false });

        // Endcord's own code crashed: shown, though nothing went off
        Status { tripped: Vec::new(), ..status }.save(&paths).unwrap();
        let mut saved = left;
        saved.fold(crash(guard::ENDCORD, "build-a"));
        saved.save(&paths).unwrap();
        let (_, Item::Warning { title, button, .. }) = card(&paths).unwrap() else { panic!() };
        assert_eq!((title.as_str(), button.label.as_str(), button.action), ("Crash in Endcord", "Dismiss", Action::TurnBackOn));
        act(&paths, &Action::TurnBackOn, true, &mut View::default()).unwrap();
        assert_eq!(card(&paths), None);
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn the_about_section_says_whether_this_discord_was_tested() {
        let paths = scratch("tested");
        let notes = |paths: &Paths| -> Vec<String> {
            let page = build(paths, "overview", &Catalog::new(), "0.1.0", &View::default());
            let Some(Block::Section(about)) = page.blocks.last() else { panic!() };
            about.items.iter().filter_map(|item| if let Item::Note(text) = item { Some(text.clone()) } else { None }).collect()
        };
        let with = |fingerprint: &str| Status { discord: DiscordBuild { fingerprint: fingerprint.into(), ..DiscordBuild::default() }, ..Status::default() };
        with(crate::TESTED_BUILDS[0]).save(&paths).unwrap();
        assert!(notes(&paths)[0].ends_with("tested with this Endcord"));
        with("00000000-00000000-00000000").save(&paths).unwrap();
        assert!(notes(&paths)[0].contains("endcord-check"));
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn deleting_plugin_storage_requires_confirming_and_waits_for_restart() {
        use crate::privacy_data::Purge;
        let paths = scratch("delete-data");
        crate::write_atomic(&paths.storage("a"), b"private").unwrap();
        let mut view = View::default();
        assert_eq!(act(&paths, &Action::PrivacyConfirm(Purge::Storage), true, &mut view).unwrap(), None);
        act(&paths, &Action::PrivacyRequest(Purge::Storage), true, &mut view).unwrap();
        assert_eq!(view.privacy_confirmation, Some(Purge::Storage));
        act(&paths, &Action::PrivacyCancel, true, &mut view).unwrap();
        crate::privacy_data::apply_pending(&paths).unwrap();
        assert!(paths.storage("a").exists());
        act(&paths, &Action::PrivacyRequest(Purge::Storage), true, &mut view).unwrap();
        assert_eq!(act(&paths, &Action::PrivacyConfirm(Purge::Storage), true, &mut view).unwrap(), Some(Effect::Relaunch { plain: false }));
        assert!(paths.storage("a").exists(), "no deletion in a running engine");
        crate::privacy_data::apply_pending(&paths).unwrap();
        assert!(!paths.storage("a").exists());
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn privacy_lists_storage_sizes_and_requires_confirming_the_exact_scope() {
        use crate::privacy_data::Purge;
        let paths = scratch("individual-data");
        crate::write_atomic(&paths.storage("one"), b"private").unwrap();
        crate::write_atomic(&paths.storage("two"), b"other").unwrap();
        crate::write_atomic(&paths.log(), b"log").unwrap();
        crate::write_atomic(&paths.root.join("backup-bin.123/file"), b"old").unwrap();
        let mut view = View::default();
        let page = build(&paths, "overview", &Catalog::new(), "0.1.0", &view);
        let privacy = page
            .blocks
            .iter()
            .find_map(|block| match block {
                Block::Section(section) if section.title == "Privacy" => Some(section),
                _ => None,
            })
            .unwrap();
        assert!(
            privacy.items.iter().any(|item| matches!(item, Item::Button { label, description, button }
            if label == "one" && description.starts_with("7 B, last written ") && button.action == Action::PrivacyRequest(Purge::PluginStorage("one".into()))))
        );
        assert!(privacy.items.iter().any(|item| matches!(item, Item::Button { button, .. } if button.action == Action::PrivacyRequest(Purge::Logs))));
        assert!(privacy.items.iter().any(|item| matches!(item, Item::Button { button, .. } if button.action == Action::PrivacyRequest(Purge::LegacyBackups))));
        let one = Purge::PluginStorage("one".into());
        act(&paths, &Action::PrivacyRequest(one.clone()), true, &mut view).unwrap();
        assert_eq!(act(&paths, &Action::PrivacyConfirm(Purge::Logs), true, &mut view).unwrap(), None);
        assert_eq!(act(&paths, &Action::PrivacyConfirm(one), true, &mut view).unwrap(), Some(Effect::Relaunch { plain: false }));
        assert!(paths.storage("one").exists());
        crate::privacy_data::apply_pending(&paths).unwrap();
        assert!(!paths.storage("one").exists());
        assert!(paths.storage("two").exists());
        assert!(paths.log().exists());
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn snapshots_are_listed_and_restored_from_the_endcord_page() {
        let paths = scratch("snapshots-page");
        tab::set_plugin(&paths, "a", true).unwrap();
        let at = crate::snapshot::take(&paths, "daily", now_millis() - 3_600_000).unwrap();
        tab::set_plugin(&paths, "a", false).unwrap();
        let page = build(&paths, "overview", &Catalog::new(), "0.1.0", &View::default());
        let restore = page
            .blocks
            .iter()
            .filter_map(|block| if let Block::Section(section) = block { Some(section) } else { None })
            .flat_map(|section| section.items.iter())
            .find_map(|item| match item {
                Item::Button { label, description, button } if label == "Daily, 1 h ago" => Some((description.clone(), button.action.clone())),
                _ => None,
            })
            .expect("the snapshot's row");
        assert_eq!(restore, ("1 plugin on (settings unchanged)".to_owned(), Action::RestoreSnapshot(at)));
        act(&paths, &restore.1, true, &mut View::default()).unwrap();
        assert!(Config::load(&paths).enabled("a"));
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn a_plugin_warning_shows_in_its_settings() {
        let paths = scratch("risky");
        let mut catalog = Catalog::new();
        let warning = "Discord can suspend accounts for this".to_owned();
        catalog.insert("fake-mute".into(), PluginMeta { name: "Fake Mute".into(), warning: Some(warning.clone()), ..PluginMeta::default() });
        let view = View { settings: Some("fake-mute".into()), ..View::default() };
        let page = build(&paths, "plugins", &catalog, "0.1.0", &view);
        let grid = page.blocks.iter().find_map(|block| if let Block::Grid(grid) = block { Some(grid) } else { None }).unwrap();
        let popup = grid.popup.as_ref().expect("its settings are open");
        assert_eq!(popup.warning, Some(warning));
        assert!(matches!(&grid.cards[popup.card], Card::Plugin { settings: Some(_), .. }));
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn localized_update_details_preserve_versions_and_paths() {
        let paths = scratch("localized-update-details");
        let install = paths.root.join("install");
        fs::create_dir_all(&install).unwrap();
        fs::write(install.join(crate::LOADER_FILE), b"old").unwrap();
        let mut config = Config::load(&paths);
        config.language = crate::i18n::Language::Ru;
        let files = [(crate::LOADER_FILE.into(), b"new".to_vec())];
        update::stage(&paths, &files, "0.2.0", 1).unwrap();
        let build_at = |version| build_with_config(&paths, "updates", &Catalog::new(), version, &View::default(), &config);
        assert!(build_at("0.1.0").notes().any(|note| note == "Версия 0.2.0 установится при перезапуске Discord"));
        update::apply_staged(&paths, &install, "0.1.0").unwrap();
        let page = build_at("0.2.0");
        assert!(page.notes().any(|note| note.starts_with("Версия 0.1.0 сохранена для отката.")));
        assert!(
            page.items()
                .any(|item| matches!(item, Item::Button { label, button, .. } if label == "Вернуться к версии 0.1.0" && button.action == Action::RollBack))
        );
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn the_updater_offers_to_go_back_after_an_update() {
        let paths = scratch("go-back");
        let install = paths.root.join("install");
        fs::create_dir_all(&install).unwrap();
        fs::write(install.join(crate::LOADER_FILE), b"old").unwrap();
        let has_go_back = |paths: &Paths| {
            build(paths, "updates", &Catalog::new(), "0.2.0", &View::default())
                .controls()
                .iter()
                .any(|control| matches!(control, Control::Button(Action::RollBack)))
        };
        assert!(!has_go_back(&paths));
        update::stage(&paths, &[(crate::LOADER_FILE.into(), b"new".to_vec())], "0.2.0", 1).unwrap();
        update::apply_staged(&paths, &install, "0.1.0").unwrap();
        assert!(has_go_back(&paths));
        assert_eq!(act(&paths, &Action::RollBack, true, &mut View::default()).unwrap(), Some(Effect::RollBack));
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn diagnostics_say_what_a_bug_report_needs_and_not_whose_pc_it_is() {
        let paths = scratch("diagnostics");
        let home = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap();
        let status = Status {
            loader_version: "0.1.0".into(),
            state: "running".into(),
            discord: DiscordBuild { fingerprint: crate::TESTED_BUILDS[0].into(), path: format!("{home}/Discord.exe") },
            hooks: vec![HookStatus { name: "client.typing".into(), active: true, problem: None }],
            plugins: vec![PluginStatus {
                id: "translate".into(),
                name: "Translate".into(),
                running: true,
                error: Some("synthetic private plugin error".into()),
                errors: 3,
                millis: 120,
                memory_kb: 900,
                busy_ms: 45,
            }],
            ..Status::default()
        };
        status.save(&paths).unwrap();
        fs::create_dir_all(paths.logs()).unwrap();
        let log: String = (0..100).map(|n| format!("line {n} in {home}\n")).collect();
        fs::write(paths.log(), log).unwrap();
        let text = diagnostics(&paths);
        assert!(text.contains("Endcord 0.1.0") && text.contains(", tested") && text.contains("hook client.typing on"));
        assert!(text.contains("plugin translate: 3 errors"));
        assert!(
            text.contains("Slowest plugin starts: translate 120 ms")
                && text.contains("Most memory: translate 900 KiB")
                && text.contains("Most time running: translate 45 ms")
        );
        let developer = build(&paths, "overview", &Catalog::new(), "0.1.0", &View::default());
        let notes: Vec<&str> = developer.notes().collect();
        assert!(notes.iter().any(|note| note.starts_with("This start: Discord's code found in") && note.ends_with("1 plugin started in 120 ms")), "{notes:?}");
        assert!(text.contains("Raw logs omitted for privacy"));
        assert!(!text.contains("line 99") && !text.contains("line 39 "), "no log lines included");
        assert!(!text.contains("synthetic private plugin error"), "free-form plugin error omitted");
        assert!(!text.contains(&home), "the user's folder is shortened");
        let mut view = View::default();
        assert_eq!(act(&paths, &Action::CopyDiagnostics, true, &mut view).unwrap(), None, "preview required first");
        assert_eq!(act(&paths, &Action::PreviewDiagnostics, true, &mut view).unwrap(), None);
        let preview = build(&paths, "overview", &Catalog::new(), "0.1.0", &view);
        for line in text.lines() {
            assert!(preview.notes().any(|note| note == line), "every line to be copied is visible");
        }
        Status { state: "refused".into(), ..Status::default() }.save(&paths).unwrap();
        assert_eq!(act(&paths, &Action::CopyDiagnostics, true, &mut view).unwrap(), Some(Effect::Copy(text)));
        assert_eq!(act(&paths, &Action::CopyDiagnostics, true, &mut view).unwrap(), None, "one review per copy");
        act(&paths, &Action::PreviewDiagnostics, true, &mut view).unwrap();
        act(&paths, &Action::CloseDiagnostics, true, &mut view).unwrap();
        assert_eq!(act(&paths, &Action::CopyDiagnostics, true, &mut view).unwrap(), None);
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn log_file_is_not_created_by_preview() {
        let paths = scratch("log-preview");
        assert!(Place::Log.target(&paths).is_err());
        assert!(!paths.logs().exists());
        fs::create_dir_all(paths.logs()).unwrap();
        fs::write(paths.log(), b"private old message").unwrap();
        fs::write(paths.log().with_extension("old.log"), b"private old token").unwrap();
        let page = build(&paths, "overview", &Catalog::new(), "0.1.0", &View::default());
        assert!(page.notes().any(|note| note.starts_with("Current log:")));
        assert!(page.notes().any(|note| note.starts_with("Previous log:")));
        assert!(!page.notes().any(|note| note.contains("private old")));
        assert_eq!(Place::Log.target(&paths).unwrap(), paths.log().display().to_string());
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn plugins_that_failed_or_keep_failing_are_listed() {
        let paths = scratch("health");
        let plugin = |id: &str, name: &str, error: Option<&str>, errors: u32| PluginStatus {
            id: id.into(),
            name: name.into(),
            running: error.is_none(),
            error: error.map(str::to_owned),
            errors,
            millis: 0,
            memory_kb: 0,
            busy_ms: 0,
        };
        let warnings = |paths: &Paths| -> Vec<(String, String)> {
            let page = build(paths, "overview", &Catalog::new(), "0.1.0", &View::default());
            page.blocks
                .iter()
                .filter_map(|block| if let Block::Section(section) = block { Some(section) } else { None })
                .flat_map(|section| section.items.iter())
                .filter_map(|item| if let Item::Warning { title, text, .. } = item { Some((title.clone(), text.clone())) } else { None })
                .collect()
        };
        let fine = vec![plugin("a", "Alpha", None, 0), plugin("b", "Beta", None, 2)];
        Status { plugins: fine, ..Status::default() }.save(&paths).unwrap();
        assert!(warnings(&paths).is_empty(), "a couple of errors is no trouble");
        let troubled = vec![plugin("a", "Alpha", Some("a: start took longer than 1000 ms"), 1), plugin("b", "Beta", None, 9)];
        Status { plugins: troubled, ..Status::default() }.save(&paths).unwrap();
        assert_eq!(
            warnings(&paths),
            [("2 plugins have trouble".to_owned(), "Alpha didn't start (start took longer than 1000 ms). Beta logged 9 errors".to_owned())]
        );
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn the_safety_section_waits_until_a_check_has_run() {
        let paths = scratch("safety");
        let page = build(&paths, "updates", &Catalog::new(), "0.1.0", &View::default());
        let notes: Vec<&str> = page.notes().collect();
        assert!(notes.iter().any(|note| note.starts_with("Signature: every update must be signed") || note.starts_with("Signature: waiting")), "{notes:?}");
        assert!(notes.iter().any(|note| note.starts_with("Installed files: waiting")));
        assert!(notes.iter().any(|note| note.starts_with("Going back: waiting")));
        assert!(!notes.iter().any(|note| note.contains(": checked")), "nothing reads as passed before a check ran");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn a_start_with_plugins_held_back_says_why_and_names_suspects() {
        let paths = scratch("held");
        let held = Held { failed: 3, suspects: vec!["Alpha".into(), "Beta".into()] };
        Status { state: "running".into(), held: Some(held), ..Status::default() }.save(&paths).unwrap();
        let page = build(&paths, "overview", &Catalog::new(), "0.1.0", &View::default());
        assert_eq!(page.header.status, Some(line("Plugins are off for this start", Tone::Bad)));
        let Some(Block::Section(section)) = page.blocks.first() else { panic!("the card comes first") };
        let Some(Item::Warning { text, button, .. }) = section.items.first() else { panic!("a warning card") };
        assert_eq!(
            text,
            "Discord closed early 3 times in a row, so plugins that are on stay off until a relaunch. Turned on since Discord last stayed up: Alpha and Beta."
        );
        assert_eq!(button.action, Action::Relaunch { plain: false });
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
        assert!(matches_localized(crate::i18n::Language::En, "CustomProfile", "custom-profile", "Custom Profile", None));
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
        assert_eq!(search.placeholder, "Search plugins and settings…");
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
                ui: Value::Null,
                restart: true,
                permissions: Vec::new(),
                network_hosts: Vec::new(),
                source_hash: None,
                conflicts: Vec::new(),
                warning: None,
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
            multiline: false,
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
        let delay = Action::Edit {
            plugin: "silent-typing".into(),
            key: "delay".into(),
            number: true,
            multiline: false,
            from: "5".into(),
            min: Some(0.into()),
            max: Some(60.into()),
        };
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
            multiline: false,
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
            files: Vec::new(),
            sums: None,
            signature: None,
            skipped: None,
            checked_at: now_millis(),
            problem: None,
        };
        update::save_check(&paths, &check).unwrap();
        let status = |version: &str| build(&paths, "updates", &Catalog::new(), version, &View::default()).header.status.unwrap();
        assert_eq!(status("0.1.0").text, "0.2.0 is ready to install");
        assert!(status("0.2.0").text.starts_with("Up to date"), "installed since the check: {:?}", status("0.2.0"));
        let mut config = Config::load(&paths);
        config.language = crate::i18n::Language::Ru;
        config.save(&paths).unwrap();
        assert_eq!(status("0.1.0").text, "Версия 0.2.0 готова к установке");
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
    fn dropdown_search_matches_source_and_translation() {
        let id = DropdownId::Setting(0);
        let options = vec![button("None", Action::CheckUpdates), button("Other", Action::CheckUpdates)];
        for query in ["нет", "NONE", "нет none"] {
            let view = View { dropdown: Some(id), find: query.into(), ..View::default() };
            let menu = browse(id, &view, options.clone(), "choices", crate::i18n::Language::Ru);
            assert_eq!(menu.options.len(), 1, "{query}");
            assert_eq!(menu.options[0].label, "None");
        }
    }

    #[test]
    fn localized_dynamic_messages() {
        let paths = scratch("localized-messages");
        let mut config = Config::load(&paths);
        config.language = crate::i18n::Language::Ru;
        config.save(&paths).unwrap();
        Status { held: Some(Held { failed: 3, suspects: vec!["Alpha".into(), "Beta".into()] }), ..Status::default() }.save(&paths).unwrap();
        let view = View { privacy_confirmation: Some(crate::privacy_data::Purge::PluginStorage("alpha".into())), ..View::default() };
        let page = build(&paths, "overview", &Catalog::new(), "0.1.0", &view);
        assert!(
            page.items().any(|item| matches!(item, Item::Warning { text, .. } if text.starts_with("Discord закрывался 3") && text.contains("Alpha и Beta")))
        );
        assert!(page.notes().any(|note| note.contains("данные плагина alpha")));
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn turkish_search_matches_dotted_and_dotless_i() {
        let lang = crate::i18n::Language::Tr;
        let meta = PluginMeta { settings: json!({"plate":{"description":"Nameplate"}}), ..PluginMeta::default() };
        assert!(matches_localized(lang, "isim", "example", "Example", Some(&meta)));
        let id = DropdownId::Setting(0);
        let view = View { dropdown: Some(id), find: "ISIM".into(), ..View::default() };
        let menu = browse(id, &view, vec![button("Nameplate", Action::CheckUpdates)], "choices", lang);
        assert_eq!(menu.options.len(), 1);
    }

    #[test]
    fn ids_read_well() {
        assert_eq!(prettify("message-logger"), "Message Logger");
        assert_eq!(prettify("show_all"), "Show All");
        assert_eq!(listed(&["Pets"], crate::i18n::Language::En), "Pets");
        assert_eq!(listed(&["Pets", "Pictures", "Typing indicator"], crate::i18n::Language::En), "Pets, Pictures and Typing indicator");
    }
}
