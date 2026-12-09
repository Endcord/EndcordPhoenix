//! Copies of Endcord's config and every plugin's settings, to put back after a bad change. One a day while Discord
//! starts, and one before anything that changes many plugins at once. Plugins' storage isn't included.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Config, Paths, valid_plugin_id, without_bom, write_atomic};

const KEEP: usize = 14;
const KEEP_DAILY: usize = 7;
/// A start this long after the last daily one takes another
const DAILY_EVERY: u64 = 20 * 60 * 60 * 1000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    /// Unix milliseconds
    pub at: u64,
    /// `daily`, `profile`, `restore` or `manual`
    pub kind: String,
    pub config: Value,
    /// Plugin id to its settings file's JSON
    pub settings: BTreeMap<String, Value>,
}

impl Snapshot {
    pub fn plugins_on(&self) -> usize {
        self.config.get("plugins").and_then(Value::as_object).map_or(0, |plugins| plugins.values().filter(|on| **on == Value::Bool(true)).count())
    }
}

impl Paths {
    pub fn snapshots(&self) -> PathBuf {
        self.root.join("snapshots")
    }

    fn settings_folder(&self) -> PathBuf {
        self.root.join("settings")
    }
}

fn read_json(path: &std::path::Path) -> Option<Value> {
    serde_json::from_slice(without_bom(&fs::read(path).ok()?)).ok()
}

/// Saves the config and the settings as they are now. Returns the snapshot's id, its time.
pub fn take(paths: &Paths, kind: &str, now: u64) -> io::Result<u64> {
    let config = serde_json::to_value(Config::load(paths)).map_err(io::Error::other)?;
    let mut settings = BTreeMap::new();
    for entry in fs::read_dir(paths.settings_folder()).into_iter().flatten().flatten() {
        let path = entry.path();
        let Some(id) = path.file_stem().and_then(|stem| stem.to_str()).filter(|id| valid_plugin_id(id)) else { continue };
        if path.extension().is_some_and(|extension| extension == "json")
            && let Some(json) = read_json(&path)
        {
            settings.insert(id.to_owned(), json);
        }
    }
    let snapshot = Snapshot { at: now, kind: kind.to_owned(), config, settings };
    fs::create_dir_all(paths.snapshots())?;
    write_atomic(&paths.snapshots().join(format!("{now}.json")), &serde_json::to_vec(&snapshot).map_err(io::Error::other)?)?;
    prune(paths);
    Ok(now)
}

/// Every snapshot, newest first
pub fn list(paths: &Paths) -> Vec<Snapshot> {
    let mut found: Vec<Snapshot> = fs::read_dir(paths.snapshots())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| read_json(&entry.path()))
        .filter_map(|json| serde_json::from_value(json).ok())
        .collect();
    found.sort_by_key(|snapshot| std::cmp::Reverse(snapshot.at));
    found
}

fn prune(paths: &Paths) {
    let mut daily = 0;
    for (index, snapshot) in list(paths).into_iter().enumerate() {
        daily += usize::from(snapshot.kind == "daily");
        if index >= KEEP || (snapshot.kind == "daily" && daily > KEEP_DAILY) {
            _ = fs::remove_file(paths.snapshots().join(format!("{}.json", snapshot.at)));
        }
    }
}

/// Takes the day's snapshot if the last daily one is old enough. Returns whether it did.
pub fn daily(paths: &Paths, now: u64) -> bool {
    let last = list(paths).into_iter().find(|snapshot| snapshot.kind == "daily").map_or(0, |snapshot| snapshot.at);
    now.saturating_sub(last) >= DAILY_EVERY && take(paths, "daily", now).is_ok()
}

/// Puts a snapshot back: which plugins are on, and every plugin's settings as they were (a plugin without a file then
/// goes back to its defaults). The rest of the config (update choices, a version gone back from, profiles, links)
/// stays as it is now. What's there now is kept as a `restore` snapshot first.
pub fn restore(paths: &Paths, at: u64, now: u64) -> io::Result<()> {
    let snapshot = list(paths).into_iter().find(|snapshot| snapshot.at == at).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such snapshot"))?;
    take(paths, "restore", now.max(at + 1))?;
    let then: Config = serde_json::from_value(snapshot.config).map_err(io::Error::other)?;
    let mut config = Config::load(paths);
    config.plugins = then.plugins;
    config.save(paths)?;
    fs::create_dir_all(paths.settings_folder())?;
    for entry in fs::read_dir(paths.settings_folder())?.flatten() {
        let path = entry.path();
        let id = path.file_stem().and_then(|stem| stem.to_str()).unwrap_or_default().to_owned();
        if path.extension().is_some_and(|extension| extension == "json") && !snapshot.settings.contains_key(&id) {
            fs::remove_file(&path)?;
        }
    }
    for (id, json) in &snapshot.settings {
        if valid_plugin_id(id) {
            write_atomic(&paths.settings(id), &serde_json::to_vec_pretty(json).map_err(io::Error::other)?)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> Paths {
        let root = std::env::temp_dir().join(format!("endcord-snapshot-{name}-{}", std::process::id()));
        _ = fs::remove_dir_all(&root);
        Paths::at(root)
    }

    #[test]
    fn a_snapshot_puts_config_and_settings_back() {
        let paths = scratch("restore");
        crate::tab::set_plugin(&paths, "a", true).unwrap();
        fs::create_dir_all(paths.root.join("settings")).unwrap();
        fs::write(paths.settings("a"), br#"{"word":"before"}"#).unwrap();
        let at = take(&paths, "manual", 1_000).unwrap();

        crate::tab::set_plugin(&paths, "a", false).unwrap();
        crate::tab::set_plugin(&paths, "b", true).unwrap();
        fs::write(paths.settings("a"), br#"{"word":"after"}"#).unwrap();
        fs::write(paths.settings("b"), br#"{"x":1}"#).unwrap();

        let mut later = Config::load(&paths);
        later.skip_version = Some("0.2.0".into());
        later.save(&paths).unwrap();
        restore(&paths, at, 2_000).unwrap();
        let config = Config::load(&paths);
        assert_eq!(config.skip_version.as_deref(), Some("0.2.0"), "only plugins come back, not the update choices");
        assert!(config.enabled("a") && !config.enabled("b"));
        assert_eq!(read_json(&paths.settings("a")).unwrap()["word"], "before");
        assert!(!paths.settings("b").exists(), "a plugin with no settings then goes back to its defaults");
        let kinds: Vec<String> = list(&paths).into_iter().map(|snapshot| snapshot.kind).collect();
        assert_eq!(kinds, ["restore", "manual"], "what was there is kept too");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn one_daily_snapshot_a_day_and_only_so_many_kept() {
        let paths = scratch("daily");
        let day = 24 * 60 * 60 * 1000;
        assert!(daily(&paths, day));
        assert!(!daily(&paths, day + 60_000), "not twice in a day");
        for n in 2..12 {
            assert!(daily(&paths, n * day));
        }
        assert_eq!(list(&paths).len(), KEEP_DAILY);
        for n in 0..20 {
            take(&paths, "profile", 100 * day + n).unwrap();
        }
        assert_eq!(list(&paths).len(), KEEP);
        _ = fs::remove_dir_all(&paths.root);
    }
}
