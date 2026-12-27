//! Owner-only files and an explicit, restart-time data purge. No arbitrary paths are accepted from the UI.
//! Plugin storage is cached in the running engine: clearing it while plugins are alive would let them write it back.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::{Paths, restrict_dir, restrict_file, write_atomic};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purge {
    Storage,
    All,
}

const DIRS: &[&str] = &["settings", "storage", "snapshots", "preference-backups", "logs", "cache", "plugins", "updates"];
const FILES: &[&str] = &["config.json", "config.json.unreadable", "status.json", "crash.json", "guard.json", "starting.json", "last-good.json"];

fn backup_name(name: &str) -> bool {
    name.starts_with("backup-bin.") || name.starts_with("backup-gui.")
}

fn marker(paths: &Paths) -> PathBuf {
    paths.root.join("purge-data.pending")
}

fn real_root(paths: &Paths) -> io::Result<bool> {
    match fs::symlink_metadata(&paths.root) {
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => Ok(true),
        Ok(_) => Err(io::Error::other("Endcord data root is not a real directory")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn protect_tree(path: &Path) {
    let Ok(meta) = fs::symlink_metadata(path) else { return };
    if meta.file_type().is_symlink() {
        return;
    }
    if meta.is_dir() {
        restrict_dir(path);
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            protect_tree(&entry.path());
        }
    } else if meta.is_file() {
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
    let path = paths.settings("custom-profile");
    if !fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_file() && !meta.file_type().is_symlink()) {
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
    write_atomic(
        &marker(paths),
        match purge {
            Purge::Storage => b"storage",
            Purge::All => b"all",
        },
    )
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => fs::remove_dir_all(path),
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
    remove(&paths.root.join("storage"))?;
    if purge == Purge::All {
        for name in DIRS.iter().chain(FILES) {
            remove(&paths.root.join(name))?;
        }
        for entry in fs::read_dir(&paths.root)? {
            let entry = entry?;
            if entry.file_name().to_str().is_some_and(backup_name) {
                remove(&entry.path())?;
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
        Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() => {}
        Ok(_) => return Err(io::Error::other("invalid Endcord purge marker")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    }
    let mode = match fs::read(&marker)?.as_slice() {
        b"storage" => Purge::Storage,
        b"all" => Purge::All,
        _ => return Err(io::Error::other("invalid Endcord purge choice")),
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
        request(&paths, Purge::Storage).unwrap();
        assert!(paths.storage("a").exists(), "not while Discord runs");
        apply_pending(&paths).unwrap();
        assert!(!paths.storage("a").exists());
        assert!(paths.settings("a").exists());
        assert!(paths.root.join("backup-bin.123/file").exists());
        request(&paths, Purge::All).unwrap();
        apply_pending(&paths).unwrap();
        assert!(!paths.settings("a").exists());
        assert!(!paths.root.join("backup-bin.123").exists());
        assert!(paths.root.join("bin/launcher").exists());
        assert!(paths.root.join("unrelated.txt").exists());
        assert!(!marker(&paths).exists());
        _ = fs::remove_dir_all(&paths.root);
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
        protect_existing(&paths);
        assert_eq!(fs::metadata(paths.settings("test")).unwrap().permissions().mode() & 0o777, 0o600);
        purge_closed(&paths, Purge::All).unwrap();
        assert!(outside.root.join("keep").exists());
        let _ = fs::remove_dir_all(&paths.root);
        let _ = fs::remove_dir_all(&outside.root);
    }
}
