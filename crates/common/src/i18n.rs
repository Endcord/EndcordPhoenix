//! Endcord's pages in another language. English text is the key, as in Electron Endcord, so anything nobody translated
//! shows in English. Turkish comes from Electron Endcord's tables where the English is the same (`i18n_tr.rs`).

use crate::i18n_tr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Language {
    #[default]
    English,
    Turkish,
}

impl Language {
    pub const ALL: [Language; 2] = [Language::English, Language::Turkish];

    pub fn code(self) -> &'static str {
        match self {
            Language::English => "en",
            Language::Turkish => "tr",
        }
    }

    /// The language's own name for itself
    pub fn name(self) -> &'static str {
        match self {
            Language::English => "English",
            Language::Turkish => "Türkçe",
        }
    }

    /// From the config's `language`, English for anything else
    pub fn from_code(code: Option<&str>) -> Self {
        Language::ALL.into_iter().find(|language| Some(language.code()) == code).unwrap_or_default()
    }
}

/// `text` in `language`, or None when there's nothing to change
pub fn translate(language: Language, text: &str) -> Option<String> {
    if language == Language::English || text.trim().is_empty() {
        return None;
    }
    if let Some(found) = exact(text, i18n_tr::EXACT) {
        return Some(found);
    }
    // Prefer a pattern that covers several sentences. Otherwise split on ". " and look each one up, so a one-sentence
    // pattern's `{}` can't take in the rest.
    let pattern = fill(text, i18n_tr::PATTERNS);
    if pattern.as_ref().is_some_and(|(_, template)| template.contains(". ")) {
        return pattern.map(|(found, _)| found);
    }
    let sentences: Vec<&str> = text.split(". ").collect();
    if sentences.len() > 1 {
        let translated: Vec<Option<String>> = sentences.iter().map(|sentence| whole(sentence)).collect();
        if translated.iter().all(Option::is_some) {
            return Some(translated.into_iter().flatten().collect::<Vec<_>>().join(". "));
        }
    }
    pattern.map(|(found, _)| found)
}

fn exact(text: &str, table: &[(&str, &str)]) -> Option<String> {
    table.binary_search_by(|(english, _)| (*english).cmp(text)).ok().map(|at| table[at].1.to_owned())
}

/// A whole line: an exact entry, or the pattern that fits with the most fixed text
fn whole(text: &str) -> Option<String> {
    exact(text, i18n_tr::EXACT).or_else(|| fill(text, i18n_tr::PATTERNS).map(|(found, _)| found))
}

/// A part copied into a pattern: an exact entry, a nested pattern, or as it is
fn part(text: &str) -> String {
    whole(text).or_else(|| fill(text, i18n_tr::NESTED).map(|(found, _)| found)).unwrap_or_else(|| text.to_owned())
}

