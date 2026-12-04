//! Themes: a named set of colours for Discord's own design tokens, the native stand-in for a CSS theme. Phoenix has no
//! stylesheet, so a theme here is data: token name to colour. The loader writes it into Discord's own theme file before
//! Discord reads it (`theme_patch` says how; `crates/loader/src/theme.rs` does it); a token the build doesn't have is
//! skipped and reported, never guessed. Besides the friendly tokens below, a theme may set any of Discord's own design
//! tokens by name (`text-default`, `background-base-lower`, …).
//!
//! Built-in themes ship inside Endcord; a user theme is `themes\<id>.json` and replaces a built-in of the same id. The
//! active theme is `theme` in `config.json`; none means Discord's own colours.
//!
//! ```json
//! { "name": "Nord", "author": "…", "description": "…", "base": "dark",
//!   "colors": { "background-primary": "#2e3440", "text-normal": "#d8dee9" } }
//! ```

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{Config, Paths, valid_plugin_id, write_atomic};

/// The tokens a theme may set, in the order the panel shows them. Names follow Discord's design-token names, so a
/// theme written for the web client's variables reads the same here.
pub const TOKENS: &[(&str, &str)] = &[
    ("background-primary", "Chat and page background"),
    ("background-secondary", "Channel list and sidebars"),
    ("background-tertiary", "Server list and the darkest surfaces"),
    ("background-floating", "Menus, popouts and tooltips"),
    ("background-modifier-hover", "A row under the pointer"),
    ("background-modifier-selected", "The selected row"),
    ("text-normal", "Body text"),
    ("text-muted", "Secondary text and timestamps"),
    ("header-primary", "Headings and names"),
    ("interactive-normal", "Icons and controls"),
    ("interactive-hover", "Icons and controls under the pointer"),
    ("interactive-active", "Icons and controls when active"),
    ("text-link", "Links"),
    ("brand", "Accent: buttons, switches and highlights"),
    ("border", "Dividers and outlines"),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

/// gpui's colour: hue, saturation and lightness in 0..=1, and alpha
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hsla {
    pub h: f32,
    pub s: f32,
    pub l: f32,
    pub a: f32,
}

impl Rgba {
    /// `#rgb`, `#rrggbb` or `#rrggbbaa`
    pub fn parse(text: &str) -> Option<Self> {
        let hex = text.trim().strip_prefix('#')?;
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let byte = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).ok().map(|v| v as f32 / 255.0);
        let nibble = |at: usize| u8::from_str_radix(&hex[at..at + 1], 16).ok().map(|v| (v * 17) as f32 / 255.0);
        match hex.len() {
            3 => Some(Self { r: nibble(0)?, g: nibble(1)?, b: nibble(2)?, a: 1.0 }),
            6 => Some(Self { r: byte(0)?, g: byte(2)?, b: byte(4)?, a: 1.0 }),
            8 => Some(Self { r: byte(0)?, g: byte(2)?, b: byte(4)?, a: byte(6)? }),
            _ => None,
        }
    }

    /// `0xRRGGBBAA`
    pub fn to_u32(self) -> u32 {
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
        (c(self.r) << 24) | (c(self.g) << 16) | (c(self.b) << 8) | c(self.a)
    }

    pub fn to_hsla(self) -> Hsla {
        let (r, g, b) = (self.r, self.g, self.b);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let l = (max + min) / 2.0;
        if max == min {
            return Hsla { h: 0.0, s: 0.0, l, a: self.a };
        }
        let d = max - min;
        let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
        let h = if max == r {
            (g - b) / d + if g < b { 6.0 } else { 0.0 }
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        Hsla { h: h / 6.0, s, l, a: self.a }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    pub name: String,
    pub author: String,
    pub description: String,
    /// "dark" or "light": which of Discord's own themes this one starts from
    pub base: String,
    /// Token name to `#rrggbb[aa]`
    pub colors: BTreeMap<String, String>,
}

impl Default for Theme {
    fn default() -> Self {
        Self { name: String::new(), author: String::new(), description: String::new(), base: "dark".into(), colors: BTreeMap::new() }
    }
}

impl Theme {
    /// The colours that parse: Endcord's friendly tokens, and names that look like one of Discord's own design tokens
    /// (`text-default`, `background-base-lower`; checked against the build when the loader applies the theme). Then
    /// the problems with the rest.
    pub fn resolved(&self) -> (Vec<(String, Rgba)>, Vec<String>) {
        let mut good = Vec::new();
        let mut problems = Vec::new();
        for (token, value) in &self.colors {
            let named = TOKENS.iter().any(|(name, _)| name == token) || valid_token_name(token);
            if !named {
                problems.push(format!("{token}: not a token name"));
                continue;
            }
            match Rgba::parse(value) {
                Some(color) => good.push((token.clone(), color)),
                None => problems.push(format!("{token}: {value:?} isn't a #rrggbb colour")),
            }
        }
        (good, problems)
    }
}

/// A design-token name: lowercase letters, digits and dashes
pub fn valid_token_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 96 && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') && !name.starts_with('-')
}

/// A theme with where it came from, for listing
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeEntry {
    pub id: String,
    pub builtin: bool,
    pub theme: Theme,
}

macro_rules! colors {
    ($($token:literal => $value:literal),* $(,)?) => {
        [$(($token, $value)),*]
    };
}

fn builtin(id: &str, name: &str, description: &str, base: &str, colors: &[(&str, &str)]) -> ThemeEntry {
    ThemeEntry {
        id: id.into(),
        builtin: true,
        theme: Theme {
            name: name.into(),
            author: "Endcord".into(),
            description: description.into(),
            base: base.into(),
            colors: colors.iter().map(|(token, value)| ((*token).to_owned(), (*value).to_owned())).collect(),
        },
    }
}

/// The themes every install has
pub fn builtins() -> Vec<ThemeEntry> {
    vec![
        builtin(
            "endcord",
            "Endcord",
            "Discord's dark theme with Endcord's violet accent.",
            "dark",
            &colors![
                "brand" => "#8b5cf6",
                "text-link" => "#a78bfa",
                "background-modifier-selected" => "#8b5cf633",
            ],
        ),
        builtin(
            "midnight-violet",
            "Midnight Violet",
            "Near-black surfaces with a violet accent, easy on the eyes at night.",
            "dark",
            &colors![
                "background-primary" => "#0e0b14",
                "background-secondary" => "#0a0810",
                "background-tertiary" => "#06050a",
                "background-floating" => "#15111d",
                "background-modifier-hover" => "#ffffff0d",
                "background-modifier-selected" => "#8b5cf62e",
                "text-normal" => "#e6e1f0",
                "text-muted" => "#8f88a3",
                "header-primary" => "#f4f0ff",
                "interactive-normal" => "#a9a2bd",
                "interactive-hover" => "#e6e1f0",
                "interactive-active" => "#ffffff",
                "text-link" => "#b69cff",
                "brand" => "#8b5cf6",
                "border" => "#211b2e",
            ],
        ),
        builtin(
            "nord",
            "Nord",
            "The Nord palette: cool polar greys with frost-blue accents.",
            "dark",
            &colors![
                "background-primary" => "#2e3440",
                "background-secondary" => "#3b4252",
                "background-tertiary" => "#272c36",
                "background-floating" => "#3b4252",
                "background-modifier-hover" => "#434c5e80",
                "background-modifier-selected" => "#4c566a",
                "text-normal" => "#e5e9f0",
                "text-muted" => "#9aa5b8",
                "header-primary" => "#eceff4",
                "interactive-normal" => "#d8dee9",
                "interactive-hover" => "#eceff4",
                "interactive-active" => "#ffffff",
                "text-link" => "#88c0d0",
                "brand" => "#5e81ac",
                "border" => "#434c5e",
            ],
        ),
        builtin(
            "solarized-dark",
            "Solarized Dark",
            "Ethan Schoonover's Solarized, dark variant.",
            "dark",
            &colors![
                "background-primary" => "#002b36",
                "background-secondary" => "#073642",
                "background-tertiary" => "#00212b",
                "background-floating" => "#073642",
                "background-modifier-hover" => "#586e7533",
                "background-modifier-selected" => "#586e7555",
                "text-normal" => "#93a1a1",
                "text-muted" => "#657b83",
                "header-primary" => "#eee8d5",
                "interactive-normal" => "#839496",
                "interactive-hover" => "#eee8d5",
                "interactive-active" => "#fdf6e3",
                "text-link" => "#268bd2",
                "brand" => "#268bd2",
                "border" => "#0d4654",
            ],
        ),
        builtin(
            "rose-pine",
            "Rosé Pine",
            "Soho vibes: muted plum surfaces with rose and gold.",
            "dark",
            &colors![
                "background-primary" => "#191724",
                "background-secondary" => "#1f1d2e",
                "background-tertiary" => "#13111d",
                "background-floating" => "#26233a",
                "background-modifier-hover" => "#6e6a861a",
                "background-modifier-selected" => "#6e6a8633",
                "text-normal" => "#e0def4",
                "text-muted" => "#908caa",
                "header-primary" => "#e0def4",
                "interactive-normal" => "#908caa",
                "interactive-hover" => "#e0def4",
                "interactive-active" => "#ffffff",
                "text-link" => "#9ccfd8",
                "brand" => "#ebbcba",
                "border" => "#26233a",
            ],
        ),
        builtin(
            "paper",
            "Paper",
            "A calm light theme with warm whites and an ink-blue accent.",
            "light",
            &colors![
                "background-primary" => "#fbfaf7",
                "background-secondary" => "#f1efe9",
                "background-tertiary" => "#e6e3db",
                "background-floating" => "#ffffff",
                "background-modifier-hover" => "#0000000a",
                "background-modifier-selected" => "#2b59c31f",
                "text-normal" => "#2b2a27",
                "text-muted" => "#6f6c64",
                "header-primary" => "#151412",
                "interactive-normal" => "#5a5750",
                "interactive-hover" => "#2b2a27",
                "interactive-active" => "#151412",
                "text-link" => "#2b59c3",
                "brand" => "#2b59c3",
                "border" => "#dcd8ce",
            ],
        ),
    ]
}

impl Paths {
    pub fn themes(&self) -> PathBuf {
        self.root.join("themes")
    }

    pub fn theme(&self, id: &str) -> PathBuf {
        self.themes().join(format!("{id}.json"))
    }
}

/// Every theme: the built-ins, then `themes\*.json` (a user file replaces a built-in with the same id). Files that
/// don't parse, or whose name isn't a valid id, are skipped.
pub fn themes(paths: &Paths) -> Vec<ThemeEntry> {
    let mut all: BTreeMap<String, ThemeEntry> = builtins().into_iter().map(|entry| (entry.id.clone(), entry)).collect();
    if let Ok(entries) = fs::read_dir(paths.themes()) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|extension| extension != "json") {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|stem| stem.to_str()).map(str::to_owned) else { continue };
            if !valid_plugin_id(&id) {
                continue;
            }
            let Some(mut theme) = fs::read(&path).ok().and_then(|bytes| serde_json::from_slice::<Theme>(&bytes).ok()) else { continue };
            if theme.name.is_empty() {
                theme.name = id.clone();
            }
            all.insert(id.clone(), ThemeEntry { id, builtin: false, theme });
        }
    }
    let mut list: Vec<ThemeEntry> = all.into_values().collect();
    // Built-ins first, in the order they ship; then the user's, by name.
    let order = |entry: &ThemeEntry| builtins().iter().position(|b| b.id == entry.id && entry.builtin).unwrap_or(usize::MAX);
    list.sort_by(|a, b| order(a).cmp(&order(b)).then_with(|| a.theme.name.to_lowercase().cmp(&b.theme.name.to_lowercase())));
    list
}

