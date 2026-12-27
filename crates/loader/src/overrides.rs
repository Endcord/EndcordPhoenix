//! `ctx.ui.overrideUser`: fields laid over every user object with a given id, in gateway events and opened profiles.
//! Native because events are big (READY can be megabytes): a frame is parsed only when a byte scan finds `"id":"` and
//! one of the ids. A user object is one with that `id` and a `username` or `global_name`.

use std::collections::{HashMap, HashSet};
use std::sync::RwLock;
use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::{Map, Value};

/// Stands for the signed-in user, whose id isn't known before READY
pub const ME: &str = "@me";
/// Not a Discord field: the account creation date to show as Member Since, in Unix milliseconds. It stays out of user
/// objects and goes to the `member_since` hook instead.
pub const MEMBER_SINCE: &str = "member_since";
/// 2015-01-01, where Discord ids count from
const DISCORD_EPOCH: u64 = 1_420_070_400_000;

struct Override {
    handle: u32,
    plugin: String,
    user: String,
    fields: Map<String, Value>,
}

static OVERRIDES: RwLock<Vec<Override>> = RwLock::new(Vec::new());
static NEXT: AtomicU32 = AtomicU32::new(1);

/// A user override is local display data, never an identity/account or auth setting. Nested fields must also match
/// the cosmetic schema so a plugin cannot inject arbitrary Discord structures through a permitted key.
fn string_up_to(value: &Value, limit: usize) -> bool {
    value.is_null() || value.as_str().is_some_and(|text| text.len() <= limit)
}
fn string_or_null(value: &Value) -> bool {
    string_up_to(value, 300)
}
fn integer(value: &Value) -> bool {
    value.is_i64() || value.is_u64()
}
type FieldCheck = fn(&Value) -> bool;

fn cosmetic_object(value: &Value, fields: &[(&str, FieldCheck)]) -> bool {
    value.is_null()
        || value
            .as_object()
            .is_some_and(|object| object.iter().all(|(key, value)| fields.iter().find(|(allowed, _)| *allowed == key).is_some_and(|(_, valid)| valid(value))))
}
fn decoration(value: &Value) -> bool {
    cosmetic_object(value, &[("asset", string_or_null), ("sku_id", string_or_null), ("expires_at", string_or_null)])
}
fn nameplate(value: &Value) -> bool {
    cosmetic_object(
        value,
        &[("asset", string_or_null), ("sku_id", string_or_null), ("label", string_or_null), ("palette", string_or_null), ("expires_at", string_or_null)],
    )
}
fn colors(value: &Value) -> bool {
    value.as_array().is_some_and(|values| values.len() <= 4 && values.iter().all(integer))
}
fn cosmetic_field(key: &str, value: &Value) -> bool {
    match key {
        "username" | "global_name" => string_or_null(value),
        // Image stand-ins are as long as the source URL, up to the picture limit.
        "avatar" | "banner" => string_up_to(value, 1000),
        "accent_color" => value.is_null() || integer(value),
        "public_flags" | MEMBER_SINCE => integer(value),
        // FakeNitro changes only the local appearance; never touch account flags or any signed-in credentials.
        "premium_type" => value.as_u64().is_some_and(|value| value <= 3),
        "avatar_decoration_data" => decoration(value),
        "collectibles" => cosmetic_object(value, &[("nameplate", nameplate)]),
        "display_name_styles" => cosmetic_object(value, &[("font_id", integer), ("effect_id", integer), ("colors", colors)]),
        _ => false,
    }
}

/// `user` is an id or `@me`. Returns a handle, or 0 if `fields` isn't a JSON object or `user` isn't an id.
pub fn add(plugin: &str, user: &str, fields: &str) -> u32 {
    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(fields) else { return 0 };
    if !fields.iter().all(|(key, value)| cosmetic_field(key, value)) {
        return 0;
    }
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

/// id to fields, with `@me` resolved to `me` and later overrides winning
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
        let mut fields = entry.fields.iter().filter(|(key, _)| *key != MEMBER_SINCE).peekable();
        if fields.peek().is_none() {
            continue;
        }
        let merged = out.entry(user).or_default();
        for (key, value) in fields {
            merged.insert(key.clone(), value.clone());
        }
    }
    out
}

/// When `seconds` is the creation time of a user with a Member Since override, that date in seconds
pub fn member_since(seconds: i64, me: Option<&str>) -> Option<i64> {
    let entries = OVERRIDES.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut found = None;
    for entry in entries.iter() {
        let Some(millis) = entry.fields.get(MEMBER_SINCE).and_then(Value::as_i64) else { continue };
        let user = if entry.user == ME { me } else { Some(entry.user.as_str()) };
        let Some(id) = user.and_then(|user| user.parse::<u64>().ok()) else { continue };
        if i64::try_from(((id >> 22) + DISCORD_EPOCH) / 1000).ok() == Some(seconds) {
            found = Some(millis.div_euclid(1000));
        }
    }
    found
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

/// Returns whether anything changed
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

/// None when no user in `json` is overridden. `me` is the signed-in user's id.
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

    #[test]
    fn account_and_identity_fields_cannot_be_overridden() {
        for field in [
            r#"{"id":"2"}"#,
            r#"{"email":"private"}"#,
            r#"{"phone":"private"}"#,
            r#"{"flags":1}"#,
            r#"{"username":"ok","token":"private"}"#,
            r#"{"collectibles":{"nameplate":{"token":"private"}}}"#,
        ] {
            assert_eq!(add("x", "42", field), 0, "{field}");
        }
        let handle = add("x", "42", r#"{"username":"display","collectibles":{"nameplate":{"asset":"cosmetic","expires_at":null}}}"#);
        assert_ne!(handle, 0);
        remove("x", handle);
        let long_picture = format!(r#"{{"avatar":"{}"}}"#, "a".repeat(600));
        let handle = add("x", "42", &long_picture);
        assert_ne!(handle, 0, "a long CDN picture stand-in still fits");
        remove("x", handle);
        let handle = add("x", "42", r#"{"display_name_styles":{"font_id":11,"effect_id":2,"colors":[1,2,3,4]}}"#);
        assert_ne!(handle, 0, "shared profiles may carry up to four colours");
        remove("x", handle);
    }

    #[test]
    fn member_since_swaps_only_the_creation_second_of_overridden_users() {
        // 175928847299117063 is Discord's example id, made 2016-04-30 11:18:25.796 UTC
        let created = 1_462_015_105;
        let theirs = add("custom-profile", "175928847299117063", r#"{"member_since":1431518400000}"#);
        let frame = br#"{"d":{"author":{"id":"175928847299117063","username":"p"}}}"#;
        assert!(apply(frame, None).is_none(), "the date never lands in a user object");
        assert_eq!(member_since(created, None), Some(1_431_518_400));
        assert_eq!(member_since(created + 1, None), None, "any other date passes through");
        remove("custom-profile", theirs);
        assert_eq!(member_since(created, None), None);
        let mine = add("custom-profile", ME, r#"{"member_since":1431518400000}"#);
        assert_eq!(member_since(created, Some("175928847299117063")), Some(1_431_518_400));
        assert_eq!(member_since(created, None), None, "@me before READY");
        remove("custom-profile", mine);
    }
}
