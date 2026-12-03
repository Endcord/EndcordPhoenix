//! The control panel's data: it reads the same files the loader writes and the config the loader reads, and writes the
//! config and per-plugin settings back. Everything is the file contract in `endcord_common`; nothing here talks to
//! Discord or the loader directly.

use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock};

use endcord_common::{Config, Paths, Status, plugin_sources, valid_plugin_id, write_atomic};
use endcord_runtime::{EngineThread, Host, Options, PluginInfo, StandIn};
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
        ("POST", _) if !local_origin(&request.origin) => Response::text(403, "cross-origin request refused"),
        ("POST", "/api/plugin") => act(set_plugin(paths, &request.body)),
        ("POST", "/api/settings") => act(set_settings(paths, &request.body)),
        ("POST", "/api/launch") => act(launch(paths)),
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
    let sources = plugin_sources(paths);
    let infos = schema_map(&sources);

    let plugins: Vec<Value> = sources
        .iter()
        .map(|(id, _source, builtin)| {
            let info = infos.get(id);
            let reported = status_plugins.iter().find(|plugin| &plugin.id == id);
            let name = info
                .map(|info| info.name.clone())
                .or_else(|| reported.map(|plugin| plugin.name.clone()))
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| prettify(id));
            json!({
                "id": id,
                "name": name,
                "description": info.map(|info| info.description.clone()).unwrap_or_default(),
                "version": info.and_then(|info| info.version.clone()),
                "builtin": builtin,
                "enabled": config.enabled(id),
                "running": reported.map(|plugin| plugin.running).unwrap_or(false),
                "error": reported.and_then(|plugin| plugin.error.clone()),
                "schema": info.map(|info| info.settings.clone()).unwrap_or_else(|| json!({})),
                "settings": settings_of(paths, id),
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

/// Each plugin's declared metadata and settings schema, read through the real engine so the panel never drifts from
/// what the plugin says. Loading only evaluates the plugin to read its definition; it never runs the plugin's `start`.
/// Cached and only recomputed when a plugin's source changes, since spawning the engine isn't free.
type SchemaCache = Mutex<Option<(u64, BTreeMap<String, PluginInfo>)>>;

fn schema_map(sources: &[(String, String, bool)]) -> BTreeMap<String, PluginInfo> {
    static CACHE: OnceLock<SchemaCache> = OnceLock::new();
    let mut hasher = DefaultHasher::new();
    for (id, source, _) in sources {
        id.hash(&mut hasher);
        source.hash(&mut hasher);
    }
    let hash = hasher.finish();

    let cache = CACHE.get_or_init(|| Mutex::new(None));
    let mut guard = cache.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((cached, map)) = guard.as_ref()
        && *cached == hash
    {
        return map.clone();
    }
    let map = introspect(sources);
    *guard = Some((hash, map.clone()));
    map
}

fn introspect(sources: &[(String, String, bool)]) -> BTreeMap<String, PluginInfo> {
    let host: Arc<dyn Host> = StandIn::new();
    let Ok(engine) = EngineThread::spawn(host, Options::default()) else {
        return BTreeMap::new();
    };
    let mut map = BTreeMap::new();
    for (id, source, _) in sources {
        if let Ok(info) = engine.load(id.clone(), source.clone()) {
            map.insert(id.clone(), info);
        }
    }
    map
}

/// True when the request is same-origin (the panel's own page) or carries no Origin (a local tool like curl). This
/// keeps a page on another site from using the browser to drive the panel's mutating endpoints.
fn local_origin(origin: &Option<String>) -> bool {
    match origin {
        None => true,
        Some(origin) => origin.strip_prefix("http://").is_some_and(|rest| rest.starts_with("127.0.0.1") || rest.starts_with("localhost")),
    }
}

/// Starts Discord with Endcord by running the launcher that sits next to this program; restarts Discord if it is up.
#[cfg(windows)]
fn launch(paths: &Paths) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let launcher = exe.with_file_name("endcord-launch.exe");
    if !launcher.is_file() {
        return Err("endcord-launch.exe isn't next to the control panel".into());
    }
    std::process::Command::new(&launcher).arg("--restart").arg("--home").arg(&paths.root).spawn().map(|_| ()).map_err(|error| error.to_string())
}

#[cfg(not(windows))]
fn launch(_paths: &Paths) -> Result<(), String> {
    Err("launching Discord is only supported on Windows".into())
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
        // the schema comes from the real engine loading the plugin, so the panel can render typed, labelled fields
        assert_eq!(hide["schema"]["where"]["type"], "select");
        assert_eq!(hide["description"], "Stops showing who is typing, everywhere or only in servers or DMs.");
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
        let request = Request { method: "GET".into(), path: "/nope".into(), body: Vec::new(), origin: None };
        assert_eq!(handle(&paths, &request).status, 404);
        let home = Request { method: "GET".into(), path: "/".into(), body: Vec::new(), origin: None };
        assert_eq!(handle(&paths, &home).status, 200);
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn cross_origin_posts_are_refused() {
        assert!(local_origin(&None));
        assert!(local_origin(&Some("http://127.0.0.1:8787".into())));
        assert!(local_origin(&Some("http://localhost:8787".into())));
        assert!(!local_origin(&Some("https://evil.example".into())));

        let paths = scratch("csrf");
        let evil = Request {
            method: "POST".into(),
            path: "/api/plugin".into(),
            body: br#"{"id":"hide-typing","enabled":true}"#.to_vec(),
            origin: Some("https://evil.example".into()),
        };
        assert_eq!(handle(&paths, &evil).status, 403);
        assert!(!Config::load(&paths).enabled("hide-typing"), "a cross-site request changes nothing");
        _ = fs::remove_dir_all(&paths.root);
    }
}
