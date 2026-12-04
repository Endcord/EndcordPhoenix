//! Applying a theme to Discord's own theme file. Phoenix keeps its four built-in themes (`dark`, `light`, `midnight`,
//! `darker`) as one JSON text in its read-only data, parsed once on first use; every colour is a `"#rrggbbaa"` string.
//! The loader rewrites those strings in place before Discord parses them, so lengths never change and nothing has to
//! be repointed. This module is the pure half: find every colour's byte span, and work out what to write.
//!
//! A theme fills **every** slot with its base theme's colours and then its own, so it looks the same whichever
//! appearance is picked in Discord's settings. Its colours come in two kinds:
//! - Endcord's friendly tokens (`theme::TOKENS`, Discord's classic names like `background-primary`). Each stands for a
//!   few of Discord's design tokens (anchors); tokens that share an anchor's colour in the base theme follow it, except
//!   for colours so common that following them would recolour unrelated things.
//! - Any of Discord's own token names (`text-default`, `background-base-lower`, …), set exactly. Unknown names are
//!   reported and skipped.

use std::collections::BTreeMap;
use std::ops::Range;

use crate::theme::{Rgba, Theme};

/// One theme of the file: its id and where each colour value sits
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    pub id: String,
    /// Token name, and the span of the 8 hex digits (after the `#`) in the file
    pub colors: Vec<(String, Range<usize>)>,
}

/// The theme file's slots
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeFile {
    pub slots: Vec<Slot>,
}

/// What applying a theme writes, and what it couldn't use
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// Byte offset in the file, and the 8 lowercase hex digits to put there
    pub writes: Vec<(usize, [u8; 8])>,
    /// How many of Discord's tokens end up set by the theme (per slot)
    pub tokens_set: usize,
    pub skipped: Vec<String>,
}

/// The friendly tokens: anchors in Discord's token set, and whether tokens sharing the first anchor's colour follow
pub const FRIENDLY: &[(&str, &[&str], bool)] = &[
    ("background-primary", &["background-base-lower", "chat-background", "channel-background-default"], true),
    ("background-secondary", &["background-base-low"], true),
    ("background-tertiary", &["background-base-lowest", "app-frame-background"], true),
    (
        "background-floating",
        &[
            "background-surface-high",
            "background-surface-higher",
            "background-surface-highest",
            "modal-background",
            "bg-surface-raised",
            "chat-background-default",
        ],
        true,
    ),
    ("background-modifier-hover", &["interactive-background-hover", "background-mod-subtle"], false),
    (
        "background-modifier-selected",
        &["interactive-background-selected", "background-mod-strong", "interactive-background-active", "background-mod-normal"],
        false,
    ),
    ("text-normal", &["text-default"], true),
    ("text-muted", &["text-muted", "channels-default"], true),
    ("header-primary", &["text-strong"], false),
    ("interactive-normal", &["interactive-text-default", "interactive-icon-default", "text-subtle"], true),
    ("interactive-hover", &["interactive-text-hover", "interactive-icon-hover"], false),
    ("interactive-active", &["interactive-text-active", "interactive-icon-active"], false),
    ("text-link", &["text-link"], true),
    ("brand", &["background-brand", "control-primary-background-default", "text-brand", "control-brand-foreground"], true),
    ("border", &["border-normal", "border-subtle", "border-muted"], false),
];

/// Brand states that sit a little darker than the brand itself, and how much darker (lightness, 0..1)
const BRAND_SHADES: &[(&str, f32)] = &[("control-primary-background-hover", 0.05), ("control-primary-background-active", 0.10)];

/// A colour shared by more tokens than this in the base theme is too common to follow
const SPREAD_LIMIT: usize = 30;

/// Theme ids a theme's `base` may name
pub const BASES: &[&str] = &["dark", "light", "midnight", "darker"];

fn is_hex(byte: u8) -> bool {
    byte.is_ascii_hexdigit()
}

