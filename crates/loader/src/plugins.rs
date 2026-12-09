//! Keeps the engine in step with Endcord's folder: loads every plugin, runs the ones the config turns on, and applies
//! changes while Discord runs — a plugin switched on or off, a setting changed, a plugin file edited or added.

use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};

use endcord_common::{Config, Paths, PluginStatus, plugin_sources};
use endcord_runtime::EngineThread;
use serde_json::{Map, Value};

use crate::log::Log;

struct Known {
    hash: u64,
    name: String,
    description: String,
    /// The settings schema the plugin declared
    schema: Value,
    /// The plugin's own buttons
    actions: Value,
    /// `popular`, `new`, …
    tags: Vec<String>,
    /// It shows fully only after Discord restarts
    restart: bool,
    loaded: bool,
    running: bool,
    error: Option<String>,
    /// The settings file as last applied, and its values
    settings_text: Option<String>,
    applied: Map<String, Value>,
}

pub struct Plugins {
    paths: Paths,
    known: BTreeMap<String, Known>,
    /// Plugins started since `take_started` was last asked
    started: Vec<String>,
}

fn hash(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

fn values(text: Option<&str>) -> Map<String, Value> {
    text.and_then(object).unwrap_or_default()
}

/// A settings file's text as its values; None when it isn't a JSON object (a byte-order mark first is fine)
fn object(text: &str) -> Option<Map<String, Value>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    serde_json::from_str::<Value>(text).ok().and_then(|value| value.as_object().cloned())
}

/// Hands a plugin the settings in its file that it doesn't have yet. A setting left out of the file (Reset) goes back
/// to its default; one equal to what the plugin has (or to its default, never set) is skipped.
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
            Err(error) => log.warn(&format!("{id}: setting {key} not put back to its default: {error}")),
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
            Err(error) => log.warn(&format!("{id}: setting {key} not applied: {error}")),
        }
    }
}

impl Plugins {
    pub fn new(paths: Paths) -> Self {
        Self { paths, known: BTreeMap::new(), started: Vec::new() }
    }

    /// Brings the engine in line with the folder. Returns whether anything changed.
    pub fn sync(&mut self, engine: &EngineThread, log: &Log) -> bool {
        let sources = plugin_sources(&self.paths);
        let config = Config::load(&self.paths);
        let mut changed = false;

        let gone: Vec<String> = self.known.keys().filter(|id| !sources.iter().any(|(source_id, _, _)| source_id == *id)).cloned().collect();
        for id in gone {
            // Unloaded even when it didn't seem loaded: a load that ran past its wait may still have gone in
            if self.known.remove(&id).is_some() {
                _ = engine.unload(id.clone());
                log.info(&format!("{id} was removed"));
            }
            changed = true;
        }

        for (id, source, _) in &sources {
            let source_hash = hash(source);
            if self.known.get(id).is_none_or(|known| known.hash != source_hash) {
                if let Some(known) = self.known.get(id) {
                    // Even one that didn't seem loaded: a load that ran past its wait may still have gone in, and the
                    // engine would refuse this one as already loaded
                    _ = engine.unload(id.clone());
                    if known.loaded {
                        log.info(&format!("{id} changed on disk, reloading"));
                    }
                }
                let settings_text = fs::read_to_string(self.paths.settings(id)).ok();
                let known = match engine.load(id.clone(), source.clone()) {
                    Ok(info) => Known {
                        hash: source_hash,
                        name: info.name,
                        description: info.description,
                        schema: info.settings,
                        actions: info.actions,
                        tags: info.tags,
                        restart: info.restart_needed,
                        loaded: true,
                        running: false,
                        error: None,
                        applied: values(settings_text.as_deref()),
                        settings_text,
                    },
                    Err(error) => {
                        log.error(&format!("{id} didn't load: {error}"));
                        Known {
                            hash: source_hash,
                            name: id.clone(),
                            description: String::new(),
                            schema: Value::Null,
                            actions: Value::Null,
                            tags: Vec::new(),
                            restart: false,
                            loaded: false,
                            running: false,
                            error: Some(error.to_string()),
                            settings_text,
                            applied: Map::new(),
                        }
                    }
                };
                self.known.insert(id.clone(), known);
                changed = true;
            }

            let known = self.known.get_mut(id).expect("inserted above");
            if !known.loaded {
                continue;
            }
            let wanted = config.enabled(id);
            if wanted && !known.running {
                match engine.start(id.clone()) {
                    Ok(()) => {
                        known.running = true;
                        known.error = None;
                        self.started.push(id.clone());
                        log.info(&format!("{id} started"));
                    }
                    Err(error) => {
                        known.error = Some(error.to_string());
                        log.error(&format!("{id} didn't start: {error}"));
                    }
                }
                changed = true;
            } else if !wanted && (known.running || known.error.is_some()) {
                // A start that failed may only have run past its wait, and be running in the engine after all
                if let Err(error) = engine.stop(id.clone()) {
                    log.warn(&format!("{id} stopped with an error: {error}"));
                }
                if known.running {
                    log.info(&format!("{id} stopped"));
                }
                known.running = false;
                known.error = None;
                changed = true;
            }

            let settings_text = fs::read_to_string(self.paths.settings(id)).ok();
            if settings_text != known.settings_text {
                // No file: every setting at its default. A file that doesn't read is left alone, rather than every
                // setting reset (and the file written over with the defaults by the plugin)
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
                // Compared with what was read, not with what the plugin writes back: the plugin's write comes as news
                // next time, and finds every value already applied, while a change made in between is still seen
                known.settings_text = settings_text;
            }
        }
        changed
    }

    /// Makes the next [`Plugins::sync`] load every plugin again from its file, and start again the ones that are on
    /// The plugins started since this was last asked
    pub fn take_started(&mut self) -> Vec<String> {
        std::mem::take(&mut self.started)
    }

    /// Each plugin's name as it calls itself
    pub fn names(&self) -> Vec<(String, String)> {
        self.known.iter().map(|(id, known)| (id.clone(), known.name.clone())).collect()
    }

    pub fn forget(&mut self) {
        for known in self.known.values_mut() {
            known.hash = 0;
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
                    restart: known.restart,
                };
                (id.clone(), meta)
            })
            .collect()
    }

    pub fn statuses(&self) -> Vec<PluginStatus> {
        self.known
            .iter()
            .map(|(id, known)| PluginStatus { id: id.clone(), name: known.name.clone(), running: known.running, error: known.error.clone() })
            .collect()
    }
}
