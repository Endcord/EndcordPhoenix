//! The control panel's data: it reads the same files the loader writes and the config the loader reads, and writes the
//! config and per-plugin settings back. Everything is the file contract in `endcord_common`; nothing here talks to
//! Discord or the loader directly.

use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use endcord_common::{BUILTIN, Config, Paths, Status, plugin_sources, request, theme, update, valid_plugin_id, write_atomic};
use endcord_runtime::{EngineThread, Host, Options, PluginInfo, StandIn};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::server::{Request, Response};

/// The page itself, built in
pub const INDEX_HTML: &str = include_str!("../ui/index.html");
const APP_CSS: &str = include_str!("../ui/app.css");
const APP_JS: &str = include_str!("../ui/app.js");
const VIEWS_JS: &str = include_str!("../ui/views.js");

/// How many trailing log lines the panel shows
const LOG_LINES: usize = 400;

/// A storage file bigger than this is not sent to the page; the panel shows its size instead
const DATA_LIMIT: u64 = 4 << 20;

/// The largest plugin file the panel will import. Real plugins are a few tens of KB; this only stops a stray huge file.
const IMPORT_LIMIT: usize = 256 << 10;

/// Plugins that act on deleted messages or bans. Plugins like these often keep copies of what other people deleted or
/// hid, so importing one is allowed, but the panel says so once.
const CONSENT_KEYWORDS: &[&str] = &["MESSAGE_DELETE", "GUILD_BAN_ADD"];
const CONSENT_NOTE: &str = "This plugin reacts to deleted messages or bans. Plugins like it often keep copies of what other people deleted or hid, so check that you are comfortable with that before you turn it on.";

/// Starter packs: the same shape as the Popular row in the panel. A pack turns its plugins on and leaves the rest alone.
struct Pack {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    plugins: &'static [&'static str],
}

const PACKS: &[Pack] = &[
    Pack {
        id: "essentials",
        name: "Essentials",
        description: "The quiet core: deleted messages kept, edits tracked, typing hidden, keywords filtered, links cleaned.",
        plugins: &[
            "message-logger",
            "edit-tracker",
            "hide-typing",
            "keyword-filter",
            "clear-urls",
            "session-summary",
            "mention-notifier",
            "dm-notifier",
            "message-stats",
            "emoji-library",
        ],
    },
    Pack {
        id: "privacy",
        name: "Privacy",
        description: "Less metadata, fewer previews, and a shield while you share your screen.",
        plugins: &[
            "hide-typing",
            "clear-urls",
            "embed-blocker",
            "attachment-hider",
            "zero-width-cleaner",
            "secret-guard",
            "suspicious-links",
            "streamer-shield",
        ],
    },
    Pack {
        id: "servers",
        name: "Servers",
        description: "Joins, leaves, boosts, roles, invites, and voice: the life of a server, kept readable.",
        plugins: &["member-logger", "member-counter", "boost-logger", "channel-logger", "voice-logger", "role-change-logger", "invite-logger", "ban-logger"],
    },
    Pack {
        id: "power",
        name: "Power user",
        description: "Search your messages, watch the gateway, keep a directory, and see the numbers behind the chat.",
        plugins: &[
            "message-search",
            "gateway-inspector",
            "server-directory",
            "reaction-tracker",
            "pin-tracker",
            "bulk-delete-logger",
            "activity-heatmap",
            "word-frequency",
        ],
    },
    Pack {
        id: "quiet",
        name: "Quiet",
        description: "Spam, bots, mass pings, and channels you would rather not see, filtered before they reach you.",
        plugins: &["spam-blocker", "bot-filter", "link-filter", "mention-filter", "user-filter", "channel-filter"],
    },
];

