//! The plugin-facing view of native Discord data. Native payloads are not stripped by this filter.
use serde_json::Value;

fn hidden(key: &str, value: &Value) -> bool {
    // Discord session IDs must not leak, except the literal aggregate presence label used by READY.
    if key == "session_id" {
        return value.as_str() != Some("all");
    }
    let normalized = key.to_ascii_lowercase().replace(['_', '-'], "");
    matches!(
        normalized.as_str(),
        "email"
            | "emailaddress"
            | "phone"
            | "phonenumber"
            | "password"
            | "newpassword"
            | "token"
            | "accesstoken"
            | "refreshtoken"
            | "sessiontoken"
            | "authtoken"
            | "authorization"
            | "cookie"
            | "cookies"
            | "analytics_token"
            | "analyticstoken"
            | "authsessionidhash"
            | "sessionid"
            | "resumegatewayurl"
            | "mfa"
            | "mfaenabled"
            | "mfasecret"
            | "backupcodes"
            | "billingaddress"
            | "paymentsources"
            | "paymentmethods"
            | "dateofbirth"
            | "birthday"
            | "connectedaccounts"
            | "privateconnections"
            | "relationshipscontacts"
            | "user_settings_proto"
            | "usersettingsproto"
            | "fingerprint"
            | "clientfingerprint"
            | "authenticator"
            | "authenticators"
            | "pendingpayments"
            | "privateemail"
            | "privatephone"
            | "verifiedemail"
            | "ipaddress"
            | "address"
    )
}

/// Removes sensitive structured fields recursively, including inside arrays. True if anything was hidden.
pub fn sanitize(value: &mut Value) -> bool {
    match value {
        Value::Object(object) => {
            let before = object.len();
            object.retain(|key, field| !hidden(key, field));
            let changed = before != object.len();
            object.values_mut().fold(changed, |changed, item| sanitize(item) | changed)
        }
        Value::Array(items) => items.iter_mut().fold(false, |changed, item| sanitize(item) | changed),
        _ => false,
    }
}

pub fn clean_json(json: &str) -> Option<String> {
    let mut value: Value = serde_json::from_str(json).ok()?;
    if sanitize(&mut value) { Some(value.to_string()) } else { Some(json.to_owned()) }
}

/// Strict public display fields for the signed-in user, never a copy of the account.
pub fn public_user(json: &str) -> Option<String> {
    let Value::Object(mut object) = serde_json::from_str(json).ok()? else { return None };
    object.retain(|key, value| {
        matches!(
            key.as_str(),
            "id" | "username" | "discriminator" | "global_name" | "avatar" | "banner" | "accent_color" | "public_flags" | "premium_type" | "bot" | "system"
        ) && (value.is_null() || value.is_string() || value.is_boolean() || value.is_number())
    });
    Some(Value::Object(object).to_string())
}

/// READY is a bulk account snapshot; expose only the portions plugins need, rather than a future private field by default.
pub fn ready_json(json: &str) -> Option<String> {
    let Value::Object(mut object) = serde_json::from_str(json).ok()? else { return None };
    object.retain(|key, _| {
        matches!(
            key.as_str(),
            "v" | "user"
                | "users"
                | "guilds"
                | "relationships"
                | "presences"
                | "private_channels"
                | "sessions"
                | "user_guild_settings"
                | "merged_members"
                | "merged_presences"
        )
    });
    if let Some(user) = object.get_mut("user") {
        *user = public_user(&user.to_string()).and_then(|json| serde_json::from_str(&json).ok()).unwrap_or(Value::Null);
    }
    let mut value = Value::Object(object);
    sanitize(&mut value);
    Some(value.to_string())
}

pub fn event_json(event: &str, json: &str) -> Option<String> {
    if event.starts_with("READY") {
        ready_json(json)
    } else if event == "USER_UPDATE" {
        public_user(json)
    } else {
        clean_json(json)
    }
}

fn contains_hidden(value: &Value) -> bool {
    match value {
        Value::Object(object) => object.iter().any(|(key, field)| hidden(key, field) || contains_hidden(field)),
        Value::Array(items) => items.iter().any(contains_hidden),
        _ => false,
    }
}

/// Merge a sanitized replacement back into a native payload without dropping or altering private fields.
/// If a hidden subtree was removed/reordered or its identity changed, reject that replacement.
fn restore(original: &Value, replacement: &mut Value) -> bool {
    if !contains_hidden(original) {
        return true;
    }
    match (original, replacement) {
        (Value::Object(old), Value::Object(new)) => {
            for id in ["id", "user_id", "channel_id", "guild_id"] {
                if old.contains_key(id) && old.get(id) != new.get(id) {
                    return false;
                }
            }
            for (key, value) in old {
                if hidden(key, value) {
                    new.insert(key.clone(), value.clone());
                } else if contains_hidden(value) {
                    let Some(next) = new.get_mut(key) else {
                        return false;
                    };
                    if !restore(value, next) {
                        return false;
                    }
                }
            }
            true
        }
        (Value::Array(old), Value::Array(new)) => {
            if old.len() != new.len() {
                return false;
            }
            for (before, after) in old.iter().zip(new.iter_mut()) {
                if !contains_hidden(before) {
                    continue;
                }
                // Without a stable object ID, only an unchanged sanitized value proves this is the same item.
                let identified = ["id", "user_id", "channel_id", "guild_id"].iter().any(|key| before.get(*key).is_some());
                if !identified {
                    let mut visible = before.clone();
                    sanitize(&mut visible);
                    if &visible != after {
                        return false;
                    }
                }
                if !restore(before, after) {
                    return false;
                }
            }
            true
        }
        _ => false,
    }
}

pub fn native_replacement(original: &str, replacement: &str) -> Option<String> {
    let original: Value = serde_json::from_str(original).ok()?;
    let raw = replacement;
    let mut replacement: Value = serde_json::from_str(raw).ok()?;
    let changed = sanitize(&mut replacement);
    if contains_hidden(&original) {
        restore(&original, &mut replacement).then(|| replacement.to_string())
    } else if changed {
        Some(replacement.to_string())
    } else {
        // Preserve the plugin's formatting if nothing needed cleaning.
        Some(raw.to_owned())
    }
}

pub fn private_payload(json: &str) -> bool {
    serde_json::from_str::<Value>(json).is_ok_and(|value| contains_hidden(&value))
}
