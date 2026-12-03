//! The control panel's data: it reads the same files the loader writes and the config the loader reads, and writes the
//! config and per-plugin settings back. Everything is the file contract in `endcord_common`; nothing here talks to
//! Discord or the loader directly.

use std::fs;

use endcord_common::{Config, Paths, Status, plugin_sources, valid_plugin_id, write_atomic};
use serde_json::{Value, json};

use crate::server::{Request, Response};

/// The page itself, built in
pub const INDEX_HTML: &str = include_str!("../ui/index.html");

/// How many trailing log lines the panel shows
const LOG_LINES: usize = 250;

/// Routes one request. Unknown paths are 404; the wrong method is 405.
pub fn handle(paths: &Paths, request: &Request) -> Response {
    let path = request.path.split(['?', '#']).next().unwrap_or("");
    match (request.method.as_str(), path) {
        ("GET", "/" | "/index.html") => Response::html(INDEX_HTML),
        ("GET", "/api/state") => Response::json(200, serde_json::to_vec(&state(paths)).unwrap_or_default()),
        ("POST", "/api/plugin") => act(set_plugin(paths, &request.body)),
        ("POST", "/api/settings") => act(set_settings(paths, &request.body)),
        ("GET", _) | ("POST", _) => Response::text(404, "not found"),
        _ => Response::text(405, "method not allowed"),
    }
}

fn act(result: Result<(), String>) -> Response {
    match result {
        Ok(()) => Response::json(200, br#"{"ok":true}"#.to_vec()),
        Err(error) => Response::json(400, serde_json::to_vec(&json!({ "ok": false, "error": error })).unwrap_or_default()),
    }
}

/// Everything the page shows: the loader's status, the config, every plugin with its settings, and the recent log.
pub fn state(paths: &Paths) -> Value {
    let config = Config::load(paths);
    let status = Status::load(paths);
    let status_plugins = status.as_ref().map(|status| status.plugins.as_slice()).unwrap_or_default();

    let plugins: Vec<Value> = plugin_sources(paths)
        .into_iter()
        .map(|(id, _source, builtin)| {
            let reported = status_plugins.iter().find(|plugin| plugin.id == id);
            json!({
                "id": id,
                "name": reported.map(|plugin| plugin.name.clone()).filter(|name| !name.is_empty()).unwrap_or_else(|| prettify(&id)),
                "builtin": builtin,
                "enabled": config.enabled(&id),
                "running": reported.map(|plugin| plugin.running).unwrap_or(false),
                "error": reported.and_then(|plugin| plugin.error.clone()),
                "settings": settings_of(paths, &id),
            })
        })
        .collect();

    json!({
        "version": env!("CARGO_PKG_VERSION"),
        "home": paths.root.display().to_string(),
        "status": status.map(|status| serde_json::to_value(status).unwrap_or(Value::Null)),
        "plugins": plugins,
        "log": log_tail(paths),
    })
}

fn settings_of(paths: &Paths, id: &str) -> Value {
    fs::read_to_string(paths.settings(id)).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}))
}

fn log_tail(paths: &Paths) -> Vec<String> {
    let Ok(text) = fs::read_to_string(paths.log()) else { return Vec::new() };
    let lines: Vec<&str> = text.lines().collect();
    lines.iter().rev().take(LOG_LINES).rev().map(|line| line.to_string()).collect()
}

/// `{ "id": "...", "enabled": true }` -> write the config
fn set_plugin(paths: &Paths, body: &[u8]) -> Result<(), String> {
    let value: Value = serde_json::from_slice(body).map_err(|error| error.to_string())?;
    let id = value.get("id").and_then(Value::as_str).ok_or("missing id")?;
    if !valid_plugin_id(id) {
        return Err(format!("{id:?} isn't a plugin id"));
    }
    let enabled = value.get("enabled").and_then(Value::as_bool).ok_or("missing enabled")?;
    let mut config = Config::load(paths);
    config.plugins.insert(id.to_owned(), enabled);
    config.save(paths).map_err(|error| error.to_string())
}

