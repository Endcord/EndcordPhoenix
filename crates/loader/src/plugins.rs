//! Keeps the engine in step with Endcord's folder. Catalogs built-ins and loads only enabled, approved third-party plugins; picks up toggles,
//! setting changes and edited or added plugin files while Discord runs.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::RwLock;
use std::sync::atomic::{AtomicU64, Ordering};

use endcord_common::{Config, Paths, PluginStatus, plugin_sources};
use endcord_runtime::EngineThread;
use serde_json::{Map, Value};

use crate::log::Log;

fn read_settings_text(path: &std::path::Path) -> std::io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

struct Known {
    hash: String,
    name: String,
    description: String,
    schema: Value,
    /// The plugin's own buttons
    actions: Value,
    ui: Value,
    /// `popular`, `new`, …
    tags: Vec<String>,
    /// Takes full effect only after Discord restarts
    restart: bool,
    /// What it declared it reaches, by name
    permissions: Vec<String>,
    network_hosts: Vec<String>,
    conflicts: Vec<String>,
    /// What can go wrong for the account, shown on its card
    warning: Option<String>,
    loaded: bool,
    running: bool,
    error: Option<String>,
    /// How long its last load took, and its last load and start together
    load_millis: u32,
    millis: u32,
    /// The settings file as last applied, and its values
    settings_text: Option<String>,
    applied: Map<String, Value>,
}

pub struct Plugins {
    paths: Paths,
    known: BTreeMap<String, Known>,
    /// Plugins started since `take_started` was last asked
    started: Vec<String>,
    /// Turned on but kept off for this start, after starts that ended early. One turned on later still starts.
    held: BTreeSet<String>,
    /// The next sync holds back every plugin that's on
    holding: bool,
}

#[derive(Clone)]
struct NetworkGrant {
    generation: u64,
    hash: String,
    permissions: Vec<String>,
    hosts: Vec<String>,
}

static NETWORK_GRANTS: RwLock<BTreeMap<(PathBuf, String), NetworkGrant>> = RwLock::new(BTreeMap::new());
static NETWORK_GENERATION: AtomicU64 = AtomicU64::new(1);

fn revoke_network(paths: &Paths, id: &str) {
    NETWORK_GRANTS.write().unwrap_or_else(|e| e.into_inner()).remove(&(paths.root.clone(), id.to_owned()));
}

fn grant_network(paths: &Paths, id: &str, known: &Known) {
    if known.network_hosts.is_empty() {
        return;
    }
    let grant = NetworkGrant {
        generation: NETWORK_GENERATION.fetch_add(1, Ordering::Relaxed),
        hash: known.hash.clone(),
        permissions: known.permissions.clone(),
        hosts: known.network_hosts.clone(),
    };
    NETWORK_GRANTS.write().unwrap_or_else(|e| e.into_inner()).insert((paths.root.clone(), id.to_owned()), grant);
}

// The engine's start callback can fetch, so this registry must not take the plugin-folder mutex.
pub(crate) fn live_network_grant(paths: &Paths, plugin: &str, host: &str) -> Option<u64> {
    let key = (paths.root.clone(), plugin.to_owned());
    let grant = NETWORK_GRANTS.read().ok()?.get(&key)?.clone();
    if !endcord_common::tab::approved_network_host(paths, plugin, &grant.hash, &grant.permissions, &grant.hosts, host) {
        return None;
    }
    NETWORK_GRANTS.read().ok()?.get(&key).filter(|live| live.generation == grant.generation).map(|live| live.generation)
}

fn values(text: Option<&str>) -> Map<String, Value> {
    text.and_then(object).unwrap_or_default()
}

/// None unless the text is a JSON object. A leading byte-order mark is fine.
fn object(text: &str) -> Option<Map<String, Value>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    serde_json::from_str::<Value>(text).ok().and_then(|value| value.as_object().cloned())
}

