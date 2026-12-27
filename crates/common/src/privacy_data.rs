//! Owner-only files and an explicit, restart-time data purge. No arbitrary paths are accepted from the UI.
//! Plugin storage is cached in the running engine: clearing it while plugins are alive would let them write it back.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde_json::Value;

use crate::{Paths, restrict_dir, restrict_file, valid_plugin_id, write_atomic};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Purge {
    Storage,
    PluginStorage(String),
    Logs,
    LegacyBackups,
    All,
}

pub struct StoredPlugin {
    pub id: String,
    pub bytes: u64,
    pub modified_at: Option<u64>,
}

const DIRS: &[&str] = &["settings", "storage", "snapshots", "preference-backups", "logs", "cache", "plugins", "catalog", "updates"];
const FILES: &[&str] = &["config.json", "config.json.unreadable", "status.json", "crash.json", "guard.json", "starting.json", "last-good.json"];

fn backup_name(name: &str) -> bool {
    name.strip_prefix("backup-bin.")
        .or_else(|| name.strip_prefix("backup-gui."))
        .is_some_and(|suffix| !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit()))
}

fn marker(paths: &Paths) -> PathBuf {
    paths.root.join("purge-data.pending")
}

fn link_like(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & REPARSE_POINT != 0 {
            return true;
        }
    }
    meta.file_type().is_symlink()
}

fn real_directory(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() && !link_like(&meta) => Ok(true),
        Ok(_) => Err(io::Error::other("Endcord data path is not a real directory")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn real_root(paths: &Paths) -> io::Result<bool> {
    real_directory(&paths.root)
}

/// On-disk sizes and last write times only; never opens plugin storage contents.
pub fn stored_plugins(paths: &Paths) -> io::Result<Vec<StoredPlugin>> {
    let dir = paths.root.join("storage");
    if !real_root(paths)? || !real_directory(&dir)? {
        return Ok(Vec::new());
    }
    let mut plugins = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(id) = name.to_str().and_then(|name| name.strip_suffix(".json")).filter(|id| valid_plugin_id(id)) else {
            continue;
        };
        let meta = match fs::symlink_metadata(entry.path()) {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        if !meta.is_file() || link_like(&meta) {
            continue;
        }
        let modified_at = meta.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map(|duration| duration.as_millis() as u64);
        plugins.push(StoredPlugin { id: id.into(), bytes: meta.len(), modified_at });
    }
    plugins.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(plugins)
}

pub fn legacy_backups(paths: &Paths) -> io::Result<Vec<PathBuf>> {
    if !real_root(paths)? {
        return Ok(Vec::new());
    }
    let mut backups = Vec::new();
    for entry in fs::read_dir(&paths.root)? {
        let entry = entry?;
        if entry.file_name().to_str().is_some_and(backup_name) {
            let meta = fs::symlink_metadata(entry.path())?;
            if meta.is_dir() && !link_like(&meta) {
                backups.push(entry.path());
            }
        }
    }
    Ok(backups)
}

fn protect_tree(path: &Path) {
    let Ok(meta) = fs::symlink_metadata(path) else { return };
    if link_like(&meta) {
        return;
    }
    if meta.is_dir() {
        restrict_dir(path);
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            protect_tree(&entry.path());
        }
    } else if meta.is_file() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if meta.nlink() != 1 {
                return;
            }
        }
        restrict_file(path);
    }
}

/// Repair earlier releases' permissive permissions on known data. Executables (bin, backups) are deliberately not chmod'd.
pub fn protect_existing(paths: &Paths) {
    if !real_root(paths).unwrap_or(false) {
        return;
    }
    restrict_dir(&paths.root);
    for name in DIRS.iter().filter(|name| **name != "updates" && **name != "plugins").chain(FILES) {
        protect_tree(&paths.root.join(name));
    }
    protect_tree(&marker(paths));
}