/// The active theme, when the config names one that exists
pub fn active(paths: &Paths) -> Option<ThemeEntry> {
    let id = Config::load(paths).theme?;
    themes(paths).into_iter().find(|entry| entry.id == id)
}

/// Selects a theme (None: Discord's own colours). An id that names no theme is refused before anything is written.
pub fn select(paths: &Paths, id: Option<&str>) -> io::Result<()> {
    if let Some(id) = id
        && !themes(paths).iter().any(|entry| entry.id == id)
    {
        return Err(io::Error::new(io::ErrorKind::NotFound, "no such theme"));
    }
    let mut config = Config::load(paths);
    config.theme = id.map(str::to_owned);
    config.save(paths)
}

/// Saves a user theme from JSON text under `id`. Refuses an invalid id, text that isn't a theme, a theme with no valid
/// colour, and (unless `overwrite`) an id that is already a user theme.
pub fn import(paths: &Paths, id: &str, json: &str, overwrite: bool) -> Result<ThemeEntry, String> {
    if !valid_plugin_id(id) {
        return Err("a theme id is lowercase letters, digits and dashes".into());
    }
    let mut theme: Theme = serde_json::from_str(json).map_err(|error| format!("not a theme: {error}"))?;
    if theme.name.trim().is_empty() {
        theme.name = id.to_owned();
    }
    let (good, _) = theme.resolved();
    if good.is_empty() {
        return Err("the theme sets no colour Endcord knows".into());
    }
    let path = paths.theme(id);
    if path.exists() && !overwrite {
        return Err(format!("a theme called {id} already exists"));
    }
    let bytes = serde_json::to_vec_pretty(&theme).map_err(|error| error.to_string())?;
    write_atomic(&path, &bytes).map_err(|error| error.to_string())?;
    Ok(ThemeEntry { id: id.to_owned(), builtin: false, theme })
}