/// Sends a plugin the settings from its file that it doesn't have yet. A setting missing from the file (Reset) goes back
/// to its default. One equal to the current value, or to the default if never set, is skipped.
fn apply_settings(id: &str, known: &mut Known, fresh: Map<String, Value>, engine: &EngineThread, log: &Log) {
    let default_of = |schema: &Value, key: &str| schema.get(key).and_then(|setting| setting.get("default")).cloned();
    let dropped: Vec<String> = known.applied.keys().filter(|key| !fresh.contains_key(*key)).cloned().collect();
    for key in dropped {
        let Some(default) = default_of(&known.schema, &key) else { continue };
        if known.applied.get(&key) == Some(&default) {
            continue;
        }
        match engine.set_setting(id.to_owned(), key.clone(), default.to_string()) {
            Ok(()) => _ = known.applied.insert(key, default),
            Err(_) => log.warn(&format!("{id}: a setting was not put back to its default")),
        }
    }
    for (key, value) in fresh {
        let has = known.applied.get(&key).cloned().or_else(|| default_of(&known.schema, &key));
        if has.as_ref() == Some(&value) {
            known.applied.insert(key, value);
            continue;
        }
        match engine.set_setting(id.to_owned(), key.clone(), value.to_string()) {
            Ok(()) => _ = known.applied.insert(key, value),
            Err(_) => log.warn(&format!("{id}: a setting was not applied")),
        }
    }
}

