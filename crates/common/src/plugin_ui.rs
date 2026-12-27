//! Declarative plugin pages. These are metadata, not executable UI code.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

const MAX_NODES: usize = 96;
const MAX_DEPTH: usize = 5;
const MAX_PAGES: usize = 16;
const MAX_BYTES: usize = 24 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    pub pages: Vec<LayoutPage>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayoutPage {
    pub id: String,
    pub title: String,
    pub nodes: Vec<Node>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub enum Node {
    Heading { text: String },
    Text { text: String },
    Code { text: String },
    Notice { text: String },
    Badge { text: String },
    Card { title: String, nodes: Vec<Node> },
    Setting { key: String },
    Button { key: String },
}

impl Layout {
    pub fn page(&self, id: &str) -> Option<&LayoutPage> {
        self.pages.iter().find(|page| page.id == id)
    }
}

impl LayoutPage {
    pub fn contains_button(&self, key: &str) -> bool {
        fn contains(nodes: &[Node], key: &str) -> bool {
            nodes.iter().any(|node| match node {
                Node::Button { key: found } => found == key,
                Node::Card { nodes, .. } => contains(nodes, key),
                _ => false,
            })
        }
        contains(&self.nodes, key)
    }
}

/// Limit malformed metadata before building the typed tree. JSON itself has no references.
fn size_ok(value: &Value, depth: usize, left: &mut usize) -> bool {
    if depth > 16 || *left == 0 {
        return false;
    }
    *left -= 1;
    match value {
        Value::String(text) => {
            if text.len() > *left {
                return false;
            }
            *left -= text.len();
            true
        }
        Value::Object(entries) => entries.iter().all(|(key, value)| {
            if key.len() > *left {
                return false;
            }
            *left -= key.len();
            size_ok(value, depth + 1, left)
        }),
        Value::Array(values) => values.iter().all(|value| size_ok(value, depth + 1, left)),
        _ => true,
    }
}

fn bounded(value: &Value, mut limit: usize) -> bool {
    size_ok(value, 0, &mut limit)
}

fn display_text(text: &str, max: usize, multiline: bool) -> bool {
    !text.trim().is_empty()
        && text.len() <= max
        && (!multiline || text.lines().count() <= 20)
        && text.chars().all(|c| (!c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')) || (multiline && matches!(c, '\n' | '\t')))
}

fn on_page(entry: &Value, page: &str) -> bool {
    entry.get("page").and_then(Value::as_str) == Some(page)
}

struct Validator<'a> {
    settings: &'a Value,
    actions: &'a Value,
    page: &'a str,
    used_settings: BTreeSet<String>,
    used_buttons: BTreeSet<String>,
}

impl Validator<'_> {
    fn nodes(&mut self, nodes: &[Node], depth: usize, remaining: &mut usize) -> Result<(), &'static str> {
        if depth > MAX_DEPTH || nodes.is_empty() || nodes.len() > *remaining {
            return Err("ui node count, depth or empty group");
        }
        *remaining -= nodes.len();
        for node in nodes {
            match node {
                Node::Heading { text } | Node::Badge { text } if display_text(text, 96, false) => {}
                Node::Text { text } | Node::Notice { text } if display_text(text, 1024, true) => {}
                Node::Code { text } if display_text(text, 2048, true) => {}
                Node::Card { title, nodes } if display_text(title, 96, false) => self.nodes(nodes, depth + 1, remaining)?,
                Node::Setting { key } => {
                    let Some(setting) = self.settings.get(key) else { return Err("ui refers to an unknown setting") };
                    let known_type = matches!(
                        setting.get("type").and_then(Value::as_str),
                        Some("boolean" | "select" | "number" | "string" | "multiline" | "password" | "color")
                    );
                    if !display_text(key, 64, false)
                        || !on_page(setting, self.page)
                        || !known_type
                        || !self.used_settings.insert(key.clone())
                        || !bounded(setting, MAX_BYTES)
                        || setting.get("options").and_then(Value::as_array).is_some_and(|options| options.len() > 64)
                    {
                        return Err("ui setting is invalid, repeated or belongs to another page");
                    }
                }
                Node::Button { key } => {
                    let Some(action) = self.actions.get(key) else { return Err("ui refers to an unknown action") };
                    if !display_text(key, 64, false) || !on_page(action, self.page) || !self.used_buttons.insert(key.clone()) || !bounded(action, 2048) {
                        return Err("ui action is invalid, repeated or belongs to another page");
                    }
                }
                _ => return Err("ui text or card is invalid"),
            }
        }
        Ok(())
    }
}

