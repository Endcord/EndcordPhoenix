//! Fields plugins lay over users (`ctx.ui.overrideUser`): every user object Discord receives with that id, in every
//! gateway event and in a profile it opens, gets them. CustomProfile shows a name, colours and badges this way, and
//! FakeNitro your own Nitro.
//!
//! It is done here rather than in JavaScript because the events are big (READY can be megabytes) and many: a frame is
//! first scanned for `"id":"` followed by one of the ids, at memory speed, and only a frame that has one is parsed,
//! changed and written back. A user object is an object with that `id` and a `username` or `global_name`.

use std::collections::{HashMap, HashSet};
use std::sync::RwLock;
use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::{Map, Value};

/// Stands for the signed-in user, whose id isn't known before READY
pub const ME: &str = "@me";

struct Override {
    handle: u32,
    plugin: String,
    user: String,
    fields: Map<String, Value>,
}

static OVERRIDES: RwLock<Vec<Override>> = RwLock::new(Vec::new());
static NEXT: AtomicU32 = AtomicU32::new(1);

/// Lays `fields` (a JSON object) over user `user` (an id, or `@me`). Returns its handle, 0 when the fields aren't an
/// object or the id isn't one.
pub fn add(plugin: &str, user: &str, fields: &str) -> u32 {
    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(fields) else { return 0 };
    if user != ME && (user.is_empty() || user.len() > 24 || !user.bytes().all(|b| b.is_ascii_digit())) {
        return 0;
    }
    let handle = NEXT.fetch_add(1, Ordering::Relaxed);
    let mut table = OVERRIDES.write().unwrap_or_else(|poisoned| poisoned.into_inner());
    table.push(Override { handle, plugin: plugin.to_owned(), user: user.to_owned(), fields });
    handle
}

pub fn remove(plugin: &str, handle: u32) {
    OVERRIDES.write().unwrap_or_else(|poisoned| poisoned.into_inner()).retain(|entry| entry.handle != handle || entry.plugin != plugin);
}

/// Every override as id → fields, `@me` as `me`, later ones over earlier ones
fn table(me: Option<&str>) -> HashMap<String, Map<String, Value>> {
    let entries = OVERRIDES.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut out: HashMap<String, Map<String, Value>> = HashMap::new();
    for entry in entries.iter() {
        let user = if entry.user == ME {
            match me {
                Some(me) => me.to_owned(),
                None => continue,
            }
        } else {
            entry.user.clone()
        };
        let fields = out.entry(user).or_default();
        for (key, value) in &entry.fields {
            fields.insert(key.clone(), value.clone());
        }
    }
    out
}

/// Whether `bytes` holds `"id":"<one of ids>"`
fn mentions(bytes: &[u8], ids: &HashSet<&[u8]>) -> bool {
    const KEY: &[u8] = b"\"id\":\"";
    let mut at = 0;
    while let Some(found) = find(&bytes[at..], KEY) {
        let start = at + found + KEY.len();
        let end = bytes[start..].iter().take(25).position(|&b| b == b'"').map(|length| start + length);
        if let Some(end) = end
            && ids.contains(&bytes[start..end])
        {
            return true;
        }
        at = start;
    }
    false
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    let first = needle[0];
    let mut at = 0;
    while at + needle.len() <= haystack.len() {
        let next = haystack[at..].iter().position(|&b| b == first)?;
        at += next;
        if haystack[at..].starts_with(needle) {
            return Some(at);
        }
        at += 1;
    }
    None
}

/// Lays the fields over every user object in `value`. Returns whether anything changed.
fn walk(value: &mut Value, table: &HashMap<String, Map<String, Value>>) -> bool {
    match value {
        Value::Object(object) => {
            let mut changed = false;
            let is_user = object.contains_key("username") || object.contains_key("global_name");
            if is_user && let Some(fields) = object.get("id").and_then(Value::as_str).and_then(|id| table.get(id)) {
                for (key, field) in fields {
                    if object.get(key) != Some(field) {
                        object.insert(key.clone(), field.clone());
                        changed = true;
                    }
                }
            }
            for child in object.values_mut() {
                changed |= walk(child, table);
            }
            changed
        }
        Value::Array(items) => items.iter_mut().fold(false, |changed, item| walk(item, table) | changed),
        _ => false,
    }
}

/// `json` with the overrides laid over its users, if it has any of them; `me` is the signed-in user's id
pub fn apply(json: &[u8], me: Option<&str>) -> Option<Vec<u8>> {
    if OVERRIDES.read().unwrap_or_else(|poisoned| poisoned.into_inner()).is_empty() {
        return None;
    }
    let table = table(me);
    let ids: HashSet<&[u8]> = table.keys().map(String::as_bytes).collect();
    if !mentions(json, &ids) {
        return None;
    }
    let mut value: Value = serde_json::from_slice(json).ok()?;
    if !walk(&mut value, &table) {
        return None;
    }
    serde_json::to_vec(&value).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn users_with_an_override_change_everywhere_and_nothing_else_does() {
        let handle = add("custom-profile", "42", r#"{"global_name":"Panda","accent_color":255}"#);
        let me = add("fake-nitro", ME, r#"{"premium_type":2}"#);
        assert!(handle > 0 && me > 0);
        assert_eq!(add("x", "not an id", "{}"), 0);
        let frame = br#"{"t":"MESSAGE_CREATE","s":3,"op":0,"d":{"id":"9","author":{"id":"42","username":"p","global_name":null},"member":{"user":{"id":"42","username":"p"}},"mentions":[{"id":"7","username":"me"}],"channel_id":"42"}}"#;
        let out: Value = serde_json::from_slice(&apply(frame, Some("7")).unwrap()).unwrap();
        assert_eq!(out["d"]["author"]["global_name"], "Panda");
        assert_eq!(out["d"]["member"]["user"]["accent_color"], 255);
        assert_eq!(out["d"]["mentions"][0]["premium_type"], 2, "@me is whoever signed in");
        assert_eq!(out["d"]["channel_id"], "42", "an id that isn't a user's stays");
        assert_eq!(out["d"]["id"], "9");
        assert!(apply(br#"{"d":{"author":{"id":"5","username":"x"}}}"#, Some("7")).is_none(), "frames without them pass untouched");
        remove("custom-profile", handle);
        remove("fake-nitro", me);
        assert!(apply(frame, Some("7")).is_none());
    }
}