/// The pattern that fits `text` with the most fixed text, filled in, and its English
fn fill(text: &str, patterns: &[(&'static str, &'static str)]) -> Option<(String, &'static str)> {
    let (english, template, parts) =
        patterns.iter().filter_map(|(english, turkish)| Some((*english, *turkish, captures(english, text)?))).max_by_key(|(english, _, _)| english.len())?;
    let mut out = String::new();
    let mut next = 0;
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else { break };
        let inside = &after[..close];
        let index = if inside.is_empty() {
            next += 1;
            Some(next - 1)
        } else {
            inside.parse::<usize>().ok()
        };
        match index.and_then(|index| parts.get(index)) {
            Some(value) => out.push_str(value),
            None => {
                out.push('{');
                out.push_str(inside);
                out.push('}');
            }
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    Some((out, english))
}

/// What a part of a pattern may hold
#[derive(Clone, Copy, PartialEq)]
enum Slot {
    /// `{}`: any text, translated where it can be
    Any,
    /// `{#}`: digits
    Number,
    /// `{=}`: names (plugins, files, what someone typed), copied as they are; only the "and" of a list is translated
    Names,
    /// `{w}`: one word, translated where it can be
    Word,
    /// `{~}`: text that has a translation of its own, or the pattern doesn't fit
    Known,
}

/// A part as it goes into the Turkish, or None when it doesn't fit its slot
fn put(slot: Slot, found: &str) -> Option<String> {
    match slot {
        Slot::Any => Some(part(found)),
        Slot::Number => found.bytes().all(|byte| byte.is_ascii_digit()).then(|| found.to_owned()),
        Slot::Names => Some(match found.rsplit_once(" and ") {
            Some((rest, last)) => format!("{rest} ve {last}"),
            None => found.to_owned(),
        }),
        Slot::Word => (!found.contains(char::is_whitespace)).then(|| part(found)),
        Slot::Known => whole(found).or_else(|| fill(found, i18n_tr::NESTED).map(|(found, _)| found)),
    }
}

/// The parts of `text` where `template` has a slot (see [`Slot`]), each as it goes into the Turkish, if the rest of it
/// matches. Each part is the shortest that lets the next fixed text follow.
fn captures(template: &str, text: &str) -> Option<Vec<String>> {
    const SLOTS: [(&str, Slot); 5] = [("{}", Slot::Any), ("{#}", Slot::Number), ("{=}", Slot::Names), ("{w}", Slot::Word), ("{~}", Slot::Known)];
    let mut pieces = Vec::new();
    let mut slots = Vec::new();
    let mut rest = template;
    'scan: while let Some(open) = rest.find('{') {
        for (marker, slot) in SLOTS {
            if rest[open..].starts_with(marker) {
                pieces.push(&rest[..open]);
                slots.push(slot);
                rest = &rest[open + marker.len()..];
                continue 'scan;
            }
        }
        break;
    }
    pieces.push(rest);
    if pieces.len() < 2 {
        return None;
    }
    let mut rest = text.strip_prefix(pieces[0])?;
    let mut parts = Vec::new();
    for (index, piece) in pieces[1..].iter().enumerate() {
        let last = index == pieces.len() - 2;
        let at = if last {
            if !rest.ends_with(piece) {
                return None;
            }
            rest.len() - piece.len()
        } else {
            rest.find(piece)?
        };
        let found = &rest[..at];
        if found.is_empty() {
            return None;
        }
        parts.push(put(slots[index], found)?);
        rest = &rest[at + piece.len()..];
    }
    rest.is_empty().then_some(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tr(text: &str) -> Option<String> {
        translate(Language::Turkish, text)
    }

    #[test]
    fn the_table_is_sorted_for_its_binary_search() {
        assert!(i18n_tr::EXACT.windows(2).all(|pair| pair[0].0 < pair[1].0));
    }

    #[test]
    fn whole_strings_and_patterns_are_translated_and_english_stays() {
        assert_eq!(tr("Plugins").as_deref(), Some("Eklentiler"));
        assert_eq!(tr("Developer").as_deref(), Some("Geliştirici"));
        assert_eq!(tr("Total 66").as_deref(), Some("Toplam 66"));
        assert_eq!(tr("Up to date · checked 5 min ago").as_deref(), Some("Güncel · 5 dk önce denetlendi"), "a part is translated too");
        assert_eq!(tr("Search 24 decorations…").as_deref(), Some("24 dekorasyon içinde ara…"));
        assert_eq!(tr("Alpha crashed Discord on this build").as_deref(), Some("Alpha bu sürümde Discord'u çökertti"));
        assert_eq!(tr("Alpha and Beta crashed Discord on this build").as_deref(), Some("Alpha ve Beta bu sürümde Discord'u çökertti"), "a list inside a line");
        assert_eq!(tr("Alpha didn't start (it threw). Beta logged 9 errors").as_deref(), Some("Alpha başlamadı (it threw). Beta 9 hata kaydetti"));
        assert_eq!(tr("BoldText"), None, "names stay");
        assert_eq!(tr("New Rocker"), None, "a font's name isn't a count");
        assert_eq!(tr("Message Logger crashed Discord on this build").as_deref(), Some("Message Logger bu sürümde Discord'u çökertti"), "names stay");
        assert_eq!(tr("No plugins match \"Plugins\"").as_deref(), Some("\"Plugins\" ile eşleşen eklenti yok"), "what was typed stays");
        assert_eq!(tr("Endcord is great with friends"), None, "a description isn't a status");
        assert_eq!(tr("Failed to load the thing"), None);
        assert_eq!(tr("Failed 5 min ago").as_deref(), Some("Başarısız, 5 dk önce"));
        assert_eq!(tr("New 3").as_deref(), Some("Yeni 3"));
        assert_eq!(tr("Something nobody translated"), None);
        assert_eq!(translate(Language::English, "Plugins"), None);
        assert_eq!(tr("Not working on this Discord build: gateway.frame").as_deref(), Some("Bu Discord sürümünde çalışmayanlar: gateway.frame"));
    }

    #[test]
    fn languages_come_from_their_codes() {
        assert_eq!(Language::from_code(Some("tr")), Language::Turkish);
        assert_eq!(Language::from_code(Some("xx")), Language::English);
        assert_eq!(Language::from_code(None), Language::English);
    }
}