/// Finds every `"#rrggbbaa"` under `themes[i].colors` in Discord's theme file. Refuses a file that isn't shaped like one.
pub fn scan(text: &str) -> Result<ThemeFile, String> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|error| format!("the theme file doesn't parse: {error}"))?;
    let themes = value.get("themes").and_then(serde_json::Value::as_array).ok_or("the theme file has no themes list")?;
    let mut lexer = Lexer { text: text.as_bytes(), at: 0 };
    let mut slots = Vec::new();
    lexer.expect(b'{')?;
    loop {
        lexer.skip_ws();
        if lexer.peek() == Some(b'}') {
            break;
        }
        let key = lexer.string()?.0;
        lexer.expect(b':')?;
        if key == "themes" {
            lexer.expect(b'[')?;
            loop {
                lexer.skip_ws();
                if lexer.peek() == Some(b']') {
                    lexer.at += 1;
                    break;
                }
                slots.push(lexer.theme()?);
                lexer.skip_ws();
                if lexer.peek() == Some(b',') {
                    lexer.at += 1;
                }
            }
        } else {
            lexer.skip_value()?;
        }
        lexer.skip_ws();
        if lexer.peek() == Some(b',') {
            lexer.at += 1;
        }
    }
    if slots.len() != themes.len() || slots.is_empty() {
        return Err(format!("found {} themes, the file lists {}", slots.len(), themes.len()));
    }
    let first: Vec<&str> = slots[0].colors.iter().map(|(name, _)| name.as_str()).collect();
    if slots.iter().any(|slot| slot.colors.iter().map(|(name, _)| name.as_str()).ne(first.iter().copied())) {
        return Err("the themes don't list the same tokens".into());
    }
    Ok(ThemeFile { slots })
}

struct Lexer<'a> {
    text: &'a [u8],
    at: usize,
}

impl Lexer<'_> {
    fn peek(&self) -> Option<u8> {
        self.text.get(self.at).copied()
    }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(|b| b.is_ascii_whitespace()) {
            self.at += 1;
        }
    }

    fn expect(&mut self, byte: u8) -> Result<(), String> {
        self.skip_ws();
        if self.peek() == Some(byte) {
            self.at += 1;
            Ok(())
        } else {
            Err(format!("expected {:?} at byte {}", byte as char, self.at))
        }
    }

    /// A string; returns its unescaped text (escapes are kept as-is, which is enough for keys) and the span inside the
    /// quotes
    fn string(&mut self) -> Result<(String, Range<usize>), String> {
        self.expect(b'"')?;
        let start = self.at;
        while let Some(byte) = self.peek() {
            match byte {
                b'"' => {
                    let span = start..self.at;
                    self.at += 1;
                    return Ok((String::from_utf8_lossy(&self.text[span.clone()]).into_owned(), span));
                }
                b'\\' => self.at += 2,
                _ => self.at += 1,
            }
        }
        Err("unterminated string".into())
    }

    fn skip_value(&mut self) -> Result<(), String> {
        self.skip_ws();
        match self.peek() {
            Some(b'"') => self.string().map(|_| ()),
            Some(open @ (b'{' | b'[')) => {
                let close = if open == b'{' { b'}' } else { b']' };
                self.at += 1;
                loop {
                    self.skip_ws();
                    if self.peek() == Some(close) {
                        self.at += 1;
                        return Ok(());
                    }
                    if open == b'{' {
                        self.string()?;
                        self.expect(b':')?;
                    }
                    self.skip_value()?;
                    self.skip_ws();
                    if self.peek() == Some(b',') {
                        self.at += 1;
                    }
                }
            }
            Some(_) => {
                while self.peek().is_some_and(|b| !matches!(b, b',' | b'}' | b']') && !b.is_ascii_whitespace()) {
                    self.at += 1;
                }
                Ok(())
            }
            None => Err("the file ends inside a value".into()),
        }
    }

    /// One theme object: its `id` and the spans of its `colors`
    fn theme(&mut self) -> Result<Slot, String> {
        self.expect(b'{')?;
        let mut id = None;
        let mut colors = Vec::new();
        loop {
            self.skip_ws();
            if self.peek() == Some(b'}') {
                self.at += 1;
                break;
            }
            let key = self.string()?.0;
            self.expect(b':')?;
            match key.as_str() {
                "id" => id = Some(self.string()?.0),
                "colors" => {
                    self.expect(b'{')?;
                    loop {
                        self.skip_ws();
                        if self.peek() == Some(b'}') {
                            self.at += 1;
                            break;
                        }
                        let name = self.string()?.0;
                        self.expect(b':')?;
                        let (value, span) = self.string()?;
                        if value.len() == 9 && value.starts_with('#') && value.bytes().skip(1).all(is_hex) {
                            colors.push((name, span.start + 1..span.end));
                        }
                        self.skip_ws();
                        if self.peek() == Some(b',') {
                            self.at += 1;
                        }
                    }
                }
                _ => self.skip_value()?,
            }
            self.skip_ws();
            if self.peek() == Some(b',') {
                self.at += 1;
            }
        }
        Ok(Slot { id: id.ok_or("a theme has no id")?, colors })
    }
}