/// None means the original settings layout. Invalid new metadata does not produce controls.
pub fn parse(ui: &Value, settings: &Value, actions: &Value) -> Result<Option<Layout>, &'static str> {
    if ui.is_null() {
        return Ok(None);
    }
    let mut bytes = MAX_BYTES;
    if !size_ok(ui, 0, &mut bytes) {
        return Err("ui metadata is too large");
    }
    let layout = Layout::deserialize(ui).map_err(|_| "ui contains an unsupported field or node")?;
    if layout.pages.is_empty() || layout.pages.len() > MAX_PAGES {
        return Err("ui needs one to sixteen pages");
    }
    let mut page_ids = BTreeSet::new();
    let mut remaining = MAX_NODES;
    for page in &layout.pages {
        if !crate::valid_plugin_id(&page.id) || !page_ids.insert(page.id.as_str()) || !display_text(&page.title, 96, false) {
            return Err("ui page id or title is invalid or repeated");
        }
        let mut validator = Validator { settings, actions, page: &page.id, used_settings: BTreeSet::new(), used_buttons: BTreeSet::new() };
        validator.nodes(&page.nodes, 1, &mut remaining)?;
        if settings.as_object().into_iter().flatten().any(|(key, setting)| on_page(setting, &page.id) && !validator.used_settings.contains(key)) {
            return Err("ui page must place every setting assigned to it");
        }
    }
    let all_pages = settings.as_object().into_iter().flatten().chain(actions.as_object().into_iter().flatten());
    page_ids.extend(all_pages.filter_map(|(_, entry)| entry.get("page").and_then(Value::as_str)).filter(|page| !page.is_empty()));
    if page_ids.len() > MAX_PAGES {
        return Err("ui and settings have more than sixteen pages");
    }
    Ok(Some(layout))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rejects_bad_layouts() {
        let settings = json!({"flag":{"type":"boolean","page":"home"}});
        let actions = json!({"run":{"page":"elsewhere"}});
        let page = |nodes| json!({"pages":[{"id":"home","title":"Home","nodes":nodes}]});
        for nodes in [
            json!([{"type":"image","url":"https://example.test/a"}]),
            json!([{"type":"text","text":"ok","onclick":"something"}]),
            json!([{"type":"heading","text":"bad\u{202e}"}]),
            json!([{"type":"setting","key":"flag"},{"type":"setting","key":"flag"}]),
            json!([{"type":"button","key":"run"}]),
            json!([{"type":"text","text":"missing assigned field"}]),
            json!([{"type":"text","text":"x".repeat(25000)}]),
        ] {
            assert!(parse(&page(nodes), &settings, &actions).is_err());
        }
        let mut nested = json!({"type":"setting","key":"flag"});
        for _ in 0..6 {
            nested = json!({"type":"card","title":"Card","nodes":[nested]});
        }
        assert!(parse(&page(json!([nested])), &settings, &actions).is_err());
        let nodes = vec![json!({"type":"text","text":"x"}); MAX_NODES + 1];
        assert!(parse(&page(json!(nodes)), &Value::Null, &Value::Null).is_err());
        assert!(parse(&page(json!([{"type":"card","title":"Box","nodes":[{"type":"setting","key":"flag"}]}])), &settings, &actions).is_ok());
    }
}