/// `{ "id": "...", "values": { ... } }` -> write that plugin's settings file
fn set_settings(paths: &Paths, body: &[u8]) -> Result<(), String> {
    let value: Value = serde_json::from_slice(body).map_err(|error| error.to_string())?;
    let id = value.get("id").and_then(Value::as_str).ok_or("missing id")?;
    if !valid_plugin_id(id) {
        return Err(format!("{id:?} isn't a plugin id"));
    }
    let values = value.get("values").and_then(Value::as_object).ok_or("missing values object")?;
    let json = serde_json::to_vec_pretty(&Value::Object(values.clone())).map_err(|error| error.to_string())?;
    write_atomic(&paths.settings(id), &json).map_err(|error| error.to_string())
}

/// `message-logger` -> `Message Logger`, a readable fallback until the loader reports the plugin's own name
fn prettify(id: &str) -> String {
    id.split('-')
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map(|first| first.to_uppercase().chain(chars).collect::<String>()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> Paths {
        let root = std::env::temp_dir().join(format!("endcord-app-{name}-{}", std::process::id()));
        _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Paths::at(root)
    }

    #[test]
    fn prettifies_ids() {
        assert_eq!(prettify("message-logger"), "Message Logger");
        assert_eq!(prettify("hide-typing"), "Hide Typing");
    }

    #[test]
    fn state_lists_builtins_with_their_config_and_settings() {
        let paths = scratch("state");
        let mut config = Config::default();
        config.plugins.insert("hide-typing".into(), true);
        config.save(&paths).unwrap();
        write_atomic(&paths.settings("hide-typing"), br#"{"where":"servers"}"#).unwrap();

        let state = state(&paths);
        let plugins = state["plugins"].as_array().unwrap();
        let hide = plugins.iter().find(|plugin| plugin["id"] == "hide-typing").unwrap();
        assert_eq!(hide["enabled"], true);
        assert_eq!(hide["name"], "Hide Typing");
        assert_eq!(hide["settings"]["where"], "servers");
        let logger = plugins.iter().find(|plugin| plugin["id"] == "message-logger").unwrap();
        assert_eq!(logger["enabled"], false);
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn set_plugin_writes_the_config_and_rejects_bad_ids() {
        let paths = scratch("setplugin");
        set_plugin(&paths, br#"{"id":"hide-typing","enabled":true}"#).unwrap();
        assert!(Config::load(&paths).enabled("hide-typing"));
        set_plugin(&paths, br#"{"id":"hide-typing","enabled":false}"#).unwrap();
        assert!(!Config::load(&paths).enabled("hide-typing"));
        assert!(set_plugin(&paths, br#"{"id":"../evil","enabled":true}"#).is_err());
        assert!(set_plugin(&paths, br#"{"enabled":true}"#).is_err());
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn set_settings_writes_the_file_and_needs_an_object() {
        let paths = scratch("setsettings");
        set_settings(&paths, br#"{"id":"keyword-filter","values":{"words":["a","b"],"action":"collapse"}}"#).unwrap();
        let written = settings_of(&paths, "keyword-filter");
        assert_eq!(written["action"], "collapse");
        assert_eq!(written["words"][1], "b");
        assert!(set_settings(&paths, br#"{"id":"keyword-filter","values":5}"#).is_err());
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn routes_unknown_paths_to_404() {
        let paths = scratch("routes");
        let request = Request { method: "GET".into(), path: "/nope".into(), body: Vec::new() };
        assert_eq!(handle(&paths, &request).status, 404);
        let home = Request { method: "GET".into(), path: "/".into(), body: Vec::new() };
        assert_eq!(handle(&paths, &home).status, 200);
        _ = fs::remove_dir_all(&paths.root);
    }
}