/// Routes one request. Unknown paths are 404; the wrong method is 405.
pub fn handle(paths: &Paths, request: &Request) -> Response {
    let (path, query) = request.path.split_once('?').unwrap_or((request.path.as_str(), ""));
    let path = path.split('#').next().unwrap_or("");
    match (request.method.as_str(), path) {
        ("GET", "/" | "/index.html") => Response::html(INDEX_HTML),
        ("GET", "/app.css") => Response { status: 200, content_type: "text/css; charset=utf-8", body: APP_CSS.as_bytes().to_vec() },
        ("GET", "/app.js") => Response { status: 200, content_type: "text/javascript; charset=utf-8", body: APP_JS.as_bytes().to_vec() },
        ("GET", "/views.js") => Response { status: 200, content_type: "text/javascript; charset=utf-8", body: VIEWS_JS.as_bytes().to_vec() },
        ("GET", "/api/state") => Response::json(200, serde_json::to_vec(&state(paths)).unwrap_or_default()),
        ("GET", "/api/data") => Response::json(200, serde_json::to_vec(&data(paths, query)).unwrap_or_default()),
        ("GET", "/api/health") => Response::json(200, br#"{"ok":true}"#.to_vec()),
        ("POST", _) if !local_origin(&request.origin) => Response::text(403, "cross-origin request refused"),
        ("POST", "/api/plugin") => act(set_plugin(paths, &request.body)),
        ("POST", "/api/settings") => act(set_settings(paths, &request.body)),
        ("POST", "/api/settings/reset") => act(reset_settings(paths, &request.body)),
        ("POST", "/api/bulk") => act(bulk(paths, &request.body)),
        ("POST", "/api/pack") => act(apply_pack(paths, &request.body)),
        ("POST", "/api/profile") => act(create_profile(paths, &request.body)),
        ("POST", "/api/profile/apply") => act(apply_profile(paths, &request.body)),
        ("POST", "/api/profile/delete") => act(delete_profile(paths, &request.body)),
        ("POST", "/api/plugin/import") => import_plugin(paths, &request.body),
        ("POST", "/api/launch") => act(launch(paths)),
        ("POST", "/api/open-home") => act(open_home(paths)),
        ("POST", "/api/theme") => act(select_theme(paths, &request.body)),
        ("POST", "/api/theme/import") => import_theme(paths, &request.body),
        ("POST", "/api/theme/delete") => act(delete_theme(paths, &request.body)),
        ("POST", "/api/theme/open-folder") => act(open_folder(&paths.themes())),
        ("POST", "/api/update/check") => {
            Response::json(200, serde_json::to_vec(&json!({ "ok": true, "check": crate::updater::check(paths) })).unwrap_or_default())
        }
        ("POST", "/api/update/download") => match crate::updater::download(paths) {
            Ok(staged) => Response::json(200, serde_json::to_vec(&json!({ "ok": true, "staged": staged })).unwrap_or_default()),
            Err(error) => Response::json(400, serde_json::to_vec(&json!({ "ok": false, "error": error })).unwrap_or_default()),
        },
        ("POST", "/api/update/settings") => act(update_settings(paths, &request.body)),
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

    let mut popular: Vec<String> = Vec::new();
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
            let tags = info.map(|info| info.tags.clone()).unwrap_or_default();
            if tags.iter().any(|tag| tag == "popular") {
                popular.push(id.clone());
            }
            let storage = fs::metadata(paths.storage(id)).ok();
            json!({
                "id": id,
                "name": name,
                "description": info.map(|info| info.description.clone()).unwrap_or_default(),
                "version": info.and_then(|info| info.version.clone()),
                "builtin": builtin,
                "category": info.map(|info| info.category.clone()).unwrap_or_else(|| "utility".into()),
                "tags": tags,
                "warning": info.and_then(|info| info.warning.clone()),
                "enabled": config.enabled(id),
                "running": reported.map(|plugin| plugin.running).unwrap_or(false),
                "error": reported.and_then(|plugin| plugin.error.clone()),
                "schema": info.map(|info| info.settings.clone()).unwrap_or_else(|| json!({})),
                "settings": settings_of(paths, id),
                "data": {
                    "exists": storage.is_some(),
                    "bytes": storage.as_ref().map(|meta| meta.len()).unwrap_or(0),
                    "updatedAt": storage.and_then(|meta| meta.modified().ok()).and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map(|since| since.as_millis() as u64),
                },
            })
        })
        .collect();

    let enabled = plugins.iter().filter(|plugin| plugin["enabled"] == true).count();
    let running = plugins.iter().filter(|plugin| plugin["running"] == true).count();
    let mut packs = Vec::new();
    packs.push(json!({
        "id": "popular",
        "name": "Popular",
        "description": "What people turn on first: deleted messages kept, ghost pings caught, DMs noticed, and a cleaner feed.",
        "plugins": popular,
    }));
    for pack in PACKS {
        packs.push(json!({
            "id": pack.id,
            "name": pack.name,
            "description": pack.description,
            "plugins": pack.plugins,
        }));
    }

    json!({
        "version": env!("CARGO_PKG_VERSION"),
        "home": paths.root.display().to_string(),
        "status": status.map(|status| serde_json::to_value(status).unwrap_or(Value::Null)),
        "plugins": plugins,
        "packs": packs,
        "profiles": profiles(paths),
        "summary": {
            "plugins": sources.len(),
            "enabled": enabled,
            "running": running,
            "popular": popular.len(),
        },
        "log": log_tail(paths),
        "toasts": toasts(paths),
        "themes": themes_state(paths, &config),
        "update": update_state(paths, &config),
        "request": request::last_request(paths),
        "generatedAt": now_millis(),
    })
}

