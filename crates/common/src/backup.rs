//! Backup & Restore: Endcord's settings as one JSON file, as in Endcord's own Backup & Restore tab. A backup holds which
//! plugins are on, every plugin's settings, the theme and the update options; not plugins' own data (`storage\`), and not
//! the plugin or theme files themselves.
//!
//! Backups live in `backups\` under Endcord's folder, so one can be copied to another PC and imported there. An import
//! exports the current settings first, so it can always be undone.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Config, Paths, valid_plugin_id, write_atomic};

/// The format this build writes and reads
pub const FORMAT: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Backup {
    /// [`FORMAT`]; also what tells an Endcord Native backup from any other JSON file
    pub endcord_native: u32,
    /// Unix milliseconds
    pub created_at: u64,
    pub config: Config,
    /// Each plugin's settings file, by plugin id
    pub settings: BTreeMap<String, Value>,
}

/// One backup in the backups folder
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The file name, which is also what [`import`] takes
    pub name: String,
    pub created_at: u64,
}

impl Paths {
    pub fn backups(&self) -> PathBuf {
        self.root.join("backups")
    }
}

/// The settings as they are now
pub fn snapshot(paths: &Paths, now: u64) -> Backup {
    let mut settings = BTreeMap::new();
    if let Ok(entries) = fs::read_dir(paths.root.join("settings")) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(id) = path.file_stem().and_then(|stem| stem.to_str()).filter(|id| valid_plugin_id(id)) else { continue };
            if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
                continue;
            }
            if let Some(value) = fs::read(&path).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok()).filter(Value::is_object) {
                settings.insert(id.to_owned(), value);
            }
        }
    }
    Backup { endcord_native: FORMAT, created_at: now, config: Config::load(paths), settings }
}

/// `2026-12-05 14-03-09` for Unix milliseconds, in UTC
fn stamp(millis: u64) -> String {
    let seconds = millis / 1000;
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm)
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02} {:02}-{:02}-{:02}", rest / 3600, rest % 3600 / 60, rest % 60)
}

/// Writes the current settings to a new file in the backups folder and returns its path. `label` goes into the name
/// (`before-import` for the one an import makes).
pub fn export(paths: &Paths, now: u64, label: Option<&str>) -> io::Result<PathBuf> {
    let backup = snapshot(paths, now);
    let base = match label {
        Some(label) => format!("endcord-settings {} {label}", stamp(now)),
        None => format!("endcord-settings {}", stamp(now)),
    };
    let mut path = paths.backups().join(format!("{base}.json"));
    let mut n = 2;
    while path.exists() {
        path = paths.backups().join(format!("{base} ({n}).json"));
        n += 1;
    }
    write_atomic(&path, &serde_json::to_vec_pretty(&backup).map_err(io::Error::other)?)?;
    Ok(path)
}

fn read(paths: &Paths, name: &str) -> io::Result<Backup> {
    let plain = !name.is_empty() && !name.contains(['/', '\\', ':']) && name != "." && name != ".." && name.ends_with(".json");
    if !plain {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a backup file name"));
    }
    let backup: Backup = serde_json::from_slice(&fs::read(paths.backups().join(name))?)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, format!("not an Endcord Native backup: {error}")))?;
    if backup.endcord_native != FORMAT {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("a backup in format {}, this Endcord reads {FORMAT}", backup.endcord_native)));
    }
    Ok(backup)
}

/// The backups in the backups folder, newest first. Files that aren't backups are left out.
pub fn list(paths: &Paths) -> Vec<Entry> {
    let mut found: Vec<Entry> = fs::read_dir(paths.backups())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let backup = read(paths, &name).ok()?;
            Some(Entry { name, created_at: backup.created_at })
        })
        .collect();
    found.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| b.name.cmp(&a.name)));
    found
}

