//! Snapshots of which plugins are enabled, to put back after a bad change. One a day while Discord starts, and one
//! before anything that changes many plugins at once. No plugin settings, storage, links or credentials are copied:
//! settings have arbitrary user-defined keys and cannot be classified safely without executing untrusted code.

use std::fs;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Config, Paths, without_bom, write_atomic};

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
}

fn read_json(path: &std::path::Path) -> Option<Value> {
    serde_json::from_slice(without_bom(&fs::read(path).ok()?)).ok()
}

fn entries(paths: &Paths) -> io::Result<Option<fs::ReadDir>> {
    match fs::symlink_metadata(paths.snapshots()) {
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => fs::read_dir(paths.snapshots()).map(Some),
        Ok(_) => Err(io::Error::other("snapshot directory is not a real directory")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn timestamp(path: &std::path::Path) -> Option<u64> {
    if path.extension().is_none_or(|ext| ext != "json") {
        return None;
    }
    let stem = path.file_stem()?.to_str()?;
    let at = stem.parse::<u64>().ok()?;
    (stem == at.to_string()).then_some(at)
}

/// Saves only plugin switches. Returns the snapshot's id, its time.
pub fn take(paths: &Paths, kind: &str, now: u64) -> io::Result<u64> {
    sanitize_legacy(paths)?;
    let switches = Config::load(paths).plugins.into_iter().filter(|(id, _)| crate::valid_plugin_id(id)).collect::<std::collections::BTreeMap<_, _>>();
    let config = serde_json::json!({"plugins": switches});
    let snapshot = Snapshot { at: now, kind: kind.to_owned(), config };
    write_atomic(&paths.snapshots().join(format!("{now}.json")), &serde_json::to_vec(&snapshot).map_err(io::Error::other)?)?;
    prune(paths);
    Ok(now)
}

/// Removes the obsolete full settings/config data from existing snapshots before they can be restored.
/// Only rewrite files that are actual timestamp-named snapshots, never follow symlinks.
pub fn sanitize_legacy(paths: &Paths) -> io::Result<()> {
    let Some(entries) = entries(paths)? else { return Ok(()) };
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let path = entry.path();
        let Some(at) = timestamp(&path) else { continue };
        let Some(json) = read_json(&path) else { continue };
        let Ok(mut snapshot) = serde_json::from_value::<Snapshot>(json.clone()) else { continue };
        if snapshot.at != at {
            continue;
        }
        let switches = snapshot
            .config
            .get("plugins")
            .and_then(Value::as_object)
            .map(|p| {
                p.iter()
                    .filter(|(id, on)| crate::valid_plugin_id(id) && on.is_boolean())
                    .map(|(id, on)| (id.clone(), on.clone()))
                    .collect::<serde_json::Map<String, Value>>()
            })
            .unwrap_or_default();
        snapshot.config = serde_json::json!({"plugins": switches});
        let safe = serde_json::to_value(snapshot).map_err(io::Error::other)?;
        if safe != json {
            write_atomic(&path, &serde_json::to_vec(&safe).map_err(io::Error::other)?)?;
        }
    }
    Ok(())
}

/// Every snapshot, newest first
pub fn list(paths: &Paths) -> Vec<Snapshot> {
    let mut found: Vec<Snapshot> = entries(paths)
        .ok()
        .flatten()
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            if !entry.file_type().ok()?.is_file() {
                return None;
            }
            let path = entry.path();
            let at = timestamp(&path)?;
            let snapshot: Snapshot = serde_json::from_value(read_json(&path)?).ok()?;
            (snapshot.at == at).then_some(snapshot)
        })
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
    if sanitize_legacy(paths).is_err() {
        return false;
    }
    let last = list(paths).into_iter().find(|snapshot| snapshot.kind == "daily").map_or(0, |snapshot| snapshot.at);
    now.saturating_sub(last) >= DAILY_EVERY && take(paths, "daily", now).is_ok()
}

/// Puts a snapshot back: only plugin switches. All live settings, storage and other config stay as they are.
pub fn restore(paths: &Paths, at: u64, now: u64) -> io::Result<()> {
    sanitize_legacy(paths)?;
    let snapshot = list(paths).into_iter().find(|snapshot| snapshot.at == at).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such snapshot"))?;
    take(paths, "restore", now.max(at + 1))?;
    let then: Config = serde_json::from_value(snapshot.config).map_err(io::Error::other)?;
    let mut config = Config::load(paths);
    config.plugins = then.plugins;
    config.save(paths)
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
    fn a_snapshot_puts_only_plugin_switches_back() {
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
        assert_eq!(read_json(&paths.settings("a")).unwrap()["word"], "after");
        assert!(paths.settings("b").exists(), "restoring switches never deletes live settings");
        let saved = fs::read_to_string(paths.snapshots().join(format!("{at}.json"))).unwrap();
        assert!(!saved.contains("before"));
        assert!(!saved.contains("settings"));
        let kinds: Vec<String> = list(&paths).into_iter().map(|snapshot| snapshot.kind).collect();
        assert_eq!(kinds, ["restore", "manual"], "what was there is kept too");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn legacy_snapshot_is_rewritten_without_credentials_or_settings() {
        let paths = scratch("legacy");
        fs::create_dir_all(paths.snapshots()).unwrap();
        let path = paths.snapshots().join("1000.json");
        fs::write(&path, br#"{"at":1000,"kind":"daily","config":{"plugins":{"a":true},"plugin_links":{"a":"https://example.test/a?token=private"}},"settings":{"a":{"secret":"private"}}}"#).unwrap();
        sanitize_legacy(&paths).unwrap();
        assert_eq!(read_json(&path).unwrap(), serde_json::json!({"at":1000,"kind":"daily","config":{"plugins":{"a":true}}}));
        _ = fs::remove_dir_all(&paths.root);
    }

    #[cfg(unix)]
    #[test]
    fn snapshots_do_not_follow_symlinked_directories() {
        use std::os::unix::fs::symlink;
        let paths = scratch("symlink");
        let outside = scratch("external");
        fs::create_dir_all(&outside.root).unwrap();
        fs::create_dir_all(&paths.root).unwrap();
        symlink(&outside.root, paths.snapshots()).unwrap();
        assert!(take(&paths, "manual", 1000).is_err());
        assert!(list(&paths).is_empty());
        assert!(!outside.root.join("1000.json").exists());
        _ = fs::remove_dir_all(&paths.root);
        _ = fs::remove_dir_all(&outside.root);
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