fn parse_hex8(bytes: &[u8]) -> Option<u32> {
    std::str::from_utf8(bytes).ok().and_then(|text| u32::from_str_radix(text, 16).ok())
}

fn hex8(value: u32) -> [u8; 8] {
    let text = format!("{value:08x}");
    let mut out = [0u8; 8];
    out.copy_from_slice(text.as_bytes());
    out
}

/// `#rgb`/`#rrggbb`/`#rrggbbaa` as `0xRRGGBBAA`
fn packed(color: &str) -> Option<u32> {
    Rgba::parse(color).map(Rgba::to_u32)
}

/// `value` with its lightness lowered by `amount` (0..1), alpha kept
fn darker(value: u32, amount: f32) -> u32 {
    let rgba = Rgba {
        r: ((value >> 24) & 0xff) as f32 / 255.0,
        g: ((value >> 16) & 0xff) as f32 / 255.0,
        b: ((value >> 8) & 0xff) as f32 / 255.0,
        a: (value & 0xff) as f32 / 255.0,
    };
    let hsla = rgba.to_hsla();
    let l = (hsla.l - amount).clamp(0.0, 1.0);
    let (r, g, b) = hsl_to_rgb(hsla.h, hsla.s, l);
    Rgba { r, g, b, a: rgba.a }.to_u32()
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (f32, f32, f32) {
    if s == 0.0 {
        return (l, l, l);
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let channel = |mut t: f32| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    (channel(h + 1.0 / 3.0), channel(h), channel(h - 1.0 / 3.0))
}

/// What to write so every slot of `file` (whose bytes are `text`) shows `theme`
pub fn plan(text: &[u8], file: &ThemeFile, theme: &Theme) -> Result<Plan, String> {
    let base_id = if theme.base.is_empty() { "dark" } else { theme.base.as_str() };
    let base = file.slots.iter().find(|slot| slot.id == base_id).ok_or_else(|| format!("Discord has no {base_id:?} theme to start from"))?;
    let base_values: BTreeMap<&str, u32> = base.colors.iter().filter_map(|(name, span)| Some((name.as_str(), parse_hex8(text.get(span.clone())?)?))).collect();
    let mut shared: BTreeMap<u32, Vec<&str>> = BTreeMap::new();
    for (name, value) in &base_values {
        shared.entry(*value).or_default().push(name);
    }

    let mut desired: BTreeMap<&str, u32> = base_values.clone();
    let mut set: BTreeMap<&str, ()> = BTreeMap::new();
    let mut skipped = Vec::new();

    // Friendly tokens first, so an exact Discord token in the same theme wins over them.
    for (friendly, anchors, spread) in FRIENDLY {
        let Some(color) = theme.colors.get(*friendly) else { continue };
        let Some(value) = packed(color) else {
            skipped.push(format!("{friendly}: {color:?} isn't a colour"));
            continue;
        };
        let mut targets: Vec<&str> = anchors.iter().copied().filter(|anchor| base_values.contains_key(anchor)).collect();
        if targets.is_empty() {
            skipped.push(format!("{friendly}: this Discord build has none of its tokens"));
            continue;
        }
        if *spread
            && let Some(followers) = base_values.get(targets[0]).and_then(|first| shared.get(first))
            && followers.len() <= SPREAD_LIMIT
        {
            targets.extend(followers.iter().copied());
        }
        for target in targets {
            desired.insert(target, value);
            set.insert(target, ());
        }
        if *friendly == "brand" {
            for (shade, amount) in BRAND_SHADES {
                if base_values.contains_key(shade) {
                    desired.insert(shade, darker(value, *amount));
                    set.insert(shade, ());
                }
            }
        }
    }
    for (name, color) in &theme.colors {
        if FRIENDLY.iter().any(|(friendly, _, _)| friendly == name) {
            continue;
        }
        let Some(value) = packed(color) else {
            skipped.push(format!("{name}: {color:?} isn't a colour"));
            continue;
        };
        match base_values.get_key_value(name.as_str()) {
            Some((known, _)) => {
                desired.insert(known, value);
                set.insert(known, ());
            }
            None => skipped.push(format!("{name}: not a token this Discord build has")),
        }
    }

    let mut writes = Vec::new();
    for slot in &file.slots {
        for (name, span) in &slot.colors {
            let Some(&value) = desired.get(name.as_str()) else { continue };
            let current = text.get(span.clone()).and_then(parse_hex8);
            if current != Some(value) {
                writes.push((span.start, hex8(value)));
            }
        }
    }
    Ok(Plan { writes, tokens_set: set.len(), skipped })
}

/// Applies `plan` to a copy of the file, for tests and for checking a plan before writing it to memory
pub fn apply_to(text: &mut [u8], plan: &Plan) {
    for (at, hex) in &plan.writes {
        if let Some(target) = text.get_mut(*at..*at + 8) {
            target.copy_from_slice(hex);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small file in Discord's shape: four themes, the same sorted tokens in each, plus other sections
    fn sample() -> String {
        let theme = |id: &str, values: [&str; 6]| {
            format!(
                r##"{{
      "name": "{id}", "id": "{id}", "mode": "dark",
      "colors": {{
        "background-base-lower": "{}",
        "background-brand": "{}",
        "chat-background": "{}",
        "control-primary-background-default": "{}",
        "control-primary-background-hover": "{}",
        "text-default": "{}"
      }},
      "shadows": {{ "x": {{ "color": "#00000080", "blur": 4 }} }},
      "high_contrast": {{ "text-default": "#ffffffff" }}
    }}"##,
                values[0], values[1], values[2], values[3], values[4], values[5]
            )
        };
        format!(
            r##"{{
  "name": "Mana", "author": "Discord",
  "themes": [
    {},
    {},
    {},
    {}
  ]
}}"##,
            theme("dark", ["#323339ff", "#5865f2ff", "#323339ff", "#5865f2ff", "#4752c4ff", "#f3f3f4ff"]),
            theme("light", ["#fbfbfbff", "#5865f2ff", "#ffffffff", "#5865f2ff", "#4752c4ff", "#2e2e34ff"]),
            theme("midnight", ["#000000ff", "#5865f2ff", "#000000ff", "#5865f2ff", "#4752c4ff", "#d4d5d8ff"]),
            theme("darker", ["#1a1a1eff", "#5865f2ff", "#323339ff", "#5865f2ff", "#4752c4ff", "#efeff1ff"])
        )
    }

    fn value_of(text: &[u8], file: &ThemeFile, slot: &str, name: &str) -> String {
        let slot = file.slots.iter().find(|s| s.id == slot).unwrap();
        let span = slot.colors.iter().find(|(n, _)| n == name).unwrap().1.clone();
        String::from_utf8(text[span].to_vec()).unwrap()
    }

    #[test]
    fn scans_the_colour_spans_of_every_theme_and_only_colors() {
        let text = sample();
        let file = scan(&text).unwrap();
        assert_eq!(file.slots.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), BASES);
        for slot in &file.slots {
            assert_eq!(slot.colors.len(), 6, "shadows and high_contrast are not colours here");
            for (_, span) in &slot.colors {
                assert_eq!(span.len(), 8);
                assert_eq!(text.as_bytes()[span.start - 1], b'#');
            }
        }
        assert_eq!(value_of(text.as_bytes(), &file, "darker", "background-base-lower"), "1a1a1eff");
    }

    #[test]
    fn refuses_what_isnt_a_theme_file() {
        assert!(scan("{}").is_err());
        assert!(scan("not json").is_err());
        assert!(scan(r#"{"themes": []}"#).is_err());
    }

    #[test]
    fn a_theme_fills_every_slot_from_its_base_then_its_colours() {
        let text = sample();
        let file = scan(&text).unwrap();
        let mut theme = Theme { base: "dark".into(), ..Theme::default() };
        theme.colors.insert("background-primary".into(), "#112233".into());
        theme.colors.insert("text-default".into(), "#abcdef80".into());
        theme.colors.insert("no-such-token".into(), "#000000".into());
        theme.colors.insert("text-normal".into(), "nonsense".into());
        let plan = plan(text.as_bytes(), &file, &theme).unwrap();
        let mut patched = text.clone().into_bytes();
        apply_to(&mut patched, &plan);
        let after = std::str::from_utf8(&patched).unwrap();
        assert!(serde_json::from_str::<serde_json::Value>(after).is_ok(), "still valid JSON");
        assert_eq!(after.len(), text.len(), "lengths never change");
        for slot in BASES {
            // background-primary's anchors and the token sharing their colour follow it
            assert_eq!(value_of(&patched, &file, slot, "background-base-lower"), "112233ff");
            assert_eq!(value_of(&patched, &file, slot, "chat-background"), "112233ff");
            // an exact Discord token is set exactly
            assert_eq!(value_of(&patched, &file, slot, "text-default"), "abcdef80");
            // what the theme leaves alone comes from its base in every slot
            assert_eq!(value_of(&patched, &file, slot, "background-brand"), "5865f2ff");
        }
        assert!(plan.skipped.iter().any(|s| s.starts_with("no-such-token")));
        assert!(plan.skipped.iter().any(|s| s.starts_with("text-normal")));
        // high_contrast and shadows are untouched
        assert!(after.contains(r##""high_contrast": { "text-default": "#ffffffff" }"##));
        assert!(after.contains(r##""color": "#00000080""##));
    }

    #[test]
    fn brand_carries_its_hover_shade() {
        let text = sample();
        let file = scan(&text).unwrap();
        let mut theme = Theme::default();
        theme.colors.insert("brand".into(), "#8b5cf6".into());
        let plan = plan(text.as_bytes(), &file, &theme).unwrap();
        let mut patched = text.into_bytes();
        apply_to(&mut patched, &plan);
        assert_eq!(value_of(&patched, &file, "light", "background-brand"), "8b5cf6ff");
        assert_eq!(value_of(&patched, &file, "light", "control-primary-background-default"), "8b5cf6ff");
        let hover = value_of(&patched, &file, "light", "control-primary-background-hover");
        assert_ne!(hover, "8b5cf6ff");
        assert_ne!(hover, "4752c4ff", "the hover follows the new brand");
    }

    #[test]
    fn a_light_base_fills_dark_slots_with_light_colours() {
        let text = sample();
        let file = scan(&text).unwrap();
        let theme = Theme { base: "light".into(), ..Theme::default() };
        let plan = plan(text.as_bytes(), &file, &theme).unwrap();
        let mut patched = text.into_bytes();
        apply_to(&mut patched, &plan);
        assert_eq!(value_of(&patched, &file, "midnight", "text-default"), "2e2e34ff");
        assert!(super::plan(&patched, &file, &Theme { base: "nowhere".into(), ..Theme::default() }).is_err());
    }

    #[test]
    fn darker_lowers_lightness_only() {
        let base = 0x8080_80ff;
        let out = darker(base, 0.1);
        assert!(out < base);
        assert_eq!(out & 0xff, 0xff);
        assert_eq!(darker(0x0000_00ff, 0.5), 0x0000_00ff);
    }
}