/// Remove account fields older CustomProfile releases saved in its settings. Only this known file is touched.
pub fn scrub_legacy_profile_settings(paths: &Paths) -> io::Result<()> {
    if !real_root(paths)? || !real_directory(&paths.root.join("settings"))? {
        return Ok(());
    }
    let path = paths.settings("custom-profile");
    if !fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_file() && !link_like(&meta)) {
        return Ok(());
    }
    let Ok(bytes) = fs::read(&path) else { return Ok(()) };
    let Ok(Value::Object(mut settings)) = serde_json::from_slice::<Value>(crate::without_bom(&bytes)) else { return Ok(()) };
    let removed = settings.remove("email").is_some() | settings.remove("phone").is_some();
    if !removed {
        return Ok(());
    }
    let json = serde_json::to_vec_pretty(&Value::Object(settings)).map_err(io::Error::other)?;
    write_atomic(&path, &json)
}

/// Save the user's explicit purge choice for the launcher, which acts only after Discord is stopped.
pub fn request(paths: &Paths, purge: Purge) -> io::Result<()> {
    real_root(paths)?;
    let choice = match purge {
        Purge::Storage => "storage".into(),
        Purge::PluginStorage(id) if valid_plugin_id(&id) => format!("plugin-storage:{id}"),
        Purge::PluginStorage(_) => return Err(io::Error::other("invalid plugin id")),
        Purge::Logs => "logs".into(),
        Purge::LegacyBackups => "legacy-backups".into(),
        Purge::All => "all".into(),
    };
    write_atomic(&marker(paths), choice.as_bytes())
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() && !link_like(&meta) => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Erase known Endcord-owned data, never the root itself or arbitrary sibling files. Does not follow symlinks.
/// The caller must ensure Discord is not running. The app installation directory and ordinary user files remain.
pub fn purge_closed(paths: &Paths, purge: Purge) -> io::Result<()> {
    if !real_root(paths)? {
        return Ok(());
    }
    match purge {
        Purge::Storage => remove(&paths.root.join("storage"))?,
        Purge::PluginStorage(id) => {
            if !valid_plugin_id(&id) {
                return Err(io::Error::other("invalid plugin id"));
            }
            if real_directory(&paths.root.join("storage"))? {
                let file = paths.storage(&id);
                match fs::symlink_metadata(&file) {
                    Ok(meta) if meta.is_file() && !link_like(&meta) => fs::remove_file(file)?,
                    Ok(_) => return Err(io::Error::other("plugin storage is not a regular file")),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
            }
        }
        Purge::Logs => remove(&paths.logs())?,
        Purge::LegacyBackups => {
            for path in legacy_backups(paths)? {
                remove(&path)?;
            }
        }
        Purge::All => {
            for name in DIRS.iter().chain(FILES) {
                remove(&paths.root.join(name))?;
            }
            for path in legacy_backups(paths)? {
                remove(&path)?;
            }
        }
    }
    remove(&marker(paths))
}

/// Apply the queued choice, leaving the marker for retry if a real error occurs. Invalid marker contents never trigger a purge.
pub fn apply_pending(paths: &Paths) -> io::Result<()> {
    if !real_root(paths)? {
        return Ok(());
    }
    let marker = marker(paths);
    match fs::symlink_metadata(&marker) {
        Ok(meta) if meta.is_file() && !link_like(&meta) => {}
        Ok(_) => return Err(io::Error::other("invalid Endcord purge marker")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    }
    let mut choice = String::new();
    fs::File::open(&marker)?.take(81).read_to_string(&mut choice)?;
    let mode = match choice.as_str() {
        "storage" => Purge::Storage,
        "logs" => Purge::Logs,
        "legacy-backups" => Purge::LegacyBackups,
        "all" => Purge::All,
        choice => {
            let id = choice.strip_prefix("plugin-storage:").filter(|id| valid_plugin_id(id));
            Purge::PluginStorage(id.ok_or_else(|| io::Error::other("invalid Endcord purge choice"))?.into())
        }
    };
    purge_closed(paths, mode)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(name: &str) -> Paths {
        Paths::at(std::env::temp_dir().join(format!("endcord-data-{name}-{}", std::process::id())))
    }

    #[test]
    fn storage_and_all_purges_are_explicit_and_scoped() {
        let paths = root("purge");
        write_atomic(&paths.storage("a"), b"private").unwrap();
        write_atomic(&paths.settings("a"), b"setting").unwrap();
        write_atomic(&paths.root.join("bin/launcher"), b"binary").unwrap();
        write_atomic(&paths.root.join("unrelated.txt"), b"leave alone").unwrap();
        write_atomic(&paths.root.join("backup-bin.123/file"), b"old copy").unwrap();
        write_atomic(&paths.root.join("catalog/a.json"), b"receipt").unwrap();
        request(&paths, Purge::Storage).unwrap();
        assert!(paths.storage("a").exists(), "not while Discord runs");
        apply_pending(&paths).unwrap();
        assert!(!paths.storage("a").exists());
        assert!(paths.settings("a").exists());
        assert!(paths.root.join("backup-bin.123/file").exists());
        assert!(paths.root.join("catalog/a.json").exists(), "storage-only purge preserves catalog receipts");
        request(&paths, Purge::All).unwrap();
        apply_pending(&paths).unwrap();
        assert!(!paths.settings("a").exists());
        assert!(!paths.root.join("backup-bin.123").exists());
        assert!(!paths.root.join("catalog").exists());
        assert!(paths.root.join("bin/launcher").exists());
        assert!(paths.root.join("unrelated.txt").exists());
        assert!(!marker(&paths).exists());
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn individual_storage_sizes_and_deletion_leave_settings_and_other_plugins() {
        let paths = root("individual");
        write_atomic(&paths.storage("one"), b"private").unwrap();
        write_atomic(&paths.storage("two"), b"other").unwrap();
        write_atomic(&paths.settings("one"), b"setting").unwrap();
        write_atomic(&paths.root.join("storage/NOT-A-PLUGIN.json"), b"ignore").unwrap();
        let entries = stored_plugins(&paths).unwrap();
        assert_eq!(entries.iter().map(|entry| (entry.id.as_str(), entry.bytes)).collect::<Vec<_>>(), [("one", 7), ("two", 5)]);
        assert!(entries[0].modified_at.is_some());
        assert!(request(&paths, Purge::PluginStorage("../settings/one".into())).is_err());
        assert!(!marker(&paths).exists());
        request(&paths, Purge::PluginStorage("one".into())).unwrap();
        assert!(paths.storage("one").exists());
        apply_pending(&paths).unwrap();
        assert!(!paths.storage("one").exists());
        assert!(paths.storage("two").exists());
        assert!(paths.settings("one").exists());
        assert!(paths.root.join("storage/NOT-A-PLUGIN.json").exists());
        assert!(!marker(&paths).exists());

        write_atomic(&marker(&paths), b"plugin-storage:../settings/one").unwrap();
        assert!(apply_pending(&paths).is_err());
        assert!(paths.settings("one").exists());
        assert!(marker(&paths).exists());
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn logs_and_legacy_backups_have_independent_scopes() {
        let paths = root("legacy");
        for name in [
            "logs/endcord.log",
            "logs/endcord.log.1",
            "storage/one.json",
            "backup-bin.123/file",
            "backup-gui.456/file",
            "backup-bin.notes/file",
            "updates/previous/update.json",
            "preference-backups/file",
            "bin/launcher",
            "backup-gui.789",
        ] {
            write_atomic(&paths.root.join(name), b"keep or clear").unwrap();
        }
        request(&paths, Purge::Logs).unwrap();
        assert!(paths.log().exists());
        apply_pending(&paths).unwrap();
        assert!(!paths.logs().exists());
        assert!(paths.storage("one").exists());
        assert_eq!(legacy_backups(&paths).unwrap().len(), 2);

        request(&paths, Purge::LegacyBackups).unwrap();
        assert!(paths.root.join("backup-bin.123").exists());
        apply_pending(&paths).unwrap();
        assert!(!paths.root.join("backup-bin.123").exists());
        assert!(!paths.root.join("backup-gui.456").exists());
        for name in ["backup-bin.notes/file", "updates/previous/update.json", "preference-backups/file", "bin/launcher", "backup-gui.789"] {
            assert!(paths.root.join(name).exists(), "{name}");
        }
        _ = fs::remove_dir_all(&paths.root);
    }

    #[cfg(unix)]
    #[test]
    fn scoped_cleanup_refuses_linked_storage_and_skips_linked_backups() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let paths = root("scoped-link");
        let outside = root("scoped-target");
        write_atomic(&outside.storage("one"), b"outside").unwrap();
        write_atomic(&paths.settings("one"), b"local").unwrap();
        symlink(outside.root.join("storage"), paths.root.join("storage")).unwrap();
        symlink(&outside.root, paths.root.join("backup-bin.123")).unwrap();
        assert!(stored_plugins(&paths).is_err());
        request(&paths, Purge::PluginStorage("one".into())).unwrap();
        assert_eq!(fs::metadata(marker(&paths)).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(apply_pending(&paths).is_err());
        assert!(outside.storage("one").exists());
        fs::remove_file(paths.root.join("storage")).unwrap();
        fs::create_dir(paths.root.join("storage")).unwrap();
        symlink(outside.storage("one"), paths.storage("one")).unwrap();
        assert!(stored_plugins(&paths).unwrap().is_empty());
        assert!(apply_pending(&paths).is_err());
        assert!(outside.storage("one").exists());
        request(&paths, Purge::LegacyBackups).unwrap();
        apply_pending(&paths).unwrap();
        assert!(outside.root.exists());
        assert!(fs::symlink_metadata(paths.root.join("backup-bin.123")).is_ok());
        _ = fs::remove_dir_all(&paths.root);
        _ = fs::remove_dir_all(&outside.root);
    }

    #[test]
    fn legacy_custom_profile_account_fields_are_removed() {
        let paths = root("legacy-profile");
        write_atomic(&paths.settings("custom-profile"), br#"{"bio":"keep","email":"private","phone":"private"}"#).unwrap();
        scrub_legacy_profile_settings(&paths).unwrap();
        let saved: Value = serde_json::from_slice(&fs::read(paths.settings("custom-profile")).unwrap()).unwrap();
        assert_eq!(saved, serde_json::json!({"bio": "keep"}));
        _ = fs::remove_dir_all(&paths.root);
    }

    #[cfg(unix)]
    #[test]
    fn private_file_modes_and_symlink_safety() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let paths = root("mode");
        let outside = root("outside");
        write_atomic(&outside.root.join("keep"), b"other data").unwrap();
        fs::create_dir_all(&paths.root).unwrap();
        symlink(&outside.root, paths.root.join("storage")).unwrap();
        write_atomic(&paths.settings("test"), b"private").unwrap();
        assert_eq!(fs::metadata(paths.settings("test")).unwrap().permissions().mode() & 0o777, 0o600);
        fs::set_permissions(paths.settings("test"), fs::Permissions::from_mode(0o644)).unwrap();
        fs::set_permissions(outside.root.join("keep"), fs::Permissions::from_mode(0o644)).unwrap();
        fs::hard_link(outside.root.join("keep"), paths.settings("hardlink")).unwrap();
        protect_existing(&paths);
        assert_eq!(fs::metadata(outside.root.join("keep")).unwrap().permissions().mode() & 0o777, 0o644);
        assert_eq!(fs::metadata(paths.settings("test")).unwrap().permissions().mode() & 0o777, 0o600);
        purge_closed(&paths, Purge::All).unwrap();
        assert!(outside.root.join("keep").exists());
        let _ = fs::remove_dir_all(&paths.root);
        let _ = fs::remove_dir_all(&outside.root);
    }
}