impl Plugins {
    pub fn new(paths: Paths) -> Self {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64);
        endcord_common::privacy_data::protect_existing(&paths);
        _ = endcord_common::privacy_data::scrub_legacy_profile_settings(&paths);
        _ = endcord_common::tab::scrub_saved_links(&paths);
        endcord_common::snapshot::daily(&paths, now);
        Self { paths, known: BTreeMap::new(), started: Vec::new(), held: BTreeSet::new(), holding: false }
    }

    /// Brings the engine in line with the folder. Returns whether anything changed.
    pub fn sync(&mut self, engine: &EngineThread, log: &Log) -> bool {
        self.sync_some(engine, log, false)
    }

    /// [`Plugins::sync`] for the plugins that are on only. Discord waits while the loader starts, and loading every
    /// built-in just to list it in the catalog took a few hundred milliseconds; the next sync loads the rest of the built-ins.
    pub fn sync_enabled(&mut self, engine: &EngineThread, log: &Log) -> bool {
        self.sync_some(engine, log, true)
    }

    fn sync_some(&mut self, engine: &EngineThread, log: &Log, enabled_only: bool) -> bool {
        let sources = plugin_sources(&self.paths);
        let config = Config::load(&self.paths);
        let mut changed = false;

        let gone: Vec<String> = self.known.keys().filter(|id| !sources.iter().any(|(source_id, _, _)| source_id == *id)).cloned().collect();
        for id in gone {
            revoke_network(&self.paths, &id);
            // Unload even if it didn't seem loaded, since a load that timed out may still have landed
            if self.known.remove(&id).is_some() {
                _ = engine.unload(id.clone());
                log.info(&format!("{id} was removed"));
            }
            changed = true;
        }

        for (id, source, builtin) in &sources {
            let enabled = config.source_enabled(id, source, *builtin) && endcord_common::tab::plugin_platform_reason(id).is_none();
            // Disabled or modified third-party code must not even be evaluated for catalog metadata. Unload the old
            // (previously approved) copy before considering anything from disk again.
            if !builtin && !enabled {
                revoke_network(&self.paths, id);
                if self.known.remove(id).is_some() {
                    _ = engine.unload(id.clone());
                    log.info(&format!("{id} stopped; its source is disabled or not approved"));
                    changed = true;
                }
                continue;
            }
            if enabled_only && !enabled && !self.known.contains_key(id) {
                continue;
            }
            let source_hash = endcord_common::sha256::hex(source.as_bytes());
            if self.known.get(id).is_none_or(|known| known.hash != source_hash) {
                revoke_network(&self.paths, id);
                if let Some(known) = self.known.get(id) {
                    // A load that timed out may still have landed, and the engine would refuse this one as a duplicate
                    _ = engine.unload(id.clone());
                    if known.loaded {
                        log.info(&format!("{id} changed on disk, reloading"));
                    }
                }
                let settings_text = fs::read_to_string(self.paths.settings(id)).ok();
                let loading = std::time::Instant::now();
                let loaded = engine.load(id.clone(), source.clone());
                let load_millis = u32::try_from(loading.elapsed().as_millis()).unwrap_or(u32::MAX);
                let known = match loaded {
                    Ok(info) => Known {
                        hash: source_hash,
                        name: info.name,
                        description: info.description,
                        schema: info.settings,
                        actions: info.actions,
                        ui: info.ui,
                        tags: info.tags,
                        restart: info.restart_needed,
                        permissions: info.permissions.iter().map(|permission| permission.name().to_owned()).collect(),
                        network_hosts: info.network_hosts,
                        conflicts: info.conflicts.clone(),
                        warning: info.warning.clone(),
                        loaded: true,
                        running: false,
                        error: None,
                        load_millis,
                        millis: load_millis,
                        applied: values(settings_text.as_deref()),
                        settings_text,
                    },
                    Err(_) => {
                        log.error(&format!("{id} didn't load"));
                        Known {
                            hash: source_hash,
                            name: id.clone(),
                            description: String::new(),
                            schema: Value::Null,
                            actions: Value::Null,
                            ui: Value::Null,
                            tags: Vec::new(),
                            restart: false,
                            permissions: Vec::new(),
                            network_hosts: Vec::new(),
                            conflicts: Vec::new(),
                            warning: None,
                            loaded: false,
                            running: false,
                            error: Some("Plugin failed to load".into()),
                            load_millis,
                            millis: load_millis,
                            settings_text,
                            applied: Map::new(),
                        }
                    }
                };
                self.known.insert(id.clone(), known);
                changed = true;
            }

            // Held even if it didn't load, so a reload later this start can't start it
            if self.holding && enabled {
                self.held.insert(id.clone());
            }
            let known = self.known.get_mut(id).expect("inserted above");
            if !known.loaded {
                continue;
            }
            let capabilities_approved =
                *builtin || (config.permissions_approved(id, &known.permissions) && config.network_hosts_approved(id, &known.network_hosts));
            let mut wanted = enabled && capabilities_approved;
            wanted &= !self.held.contains(id);
            if wanted && !known.running {
                if !builtin {
                    grant_network(&self.paths, id, known);
                }
                let starting = std::time::Instant::now();
                let started = engine.start(id.clone());
                known.millis = known.load_millis.saturating_add(u32::try_from(starting.elapsed().as_millis()).unwrap_or(u32::MAX));
                match started {
                    Ok(()) => {
                        known.running = true;
                        known.error = None;
                        self.started.push(id.clone());
                        log.info(&format!("{id} started"));
                    }
                    Err(_) => {
                        revoke_network(&self.paths, id);
                        known.error = Some("Plugin failed to start".into());
                        log.error(&format!("{id} didn't start"));
                    }
                }
                changed = true;
            } else if !wanted && (known.running || known.error.is_some()) {
                revoke_network(&self.paths, id);
                // A start that timed out may be running after all
                if engine.stop(id.clone()).is_err() {
                    log.warn(&format!("{id} stopped with an error"));
                }
                if known.running {
                    log.info(&format!("{id} stopped"));
                }
                known.running = false;
                known.error = None;
                changed = true;
            }

            if !capabilities_approved {
                continue;
            }
            let settings_text = match read_settings_text(&self.paths.settings(id)) {
                Ok(text) => text,
                Err(_) => {
                    // A read error is not a deleted settings file. Keep the last applied values.
                    continue;
                }
            };
            if settings_text != known.settings_text {
                // No file means defaults. An unreadable file is left alone, or the plugin would overwrite it with defaults.
                let fresh = match settings_text.as_deref() {
                    None => Some(Map::new()),
                    Some(text) => object(text),
                };
                match fresh {
                    Some(fresh) => {
                        apply_settings(id, known, fresh, engine, log);
                        changed = true;
                    }
                    None => log.warn(&format!("{id}: its settings file doesn't read as JSON, so its settings stay as they are")),
                }
                // Track what was read, not what the plugin writes back. Its write-back then finds every value already
                // applied, and a change made in between is still seen.
                known.settings_text = settings_text;
            }
        }
        self.holding = false;
        changed
    }

    pub fn take_started(&mut self) -> Vec<String> {
        std::mem::take(&mut self.started)
    }

    /// (id, display name)
    /// Keeps every plugin that's on from starting at the next sync, for the rest of this start
    pub fn hold_enabled(&mut self) {
        self.holding = true;
    }

    /// The plugins [`Plugins::hold_enabled`] kept off
    pub fn held(&self) -> Vec<String> {
        self.held.iter().cloned().collect()
    }

    pub fn running(&self) -> Vec<String> {
        self.known.iter().filter(|(_, known)| known.running).map(|(id, _)| id.clone()).collect()
    }

    pub fn names(&self) -> Vec<(String, String)> {
        self.known.iter().map(|(id, known)| (id.clone(), known.name.clone())).collect()
    }

    /// Makes the next [`Plugins::sync`] reload every plugin from its file and restart the enabled ones
    pub fn forget(&mut self) {
        for (id, known) in &mut self.known {
            revoke_network(&self.paths, id);
            known.hash.clear();
        }
    }

    /// Each plugin's display name, description and settings schema, as the engine read them
    pub fn catalog(&self) -> endcord_common::page::Catalog {
        self.known
            .iter()
            .map(|(id, known)| {
                let meta = endcord_common::page::PluginMeta {
                    name: known.name.clone(),
                    description: known.description.clone(),
                    tags: known.tags.clone(),
                    settings: known.schema.clone(),
                    actions: known.actions.clone(),
                    ui: known.ui.clone(),
                    restart: known.restart,
                    permissions: known.permissions.clone(),
                    network_hosts: known.network_hosts.clone(),
                    source_hash: Some(known.hash.clone()),
                    conflicts: known.conflicts.clone(),
                    warning: known.warning.clone(),
                };
                (id.clone(), meta)
            })
            .collect()
    }

    pub fn statuses(&self) -> Vec<PluginStatus> {
        self.known
            .iter()
            .map(|(id, known)| PluginStatus {
                id: id.clone(),
                name: known.name.clone(),
                running: known.running,
                error: known.error.clone(),
                errors: 0,
                millis: known.millis,
                memory_kb: 0,
                busy_ms: 0,
            })
            .collect()
    }
}

