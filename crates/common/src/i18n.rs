use crate::page::{Block, Button, Card, Dropdown, Item, Page};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{LazyLock, RwLock};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    En,
    Tr,
    Ru,
    Es,
    Fr,
}

static ACTIVE: RwLock<Language> = RwLock::new(Language::En);
type Dictionary = HashMap<String, String>;

macro_rules! dictionary {
    ($file:literal) => {{
        static DATA: LazyLock<Dictionary> =
            LazyLock::new(|| serde_json::from_str(include_str!(concat!("../locales/", $file, ".json"))).expect("validated locale"));
        &*DATA
    }};
}

impl Language {
    pub const ALL: [Self; 5] = [Self::En, Self::Tr, Self::Ru, Self::Es, Self::Fr];

    pub fn label(self) -> &'static str {
        match self {
            Self::En => "English (English)",
            Self::Tr => "Türkçe (Turkish)",
            Self::Ru => "Русский (Russian)",
            Self::Es => "Español (Spanish)",
            Self::Fr => "Français (French)",
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Tr => "tr",
            Self::Ru => "ru",
            Self::Es => "es",
            Self::Fr => "fr",
        }
    }

    pub fn activate(self) {
        *ACTIVE.write().unwrap_or_else(|error| error.into_inner()) = self;
    }

    pub fn active() -> Self {
        *ACTIVE.read().unwrap_or_else(|error| error.into_inner())
    }

    fn dictionary(self) -> Option<&'static Dictionary> {
        match self {
            Self::En => None,
            Self::Tr => Some(dictionary!("tr")),
            Self::Ru => Some(dictionary!("ru")),
            Self::Es => Some(dictionary!("es")),
            Self::Fr => Some(dictionary!("fr")),
        }
    }

    pub fn text(self, source: &str) -> &str {
        self.dictionary().and_then(|d| d.get(source).map(String::as_str)).unwrap_or(source)
    }

    pub(crate) fn results(self, count: usize) -> String {
        let noun = match self {
            Self::Ru if (11..=14).contains(&(count % 100)) => "результатов",
            Self::Ru => match count % 10 {
                1 => "результат",
                2..=4 => "результата",
                _ => "результатов",
            },
            Self::Tr => "sonuç",
            Self::Es if count == 1 => "resultado",
            Self::Es => "resultados",
            Self::Fr if count < 2 => "résultat",
            Self::Fr => "résultats",
            Self::En if count == 1 => "result",
            Self::En => "results",
        };
        format!("{count} {noun}")
    }

    pub fn sidebar(self, label: &'static str) -> &'static str {
        self.dictionary().and_then(|d| d.get(label).map(String::as_str)).unwrap_or(label)
    }

    pub fn render(self, source: &str, values: &[&str]) -> String {
        let mut rest = self.text(source);
        let mut result = String::with_capacity(rest.len());
        while let Some((prefix, tail)) = rest.split_once('{') {
            result.push_str(prefix);
            if let Some((key, suffix)) = tail.split_once('}')
                && let Some(value) = key.parse::<usize>().ok().and_then(|i| values.get(i))
            {
                result.push_str(value);
                rest = suffix;
            } else {
                result.push('{');
                rest = tail;
            }
        }
        result.push_str(rest);
        result
    }

    fn replace(self, value: &mut String) {
        if let Some(text) = self.dictionary().and_then(|d| d.get(value.as_str())) {
            value.clear();
            value.push_str(text);
        }
    }

    fn buttons(self, buttons: &mut [Button]) {
        for button in buttons {
            self.replace(&mut button.label);
        }
    }

    fn dropdown(self, menu: &mut Dropdown) {
        self.replace(&mut menu.text);
        self.buttons(&mut menu.options);
        if let Some((search, _)) = &mut menu.search {
            if menu.searchable && self != Self::En {
                let total = menu.options.len() + menu.more;
                search.placeholder =
                    if search.query.is_empty() { self.render("Search options ({0})…", &[&total.to_string()]) } else { self.text("Search options…").into() };
            } else {
                self.replace(&mut search.placeholder);
            }
        }
    }

    fn items(self, items: &mut [Item]) {
        for item in items {
            match item {
                Item::Button { button, .. } | Item::Warning { button, .. } => self.replace(&mut button.label),
                Item::Dropdown { dropdown, .. } => self.dropdown(dropdown),
                Item::Choices { choices, .. } => self.buttons(choices),
                Item::Text { text, placeholder: true, .. } | Item::Color { text, placeholder: true, .. } => self.replace(text),
                _ => {}
            }
            match item {
                Item::Switch { label, description, .. }
                | Item::Button { label, description, .. }
                | Item::Choices { label, description, .. }
                | Item::Dropdown { label, description, .. }
                | Item::Text { label, description, .. }
                | Item::Color { label, description, .. }
                | Item::Warning { title: label, text: description, .. } => {
                    self.replace(label);
                    self.replace(description);
                }
                Item::Note(text) => self.replace(text),
                Item::Static { line, .. } => self.replace(&mut line.text),
                Item::KeyValue { key, .. } => self.replace(key),
            }
        }
    }

    pub(crate) fn translate(self, page: &mut Page) {
        if self == Self::En {
            return;
        }
        let header = &mut page.header;
        self.replace(&mut header.title);
        self.replace(&mut header.subtitle);
        if let Some(status) = &mut header.status {
            self.replace(&mut status.text);
        }
        self.buttons(&mut header.buttons);
        for button in &mut header.filters {
            if let Some((name, count)) = button.label.rsplit_once(' ')
                && count.parse::<usize>().is_ok()
            {
                button.label = format!("{} {count}", self.text(name));
            } else {
                self.replace(&mut button.label);
            }
        }
        for block in &mut page.blocks {
            match block {
                Block::Section(section) => {
                    self.replace(&mut section.title);
                    self.items(&mut section.items);
                }
                Block::Actions { title, buttons } => {
                    self.replace(title);
                    self.buttons(buttons);
                }
                Block::Search { search, dropdowns } => {
                    self.replace(&mut search.placeholder);
                    for menu in dropdowns {
                        self.dropdown(menu);
                    }
                }
                Block::Grid(grid) => {
                    self.replace(&mut grid.title);
                    for card in &mut grid.cards {
                        match card {
                            Card::Plugin { description, tags, .. } => {
                                self.replace(description);
                                for tag in tags {
                                    self.replace(&mut tag.text);
                                }
                            }
                            Card::Stat { label, detail, .. } => {
                                self.replace(label);
                                self.replace(&mut detail.text);
                            }
                        }
                    }
                    if let Some(popup) = &mut grid.popup {
                        self.replace(&mut popup.description);
                        if let Some(warning) = &mut popup.warning {
                            self.replace(warning);
                        }
                        for permission in &mut popup.permissions {
                            if let Some(host) = permission.strip_prefix("Can connect to ") {
                                *permission = self.render("Can connect to {0}", &[host]);
                            } else {
                                self.replace(permission);
                            }
                        }
                        self.items(&mut popup.items);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn translated_command_examples_keep_their_syntax() {
        for language in super::Language::ALL {
            for (source, example) in [
                (
                    "Send your message in color: /color <color> [background] [bold|underline] <message>",
                    "/color <color> [background] [bold|underline] <message>",
                ),
                ("Send a time everyone sees in their own time zone: /timestamp 2026-12-24 18:00 R", "/timestamp 2026-12-24 18:00 R"),
                ("Send a message quietly: /silent words", "/silent words"),
                ("Convert units: /convert 10 km to mi", "/convert 10 km to mi"),
                ("Check two colors, e.g. /contrast #fff #222", "/contrast #fff #222"),
            ] {
                assert!(language.text(source).contains(example), "{language:?}: {source}");
            }
        }
    }

    use super::*;
    #[test]
    fn user_input_is_preserved() {
        let mut page = Page::default();
        page.blocks.push(Block::Search {
            search: crate::page::Search { query: "Language".into(), placeholder: "Language".into(), ..Default::default() },
            dropdowns: Vec::new(),
        });
        Language::Ru.translate(&mut page);
        let Block::Search { search, .. } = &page.blocks[0] else { panic!() };
        assert_eq!(search.query, "Language");
        assert_eq!(search.placeholder, "Язык");
    }

    #[test]
    fn localized_placeholders_and_statistics() {
        let locale = Language::Ru;
        assert_eq!(locale.text("Display name"), "Отображаемое имя");
        assert_eq!(
            locale.text("Discord CDN image link (cdn.discordapp.com or media.discordapp.net)."),
            "Ссылка на изображение в CDN Discord (cdn.discordapp.com или media.discordapp.net)."
        );
        assert_eq!(locale.render("{0} h ago", &["4"]), "4 ч назад");
        assert_eq!(locale.render("{0} h ago", &["{1}"]), "{1} ч назад");
    }

    #[test]
    fn plugin_filters_and_labels() {
        for language in Language::ALL.into_iter().skip(1) {
            for source in ["Permissions", "Text readability", "Utility", "1 Month", "Gradient", "Pick a colour from the screen", "Clear search"] {
                assert_ne!(language.text(source), source, "{language:?}: {source}");
            }
            assert!(language.text("Link text, where {{NAME}} is the emoji's name").contains("{{NAME}}"));
        }
    }

    #[test]
    fn catalogs_agree() {
        let reference = Language::Ru.dictionary().unwrap();
        for language in Language::ALL {
            assert_eq!(language.text("Unknown string"), "Unknown string");
            assert_eq!(serde_json::to_value(language).unwrap(), language.code());
            if let Some(dict) = language.dictionary() {
                assert_eq!(dict.len(), reference.len());
                for key in reference.keys() {
                    assert!(!dict[key].trim().is_empty(), "{language:?}: {key}");
                    for index in 0..5 {
                        let token = format!("{{{index}}}");
                        assert_eq!(key.matches(&token).count(), dict[key].matches(&token).count(), "{language:?}: {key}");
                    }
                }
                assert_ne!(language.text("Endcord Settings"), "Endcord Settings");
            }
        }
    }

    #[test]
    fn result_counts() {
        for (n, expected) in
            [(1, "1 результат"), (2, "2 результата"), (5, "5 результатов"), (11, "11 результатов"), (21, "21 результат"), (112, "112 результатов")]
        {
            assert_eq!(Language::Ru.results(n), expected);
        }
    }
}