/// Deletes a user theme; a built-in can't be deleted. Deselects it when it was active.
pub fn delete(paths: &Paths, id: &str) -> Result<(), String> {
    if !valid_plugin_id(id) || !paths.theme(id).is_file() {
        return Err("no user theme with that id".into());
    }
    fs::remove_file(paths.theme(id)).map_err(|error| error.to_string())?;
    if Config::load(paths).theme.as_deref() == Some(id) && !themes(paths).iter().any(|entry| entry.id == id) {
        select(paths, None).map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> Paths {
        let root = std::env::temp_dir().join(format!("endcord-theme-{name}-{}", std::process::id()));
        _ = fs::remove_dir_all(&root);
        Paths::at(root)
    }

    #[test]
    fn colours_parse() {
        assert_eq!(Rgba::parse("#ff0000").unwrap().to_u32(), 0xff0000ff);
        assert_eq!(Rgba::parse("#0f08").unwrap_or(Rgba { r: 9.0, g: 9.0, b: 9.0, a: 9.0 }).r, 9.0, "4 digits is not a format");
        assert_eq!(Rgba::parse("#fff").unwrap().to_u32(), 0xffffffff);
        assert_eq!(Rgba::parse("#11223344").unwrap().to_u32(), 0x11223344);
        assert!(Rgba::parse("red").is_none());
        assert!(Rgba::parse("#gg0000").is_none());
    }

    #[test]
    fn hsla_matches_known_values() {
        let red = Rgba::parse("#ff0000").unwrap().to_hsla();
        assert!((red.h - 0.0).abs() < 1e-6 && (red.s - 1.0).abs() < 1e-6 && (red.l - 0.5).abs() < 1e-6);
        let blue = Rgba::parse("#0000ff").unwrap().to_hsla();
        assert!((blue.h - 2.0 / 3.0).abs() < 1e-6);
        let grey = Rgba::parse("#808080").unwrap().to_hsla();
        assert_eq!(grey.s, 0.0);
    }

    #[test]
    fn the_friendly_tokens_are_the_ones_the_patcher_maps() {
        let friendly: Vec<&str> = crate::theme_patch::FRIENDLY.iter().map(|(name, _, _)| *name).collect();
        let tokens: Vec<&str> = TOKENS.iter().map(|(name, _)| *name).collect();
        assert_eq!(friendly, tokens);
    }

    #[test]
    fn every_builtin_is_valid() {
        let all = builtins();
        assert!(all.len() >= 5);
        for entry in &all {
            assert!(valid_plugin_id(&entry.id), "{}", entry.id);
            let (good, problems) = entry.theme.resolved();
            assert!(problems.is_empty(), "{}: {problems:?}", entry.id);
            assert!(!good.is_empty());
            assert!(entry.theme.base == "dark" || entry.theme.base == "light");
        }
    }

    #[test]
    fn select_import_and_delete() {
        let paths = scratch("flow");
        assert!(active(&paths).is_none());
        assert!(select(&paths, Some("nope")).is_err());
        select(&paths, Some("nord")).unwrap();
        assert_eq!(active(&paths).unwrap().id, "nord");

        let json = r##"{"name":"Mine","colors":{"brand":"#ff00ff","Not A Token":"#000000"}}"##;
        let entry = import(&paths, "mine", json, false).unwrap();
        assert!(!entry.builtin);
        assert!(import(&paths, "mine", json, false).is_err(), "no silent overwrite");
        assert!(import(&paths, "../x", json, false).is_err());
        assert!(import(&paths, "empty", r##"{"colors":{"Bad Name":"#000"}}"##, false).is_err());
        assert!(import(&paths, "raw", r##"{"colors":{"text-default":"#123"}}"##, false).is_ok(), "Discord's own token names are accepted");
        assert!(themes(&paths).iter().any(|entry| entry.id == "mine"));

        select(&paths, Some("mine")).unwrap();
        delete(&paths, "mine").unwrap();
        assert!(active(&paths).is_none(), "deleting the active theme deselects it");
        assert!(delete(&paths, "nord").is_err(), "a built-in can't be deleted");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn a_user_file_replaces_a_builtin() {
        let paths = scratch("replace");
        fs::create_dir_all(paths.themes()).unwrap();
        fs::write(paths.theme("nord"), r##"{"name":"My Nord","colors":{"brand":"#123456"}}"##).unwrap();
        let list = themes(&paths);
        let nord = list.iter().find(|entry| entry.id == "nord").unwrap();
        assert!(!nord.builtin);
        assert_eq!(nord.theme.name, "My Nord");
        assert_eq!(list.iter().filter(|entry| entry.id == "nord").count(), 1);
        _ = fs::remove_dir_all(&paths.root);
    }
}