impl Drop for Plugins {
    fn drop(&mut self) {
        for id in self.known.keys() {
            revoke_network(&self.paths, id);
        }
    }
}

#[cfg(test)]
mod network_tests {
    use super::*;
    use crate::host::PhoenixHost;
    use endcord_runtime::Options;
    use std::sync::Arc;

    #[test]
    fn network_grants_are_tied_to_activated_source_and_generation() {
        let root = std::env::temp_dir().join(format!("endcord-live-network-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let paths = Paths::at(root.clone());
        fs::create_dir_all(paths.plugins()).unwrap();
        let plugin_file = paths.plugins().join("network-test.js");
        let source = r#"export default definePlugin({ name: 'Test', description: 'test', authors: [], permissions: ['net'], networkHosts: ['api.example.com'], start() {} });"#;
        fs::write(&plugin_file, source).unwrap();
        let hash = endcord_common::sha256::hex(source.as_bytes());
        let permissions = vec!["net".into()];
        let hosts = vec!["api.example.com".into()];
        let log = Arc::new(Log::open(&root.join("endcord.log")));
        let engine = EngineThread::spawn(Arc::new(PhoenixHost::new(paths.clone(), log.clone())), Options::default()).unwrap();
        let mut folder = Plugins::new(paths.clone());
        endcord_common::tab::set_plugin_source(&paths, "network-test", &hash, true).unwrap();
        folder.sync(&engine, &log);
        assert!(live_network_grant(&paths, "network-test", "api.example.com").is_none());
        endcord_common::tab::set_plugin_capabilities(&paths, "network-test", &hash, &permissions, &hosts).unwrap();
        folder.sync(&engine, &log);
        let first = live_network_grant(&paths, "network-test", "api.example.com").expect("current approved source");
        assert!(live_network_grant(&paths, "network-test", "sub.api.example.com").is_none());
        let mut config = Config::load(&paths);
        config.plugin_network_approvals.insert("network-test".into(), vec!["new.example.com".into()]);
        config.save(&paths).unwrap();
        assert!(live_network_grant(&paths, "network-test", "api.example.com").is_none());
        folder.sync(&engine, &log);
        endcord_common::tab::set_plugin_capabilities(&paths, "network-test", &hash, &permissions, &hosts).unwrap();
        folder.sync(&engine, &log);
        let second = live_network_grant(&paths, "network-test", "api.example.com").expect("new activation");
        assert_ne!(first, second);
        fs::write(&plugin_file, format!("{source} // changed")).unwrap();
        assert!(live_network_grant(&paths, "network-test", "api.example.com").is_none());
        folder.sync(&engine, &log);
        assert!(folder.running().is_empty());
        drop(folder);
        drop(engine);
        let _ = fs::remove_dir_all(root);
    }
}

#[test]
fn settings_read_error_is_not_treated_as_removal() {
    let dir = std::env::temp_dir().join(format!("endcord-settings-read-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("settings.json");
    assert_eq!(read_settings_text(&path).unwrap(), None);
    std::fs::write(&path, [0xff]).unwrap();
    assert!(read_settings_text(&path).is_err());
    std::fs::write(&path, "{}").unwrap();
    assert_eq!(read_settings_text(&path).unwrap().as_deref(), Some("{}"));
    std::fs::remove_dir_all(dir).unwrap();
}