/// Replaces the current settings with backup `name`'s. The current ones are exported first (`before-import`), so the
/// import can be undone. The loader applies the change within a second.
pub fn import(paths: &Paths, name: &str, now: u64) -> io::Result<()> {
    let backup = read(paths, name)?;
    export(paths, now, Some("before-import"))?;
    backup.config.save(paths)?;
    let settings = paths.root.join("settings");
    if let Ok(entries) = fs::read_dir(&settings) {
        for entry in entries.flatten() {
            let path = entry.path();
            let id = path.file_stem().and_then(|stem| stem.to_str()).unwrap_or_default().to_owned();
            if path.extension().and_then(|extension| extension.to_str()) == Some("json") && !backup.settings.contains_key(&id) {
                _ = fs::remove_file(&path);
            }
        }
    }
    for (id, values) in &backup.settings {
        if valid_plugin_id(id) && values.is_object() {
            write_atomic(&paths.settings(id), &serde_json::to_vec_pretty(values).map_err(io::Error::other)?)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn scratch(name: &str) -> Paths {
        let root = std::env::temp_dir().join(format!("endcord-backup-{name}-{}", std::process::id()));
        _ = fs::remove_dir_all(&root);
        Paths::at(root)
    }

    #[test]
    fn stamps_are_dates() {
        assert_eq!(stamp(0), "1970-01-01 00-00-00");
        assert_eq!(stamp(1_764_943_389_000), "2025-12-05 14-03-09");
        assert_eq!(stamp(951_782_400_000), "2000-02-29 00-00-00");
    }

    #[test]
    fn export_then_import_brings_the_settings_back() {
        let paths = scratch("roundtrip");
        let mut config = Config::default();
        config.plugins.insert("hide-typing".into(), true);
        config.theme = Some("nord".into());
        config.save(&paths).unwrap();
        write_atomic(&paths.settings("hide-typing"), br#"{"where":"dms"}"#).unwrap();

        let saved = export(&paths, 1_000, None).unwrap();
        let name = saved.file_name().unwrap().to_str().unwrap().to_owned();
        assert_eq!(list(&paths), vec![Entry { name: name.clone(), created_at: 1_000 }]);

        // Change everything, then import
        Config::default().save(&paths).unwrap();
        write_atomic(&paths.settings("hide-typing"), br#"{"where":"servers"}"#).unwrap();
        write_atomic(&paths.settings("bot-filter"), br#"{"action":"notice"}"#).unwrap();
        import(&paths, &name, 2_000).unwrap();

        let config = Config::load(&paths);
        assert!(config.enabled("hide-typing"));
        assert_eq!(config.theme.as_deref(), Some("nord"));
        let values: Value = serde_json::from_slice(&fs::read(paths.settings("hide-typing")).unwrap()).unwrap();
        assert_eq!(values, json!({ "where": "dms" }));
        assert!(!paths.settings("bot-filter").exists(), "settings the backup doesn't have are gone");

        let backups = list(&paths);
        assert_eq!(backups.len(), 2, "the import kept what was there before it");
        assert!(backups[0].name.contains("before-import"));
        let before = read(&paths, &backups[0].name).unwrap();
        assert_eq!(before.settings["bot-filter"], json!({ "action": "notice" }));
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn only_backups_in_the_folder_are_read() {
        let paths = scratch("refuse");
        fs::create_dir_all(paths.backups()).unwrap();
        fs::write(paths.backups().join("notes.json"), br#"{"hello":1}"#).unwrap();
        fs::write(paths.backups().join("future.json"), br#"{"endcordNative":9,"createdAt":1,"config":{},"settings":{}}"#).unwrap();
        assert!(list(&paths).is_empty());
        assert!(import(&paths, "notes.json", 1).is_err());
        assert!(import(&paths, "future.json", 1).is_err());
        assert!(import(&paths, r"..\config.json", 1).is_err());
        assert!(import(&paths, "missing.json", 1).is_err());
        assert!(!paths.config().exists(), "a refused import writes nothing");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn two_exports_in_the_same_second_both_stay() {
        let paths = scratch("twice");
        let first = export(&paths, 5_000, None).unwrap();
        let second = export(&paths, 5_000, None).unwrap();
        assert_ne!(first, second);
        assert_eq!(list(&paths).len(), 2);
        _ = fs::remove_dir_all(&paths.root);
    }
}