/// The themes, the active one, and the tokens a theme can set
fn themes_state(paths: &Paths, config: &Config) -> Value {
    let list: Vec<Value> = theme::themes(paths)
        .into_iter()
        .map(|entry| {
            let (_, problems) = entry.theme.resolved();
            json!({
                "id": entry.id,
                "builtin": entry.builtin,
                "name": entry.theme.name,
                "author": entry.theme.author,
                "description": entry.theme.description,
                "base": entry.theme.base,
                "colors": entry.theme.colors,
                "problems": problems,
            })
        })
        .collect();
    json!({
        "active": config.theme,
        "list": list,
        "tokens": theme::TOKENS.iter().map(|(name, about)| json!({ "name": name, "about": about })).collect::<Vec<_>>(),
    })
}

/// This build's version, where updates come from, the last check, and a staged update waiting for the launcher
fn update_state(paths: &Paths, config: &Config) -> Value {
    json!({
        "current": env!("CARGO_PKG_VERSION"),
        "repository": crate::updater::repository(config),
        "prerelease": config.prerelease_updates,
        "check": update::load_check(paths),
        "staged": update::staged(paths),
    })
}

/// `{ "id": "nord" }` or `{ "id": null }` -> the active theme
fn select_theme(paths: &Paths, body: &[u8]) -> Result<(), String> {
    let value: Value = serde_json::from_slice(body).map_err(|error| error.to_string())?;
    let id = value.get("id").and_then(Value::as_str);
    theme::select(paths, id).map_err(|error| error.to_string())
}

/// `{ "name": "My Theme.json", "source": "{...}", "overwrite": false }` -> a user theme. 409 when it exists, so the page
/// can ask before replacing it.
fn import_theme(paths: &Paths, body: &[u8]) -> Response {
    let refuse = |status: u16, error: String| Response::json(status, serde_json::to_vec(&json!({ "ok": false, "error": error })).unwrap_or_default());
    let Ok(value) = serde_json::from_slice::<Value>(body) else { return refuse(400, "the request isn't JSON".into()) };
    let Some(name) = value.get("name").and_then(Value::as_str) else { return refuse(400, "missing name".into()) };
    let Some(source) = value.get("source").and_then(Value::as_str) else { return refuse(400, "missing source".into()) };
    let overwrite = value.get("overwrite").and_then(Value::as_bool).unwrap_or(false);
    if source.len() > 64 << 10 {
        return refuse(413, "a theme file is a few KB; that one is over 64 KB".into());
    }
    let lower = name.trim().to_ascii_lowercase();
    let stem = lower.strip_suffix(".json").unwrap_or(&lower);
    let id: String =
        stem.chars().map(|c| if c == ' ' || c == '_' { '-' } else { c }).filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-').collect();
    let id = id.trim_matches('-').to_owned();
    if !valid_plugin_id(&id) {
        return refuse(400, format!("{name:?} needs a name with letters, digits or dashes"));
    }
    if paths.theme(&id).exists() && !overwrite {
        return refuse(409, format!("a theme called {id} is already in the themes folder"));
    }
    match theme::import(paths, &id, source, true) {
        Ok(entry) => Response::json(200, serde_json::to_vec(&json!({ "ok": true, "id": entry.id, "name": entry.theme.name })).unwrap_or_default()),
        Err(error) => refuse(400, error),
    }
}

/// `{ "id": "mine" }` -> remove a user theme
fn delete_theme(paths: &Paths, body: &[u8]) -> Result<(), String> {
    let value: Value = serde_json::from_slice(body).map_err(|error| error.to_string())?;
    let id = value.get("id").and_then(Value::as_str).ok_or("missing id")?;
    theme::delete(paths, id)
}

/// `{ "repository": "owner/name" | null, "prerelease": bool }` -> where updates come from
fn update_settings(paths: &Paths, body: &[u8]) -> Result<(), String> {
    let value: Value = serde_json::from_slice(body).map_err(|error| error.to_string())?;
    let mut config = Config::load(paths);
    if let Some(repository) = value.get("repository") {
        match repository.as_str().map(str::trim).filter(|text| !text.is_empty()) {
            Some(text) if crate::updater::valid_repository(text) => config.update_repository = Some(text.to_owned()),
            Some(text) => return Err(format!("{text:?} isn't owner/name")),
            None => config.update_repository = None,
        }
    }
    if let Some(pre) = value.get("prerelease").and_then(Value::as_bool) {
        config.prerelease_updates = pre;
    }
    config.save(paths).map_err(|error| error.to_string())
}

/// Opens a folder of Endcord's home in the file manager, creating it first
fn open_folder(folder: &std::path::Path) -> Result<(), String> {
    fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    #[cfg(windows)]
    let program = "explorer";
    #[cfg(not(windows))]
    let program = "xdg-open";
    std::process::Command::new(program).arg(folder).spawn().map(|_| ()).map_err(|error| error.to_string())
}

fn now_millis() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or(0)
}

/// `GET /api/data?id=...`: one plugin's own storage, parsed when it is JSON, with a size cap.
fn data(paths: &Paths, query: &str) -> Value {
    let id = query.split('&').find_map(|pair| pair.strip_prefix("id=")).unwrap_or("");
    if !valid_plugin_id(id) {
        return json!({ "ok": false, "error": "not a plugin id" });
    }
    let path = paths.storage(id);
    let Ok(meta) = fs::metadata(&path) else {
        return json!({ "id": id, "exists": false, "bytes": 0, "data": null });
    };
    if meta.len() > DATA_LIMIT {
        return json!({ "id": id, "exists": true, "bytes": meta.len(), "truncated": true, "data": null });
    }
    let Ok(text) = fs::read_to_string(&path) else {
        return json!({ "id": id, "exists": true, "bytes": meta.len(), "data": null });
    };
    let value = serde_json::from_str::<Value>(&text).unwrap_or(Value::String(text));
    json!({ "id": id, "exists": true, "bytes": meta.len(), "updatedAt": meta.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map(|since| since.as_millis() as u64), "data": value })
}

/// The toast lines the loader wrote, newest last. Notifications are plain log lines by design, so no second file can go
/// out of sync with the log.
fn toasts(paths: &Paths) -> Vec<Value> {
    let Ok(text) = fs::read_to_string(paths.log()) else { return Vec::new() };
    let mut out = Vec::new();
    for line in text.lines().rev().take(LOG_LINES * 2) {
        let Some((at, rest)) = line.split_once(" [") else { continue };
        let Some((plugin, message)) = rest.split_once("] ") else { continue };
        let Some((level, text)) = message.split_once(' ') else { continue };
        let Some(text) = text.trim().strip_prefix("toast: ") else { continue };
        out.push(json!({ "at": at, "plugin": plugin, "level": level.trim(), "text": text }));
    }
    out.reverse();
    out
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

/// Opens Endcord's home folder in the file manager, so the settings, storage and log files are a click away.
#[cfg(windows)]
fn open_home(paths: &Paths) -> Result<(), String> {
    fs::create_dir_all(&paths.root).map_err(|error| error.to_string())?;
    std::process::Command::new("explorer").arg(&paths.root).spawn().map(|_| ()).map_err(|error| error.to_string())
}

#[cfg(not(windows))]
fn open_home(paths: &Paths) -> Result<(), String> {
    std::process::Command::new("xdg-open").arg(&paths.root).spawn().map(|_| ()).map_err(|error| error.to_string())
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

/// `{ "id": "..." }` -> write every declared setting's default, so the running plugin goes back to a clean slate.
fn reset_settings(paths: &Paths, body: &[u8]) -> Result<(), String> {
    let value: Value = serde_json::from_slice(body).map_err(|error| error.to_string())?;
    let id = value.get("id").and_then(Value::as_str).ok_or("missing id")?;
    if !valid_plugin_id(id) {
        return Err(format!("{id:?} isn't a plugin id"));
    }
    let sources = plugin_sources(paths);
    let infos = schema_map(&sources);
    let info = infos.get(id).ok_or_else(|| format!("{id} isn't loaded"))?;
    let mut defaults = serde_json::Map::new();
    if let Some(schema) = info.settings.as_object() {
        for (key, setting) in schema {
            if let Some(default) = setting.get("default") {
                defaults.insert(key.clone(), default.clone());
            }
        }
    }
    write_atomic(&paths.settings(id), serde_json::to_vec_pretty(&Value::Object(defaults)).map_err(|error| error.to_string())?.as_slice())
        .map_err(|error| error.to_string())
}

/// `{ "ids": ["..."], "enabled": true }` -> turn a batch on or off in one write
fn bulk(paths: &Paths, body: &[u8]) -> Result<(), String> {
    let value: Value = serde_json::from_slice(body).map_err(|error| error.to_string())?;
    let ids = value.get("ids").and_then(Value::as_array).ok_or("missing ids")?;
    let enabled = value.get("enabled").and_then(Value::as_bool).ok_or("missing enabled")?;
    let mut config = Config::load(paths);
    for id in ids {
        let Some(id) = id.as_str() else { continue };
        if !valid_plugin_id(id) {
            return Err(format!("{id:?} isn't a plugin id"));
        }
        config.plugins.insert(id.to_owned(), enabled);
    }
    config.save(paths).map_err(|error| error.to_string())
}

/// `{ "id": "privacy" }` -> turn a pack's plugins on, leaving everything else alone
fn apply_pack(paths: &Paths, body: &[u8]) -> Result<(), String> {
    let value: Value = serde_json::from_slice(body).map_err(|error| error.to_string())?;
    let id = value.get("id").and_then(Value::as_str).ok_or("missing id")?;
    let ids: Vec<String> = if id == "popular" {
        let sources = plugin_sources(paths);
        schema_map(&sources).into_iter().filter(|(_, info)| info.tags.iter().any(|tag| tag == "popular")).map(|(id, _)| id).collect()
    } else {
        PACKS.iter().find(|pack| pack.id == id).map(|pack| pack.plugins.iter().map(|id| (*id).to_owned()).collect()).ok_or_else(|| format!("no pack {id:?}"))?
    };
    if ids.is_empty() {
        return Err(format!("pack {id:?} is empty"));
    }
    let mut config = Config::load(paths);
    for id in ids {
        config.plugins.insert(id, true);
    }
    config.save(paths).map_err(|error| error.to_string())
}

/// `My Plugin.js` -> `my-plugin`. Only the characters a plugin id may hold survive, so a file name can't point outside the
/// plugins folder: `../../evil.js` becomes `evil`.
fn plugin_id_from_file(name: &str) -> Option<String> {
    let lower = name.trim().to_ascii_lowercase();
    let stem = lower.strip_suffix(".js")?;
    let id: String =
        stem.chars().map(|c| if c == ' ' || c == '_' { '-' } else { c }).filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-').collect();
    let id = id.trim_matches('-');
    valid_plugin_id(id).then(|| id.to_owned())
}

/// Loads a plugin file through the real engine, the way the panel reads every plugin, so a file that would not load is
/// never written. Returns what the plugin declares about itself.
fn check_plugin(id: &str, source: &str) -> Result<PluginInfo, String> {
    let host: Arc<dyn Host> = StandIn::new();
    let engine = EngineThread::spawn(host, Options::default()).map_err(|error| error.to_string())?;
    engine.load(id.to_owned(), source.to_owned()).map_err(|error| error.to_string())
}

/// `{ "name": "My Plugin.js", "source": "...", "overwrite": false }` -> a new plugin file in the plugins folder. It starts
/// off, because a plugin that isn't in the config is off. Refused: a built-in's name (it would shadow the built-in), a
/// file that doesn't load, and an existing file unless `overwrite` is set. That last one answers 409 so the page can ask.
fn import_plugin(paths: &Paths, body: &[u8]) -> Response {
    let refuse = |status: u16, error: String| Response::json(status, serde_json::to_vec(&json!({ "ok": false, "error": error })).unwrap_or_default());
    let Ok(value) = serde_json::from_slice::<Value>(body) else { return refuse(400, "the request isn't JSON".into()) };
    let Some(name) = value.get("name").and_then(Value::as_str) else { return refuse(400, "missing name".into()) };
    let Some(source) = value.get("source").and_then(Value::as_str) else { return refuse(400, "missing source".into()) };
    let overwrite = value.get("overwrite").and_then(Value::as_bool).unwrap_or(false);

    if source.len() > IMPORT_LIMIT {
        return refuse(413, format!("{name} is bigger than {} KB. A plugin is a few tens of KB.", IMPORT_LIMIT >> 10));
    }
    let Some(id) = plugin_id_from_file(name) else {
        return refuse(400, format!("{name:?} needs to be a .js file whose name has letters, digits or dashes"));
    };
    if BUILTIN.iter().any(|builtin| builtin.id == id.as_str()) {
        return refuse(400, format!("{id} is a built-in plugin. Save the file under another name."));
    }
    let target = paths.plugins().join(format!("{id}.js"));
    if target.exists() && !overwrite {
        return refuse(409, format!("{id}.js is already in the plugins folder"));
    }
    let info = match check_plugin(&id, source) {
        Ok(info) => info,
        Err(error) => return refuse(400, format!("{name} didn't load: {error}")),
    };
    if let Err(error) = write_atomic(&target, source.as_bytes()) {
        return refuse(500, error.to_string());
    }
    let note = CONSENT_KEYWORDS.iter().any(|word| source.contains(*word)).then_some(CONSENT_NOTE);
    Response::json(200, serde_json::to_vec(&json!({ "ok": true, "id": id, "name": info.name, "note": note })).unwrap_or_default())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Profile {
    id: String,
    name: String,
    plugins: Vec<String>,
    created_at: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct ProfileFile {
    profiles: Vec<Profile>,
}

impl ProfileFile {
    fn load(paths: &Paths) -> Self {
        fs::read(paths.root.join("profiles.json")).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    fn save(&self, paths: &Paths) -> Result<(), String> {
        write_atomic(&paths.root.join("profiles.json"), serde_json::to_vec_pretty(self).map_err(|error| error.to_string())?.as_slice())
            .map_err(|error| error.to_string())
    }
}

fn profiles(paths: &Paths) -> Value {
    let file = ProfileFile::load(paths);
    serde_json::to_value(file.profiles).unwrap_or_else(|_| json!([]))
}

/// `{ "name": "Evening" }` -> snapshot the plugins that are on right now
fn create_profile(paths: &Paths, body: &[u8]) -> Result<(), String> {
    let value: Value = serde_json::from_slice(body).map_err(|error| error.to_string())?;
    let name = value
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty() && name.len() <= 48)
        .ok_or("a profile needs a name of 1-48 characters")?;
    let config = Config::load(paths);
    let plugins: Vec<String> = config.plugins.iter().filter(|(_, on)| **on).map(|(id, _)| id.clone()).collect();
    let mut file = ProfileFile::load(paths);
    let created_at = now_millis();
    if let Some(existing) = file.profiles.iter_mut().find(|profile| profile.name.eq_ignore_ascii_case(name)) {
        existing.plugins = plugins;
        existing.created_at = created_at;
    } else {
        file.profiles.push(Profile { id: created_at.to_string(), name: name.to_owned(), plugins, created_at });
    }
    file.profiles.sort_by_key(|profile| std::cmp::Reverse(profile.created_at));
    file.save(paths)
}

/// `{ "id": "1796..." }` -> make that profile's plugin set the current set
fn apply_profile(paths: &Paths, body: &[u8]) -> Result<(), String> {
    let value: Value = serde_json::from_slice(body).map_err(|error| error.to_string())?;
    let id = value.get("id").and_then(Value::as_str).ok_or("missing id")?;
    let file = ProfileFile::load(paths);
    let profile = file.profiles.iter().find(|profile| profile.id == id).ok_or("no profile with that id")?;
    let mut config = Config::load(paths);
    for plugin in config.plugins.values_mut() {
        *plugin = false;
    }
    for id in &profile.plugins {
        if valid_plugin_id(id) {
            config.plugins.insert(id.clone(), true);
        }
    }
    config.save(paths).map_err(|error| error.to_string())
}

fn delete_profile(paths: &Paths, body: &[u8]) -> Result<(), String> {
    let value: Value = serde_json::from_slice(body).map_err(|error| error.to_string())?;
    let id = value.get("id").and_then(Value::as_str).ok_or("missing id")?;
    let mut file = ProfileFile::load(paths);
    let before = file.profiles.len();
    file.profiles.retain(|profile| profile.id != id);
    if file.profiles.len() == before {
        return Err("no profile with that id".into());
    }
    file.save(paths)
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
    fn the_catalog_has_fifty_plugins_and_fourteen_popular() {
        use endcord_common::BUILTIN;
        assert_eq!(BUILTIN.len(), 50);
        let host = StandIn::new();
        let engine = EngineThread::spawn(host, Options::default()).unwrap();
        let mut popular = 0;
        for builtin in BUILTIN {
            let info = engine.load(builtin.id.into(), builtin.source.into()).unwrap_or_else(|error| panic!("{}: {error}", builtin.id));
            assert!(!info.name.is_empty(), "{} has a name", builtin.id);
            assert!(!info.description.is_empty(), "{} has a description", builtin.id);
            assert!(!info.category.is_empty(), "{} has a category", builtin.id);
            if info.tags.iter().any(|tag| tag == "popular") {
                popular += 1;
            }
        }
        assert_eq!(popular, 14, "the Popular pack needs fourteen plugins");
    }

    #[test]
    fn every_builtin_loads_starts_and_survives_a_session() {
        use endcord_common::BUILTIN;
        use endcord_runtime::Level;

        let host = StandIn::new();
        host.sign_in(r#"{"id":"1","username":"me","global_name":"Me"}"#);
        let engine = EngineThread::spawn(host.clone(), Options::default()).unwrap();
        for builtin in BUILTIN {
            engine.load(builtin.id.into(), builtin.source.into()).unwrap_or_else(|error| panic!("{} didn't load: {error}", builtin.id));
        }
        for builtin in BUILTIN {
            engine.start(builtin.id.into()).unwrap_or_else(|error| panic!("{} didn't start: {error}", builtin.id));
        }

        let events: &[(&str, &str)] = &[
            (
                "READY",
                r#"{"user":{"id":"1","username":"me","global_name":"Me"},"guilds":[{"id":"g1"}],"private_channels":[{"id":"d1"}],"relationships":[{"id":"2","type":1,"user":{"id":"2","username":"friend","global_name":"Friend"}}]}"#,
            ),
            (
                "GUILD_CREATE",
                r#"{"id":"g1","name":"Test Server","member_count":42,"premium_tier":1,"premium_subscription_count":2,"icon":"abc","channels":[{"id":"c1","name":"general","type":0}],"roles":[{"id":"r1","name":"Member"}],"members":[{"user":{"id":"2","username":"friend"},"roles":["r1"],"nick":"buddy"}],"emojis":[{"id":"900000000000000001","name":"pog","animated":false}]}"#,
            ),
            (
                "MESSAGE_CREATE",
                r#"{"id":"m1","channel_id":"c1","guild_id":"g1","author":{"id":"2","username":"friend","global_name":"Friend"},"content":"hello https://example.com/?utm_source=x <:pog:900000000000000001>","timestamp":"2026-01-02T03:04:05.000000+00:00","mentions":[{"id":"1","username":"me"}],"mention_everyone":false,"embeds":[{"url":"https://example.com/?utm_source=x","type":"link"}],"attachments":[{"id":"a1","filename":"x.png","content_type":"image/png"}]}"#,
            ),
            ("TYPING_START", r#"{"channel_id":"c1","guild_id":"g1","user_id":"2"}"#),
            (
                "PRESENCE_UPDATE",
                r#"{"user":{"id":"2","username":"friend"},"guild_id":"g1","status":"online","activities":[{"type":4,"state":"working","emoji":{"name":"x"}}]}"#,
            ),
            ("MESSAGE_UPDATE", r#"{"id":"m1","channel_id":"c1","guild_id":"g1","content":"edited","mentions":[]}"#),
            ("MESSAGE_REACTION_ADD", r#"{"user_id":"2","channel_id":"c1","message_id":"m1","guild_id":"g1","emoji":{"id":"900000000000000001","name":"pog"}}"#),
            ("GUILD_MEMBER_ADD", r#"{"guild_id":"g1","user":{"id":"3","username":"new","bot":false}}"#),
            (
                "GUILD_MEMBER_UPDATE",
                r#"{"guild_id":"g1","user":{"id":"2","username":"friend"},"roles":[],"nick":"new buddy","premium_since":"2026-01-02T03:00:00+00:00"}"#,
            ),
            ("CHANNEL_CREATE", r#"{"id":"c2","guild_id":"g1","name":"new-channel","type":0}"#),
            ("CHANNEL_UPDATE", r#"{"id":"c2","guild_id":"g1","name":"renamed","type":0}"#),
            ("THREAD_CREATE", r#"{"id":"t1","guild_id":"g1","parent_id":"c1","name":"a thread","type":11}"#),
            ("GUILD_ROLE_CREATE", r#"{"guild_id":"g1","role":{"id":"r2","name":"New Role","color":1}}"#),
            ("GUILD_ROLE_UPDATE", r#"{"guild_id":"g1","role":{"id":"r2","name":"Renamed Role","color":2}}"#),
            (
                "INVITE_CREATE",
                r#"{"code":"abc","guild":{"id":"g1","name":"Test Server"},"channel":{"id":"c1","name":"general"},"inviter":{"id":"2","username":"friend"}}"#,
            ),
            ("GUILD_BAN_ADD", r#"{"guild_id":"g1","user":{"id":"9","username":"bad"},"reason":"spam"}"#),
            ("VOICE_STATE_UPDATE", r#"{"guild_id":"g1","channel_id":"c1","user_id":"2","self_stream":true}"#),
            ("RELATIONSHIP_ADD", r#"{"id":"3","type":3,"user":{"id":"3","username":"new"}}"#),
            ("USER_UPDATE", r#"{"id":"2","username":"friend2","global_name":"Friend Two","avatar":"xyz"}"#),
            ("CALL_CREATE", r#"{"channel_id":"d1","ringing":["1"]}"#),
            ("GUILD_EMOJIS_UPDATE", r#"{"guild_id":"g1","emojis":[{"id":"900000000000000002","name":"cat","animated":true}]}"#),
            ("CHANNEL_PINS_UPDATE", r#"{"channel_id":"c1","guild_id":"g1","last_pin_timestamp":"2026-01-02T03:04:05.000000+00:00"}"#),
            ("THREAD_DELETE", r#"{"id":"t1","guild_id":"g1","parent_id":"c1","name":"a thread"}"#),
            ("GUILD_ROLE_DELETE", r#"{"guild_id":"g1","role_id":"r2"}"#),
            ("CHANNEL_DELETE", r#"{"id":"c2","guild_id":"g1","name":"renamed"}"#),
            ("MESSAGE_DELETE", r#"{"id":"m1","channel_id":"c1","guild_id":"g1"}"#),
            ("MESSAGE_DELETE_BULK", r#"{"ids":["m1"],"channel_id":"c1","guild_id":"g1"}"#),
            ("GUILD_MEMBER_REMOVE", r#"{"guild_id":"g1","user":{"id":"3","username":"new"}}"#),
            ("CALL_DELETE", r#"{"channel_id":"d1"}"#),
            ("RESUMED", r#"{}"#),
        ];
        for (event, payload) in events {
            engine.gateway((*event).into(), (*payload).into());
        }

        for builtin in BUILTIN {
            engine.stop(builtin.id.into()).unwrap_or_else(|error| panic!("{} didn't stop: {error}", builtin.id));
        }
        let errors: Vec<String> =
            host.logs().into_iter().filter(|line| line.level == Level::Error).map(|line| format!("{}: {}", line.plugin, line.message)).collect();
        assert!(errors.is_empty(), "plugins logged errors:\n{}", errors.join("\n"));
        assert!(!host.toasts().is_empty(), "at least the notification plugins raised something");
    }

    /// A minimal plugin, in the same shape as the built-ins
    const SAMPLE: &str = r#"export default definePlugin({
        name: "Hello",
        description: "Says hello.",
        authors: [{ name: "Me" }],
        category: "utility",
        start(ctx) {},
    });"#;

    fn import_body(name: &str, source: &str, overwrite: bool) -> Vec<u8> {
        json!({ "name": name, "source": source, "overwrite": overwrite }).to_string().into_bytes()
    }

    #[test]
    fn import_adds_a_plugin_that_starts_off_and_shows_in_the_panel() {
        let paths = scratch("import");
        let reply = import_plugin(&paths, &import_body("My Hello.JS", SAMPLE, false));
        assert_eq!(reply.status, 200);
        let answer: Value = serde_json::from_slice(&reply.body).unwrap();
        assert_eq!(answer["id"], "my-hello");
        assert_eq!(answer["name"], "Hello");
        assert!(answer["note"].is_null());
        assert!(paths.plugins().join("my-hello.js").is_file());
        assert!(!Config::load(&paths).enabled("my-hello"), "an imported plugin starts off");

        let state = state(&paths);
        let imported = state["plugins"].as_array().unwrap().iter().find(|plugin| plugin["id"] == "my-hello").unwrap();
        assert_eq!(imported["builtin"], false);
        assert_eq!(imported["name"], "Hello");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn import_refuses_what_would_not_load_or_would_clobber() {
        let paths = scratch("import-refuse");
        // a file that doesn't define a plugin is never written
        assert_eq!(import_plugin(&paths, &import_body("broken.js", "export default 5;", false)).status, 400);
        assert!(!paths.plugins().join("broken.js").exists());
        // not a .js file, and nothing left of the name once cleaned up
        assert_eq!(import_plugin(&paths, &import_body("notes.txt", SAMPLE, false)).status, 400);
        assert_eq!(import_plugin(&paths, &import_body("!!!.js", SAMPLE, false)).status, 400);
        // a built-in's name would shadow the built-in
        assert_eq!(import_plugin(&paths, &import_body("hide-typing.js", SAMPLE, false)).status, 400);
        assert!(!paths.plugins().join("hide-typing.js").exists());
        // too big
        let huge = format!("{SAMPLE}\n// {}", "x".repeat(IMPORT_LIMIT));
        assert_eq!(import_plugin(&paths, &import_body("huge.js", &huge, false)).status, 413);
        // a second import under the same name needs overwrite; the refusal is 409 so the page can ask first
        assert_eq!(import_plugin(&paths, &import_body("hello.js", SAMPLE, false)).status, 200);
        assert_eq!(import_plugin(&paths, &import_body("hello.js", SAMPLE, false)).status, 409);
        assert_eq!(import_plugin(&paths, &import_body("hello.js", SAMPLE, true)).status, 200);
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn import_names_become_plugin_ids_that_cannot_leave_the_folder() {
        assert_eq!(plugin_id_from_file("My Plugin.js").as_deref(), Some("my-plugin"));
        assert_eq!(plugin_id_from_file("Under_Score.JS").as_deref(), Some("under-score"));
        assert_eq!(plugin_id_from_file("../../evil.js").as_deref(), Some("evil"));
        assert_eq!(plugin_id_from_file("C:\\x\\y.js").as_deref(), Some("cxy"));
        assert_eq!(plugin_id_from_file("-.js"), None);
        assert_eq!(plugin_id_from_file("plain"), None);

        let paths = scratch("import-traversal");
        assert_eq!(import_plugin(&paths, &import_body("../../evil.js", SAMPLE, false)).status, 200);
        assert!(paths.plugins().join("evil.js").is_file(), "the file lands inside the plugins folder");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn imports_that_act_on_deleted_messages_carry_a_note() {
        let paths = scratch("import-note");
        let keeper = SAMPLE.replace("start(ctx) {}", r#"start(ctx) { ctx.gateway.on("MESSAGE_DELETE", () => {}); }"#);
        let reply = import_plugin(&paths, &import_body("keeper.js", &keeper, false));
        let answer: Value = serde_json::from_slice(&reply.body).unwrap();
        assert!(answer["note"].as_str().is_some_and(|note| note.contains("deleted")));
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

        let import = Request {
            method: "POST".into(),
            path: "/api/plugin/import".into(),
            body: import_body("evil.js", SAMPLE, false),
            origin: Some("https://evil.example".into()),
        };
        assert_eq!(handle(&paths, &import).status, 403);
        assert!(!paths.plugins().join("evil.js").exists(), "a cross-site import writes nothing");
        _ = fs::remove_dir_all(&paths.root);
    }
}
