//! Explicit local portability for built-in preferences. No plugin code, storage, identities, or capabilities travel.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{BUILTIN, Paths, SettingsLocation, without_bom, write_atomic};

const FORMAT: &str = "endcord-preferences";
const VERSION: u32 = 1;
const MAX_BACKUP: usize = 64 * 1024;
const MAX_LOCAL: usize = 8 * 1024 * 1024;

type Settings = BTreeMap<String, BTreeMap<String, Value>>;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Backup {
    format: String,
    version: u32,
    // Null means the key was not present (so restoring it resets only this known preference).
    plugins: BTreeMap<String, Option<bool>>,
    // Omitted means leave the destination alone. Null means the source used the default position.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "deserialize_location_preference")]
    settings_location: Option<Option<SettingsLocation>>,
    settings: Settings,
}

fn deserialize_location_preference<'de, D>(deserializer: D) -> Result<Option<Option<SettingsLocation>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Option::<SettingsLocation>::deserialize(deserializer).map(Some)
}

impl Default for Backup {
    fn default() -> Self {
        Self { format: FORMAT.into(), version: VERSION, plugins: BTreeMap::new(), settings_location: None, settings: BTreeMap::new() }
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Flag,
    Integer(u64),
    Choice(&'static [&'static str]),
}

impl Kind {
    fn allows(self, value: &Value) -> bool {
        value.is_null()
            || match self {
                Self::Flag => value.is_boolean(),
                Self::Integer(max) => value.as_u64().is_some_and(|number| number <= max),
                Self::Choice(choices) => value.as_str().is_some_and(|value| choices.contains(&value)),
            }
    }
}

// Deliberate list, not a heuristic over setting names or plugin-provided type metadata. No free-form text,
// IDs, URLs, credentials, data-retention controls, network consent, or private profile settings.
const SAFE: &[(&str, &[(&str, Kind)])] = &[
    ("oneko", &[("cat", Kind::Flag), ("puppy", Kind::Flag), ("panda", Kind::Flag)]),
    (
        "polish-wording",
        &[
            ("quickDisable", Kind::Flag),
            ("fixApostrophes", Kind::Flag),
            ("expandContractions", Kind::Flag),
            ("fixCapitalization", Kind::Flag),
            ("fixPunctuation", Kind::Flag),
            ("fixPunctuationFrequency", Kind::Integer(100)),
        ],
    ),
    (
        "show-me-your-name",
        &[
            ("mode", Kind::Choice(&["user-nick", "nick-user", "user"])),
            ("friendNicknames", Kind::Choice(&["dms", "always", "fallback"])),
            ("displayNames", Kind::Flag),
            ("inReplies", Kind::Flag),
        ],
    ),
    ("clear-urls", &[("cleanReceived", Kind::Flag), ("cleanEmbeds", Kind::Flag)]),
    ("silent-typing", &[("isEnabled", Kind::Flag)]),
];

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn builtin(id: &str) -> bool {
    BUILTIN.iter().any(|plugin| plugin.id == id)
}

fn setting_kind(id: &str, key: &str) -> Option<Kind> {
    SAFE.iter().find(|(plugin, _)| *plugin == id)?.1.iter().find(|(name, _)| *name == key).map(|(_, kind)| *kind)
}

impl Backup {
    fn validate(&self) -> io::Result<()> {
        if self.format != FORMAT || self.version != VERSION {
            return Err(invalid("unsupported preference backup format/version"));
        }
        if self.plugins.keys().any(|id| !builtin(id)) {
            return Err(invalid("backup contains an unsupported plugin switch"));
        }
        for (id, settings) in &self.settings {
            if settings.is_empty() || settings.iter().any(|(key, value)| !setting_kind(id, key).is_some_and(|kind| kind.allows(value))) {
                return Err(invalid("backup contains an unsupported plugin preference"));
            }
        }
        Ok(())
    }
}

fn regular_bytes(path: &Path, max: usize) -> io::Result<Option<Vec<u8>>> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > max as u64 {
        return Err(invalid("expected a regular, bounded JSON file"));
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?.take(max as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > max {
        return Err(invalid("JSON file is too large"));
    }
    Ok(Some(bytes))
}

fn check_directory(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => Ok(()),
        Ok(_) => Err(invalid("preference directory must not be a symlink")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Backup commands can look at the pre-rename data directory without migrating it during a preview.
pub fn discover() -> Paths {
    Paths::at(std::env::var_os(crate::HOME_VARIABLE).map(PathBuf::from).unwrap_or_else(|| {
        let appdata = crate::data_folder(std::env::consts::OS, |name| std::env::var_os(name).map(PathBuf::from));
        let current = appdata.join(crate::HOME_FOLDER);
        let old = appdata.join(crate::OLD_HOME_FOLDER);
        if !current.exists() && old.is_dir() { old } else { current }
    }))
}

fn check_home(paths: &Paths) -> io::Result<()> {
    check_directory(&paths.root)?;
    check_directory(&paths.root.join("settings"))
}

fn object(bytes: Option<&[u8]>) -> io::Result<Map<String, Value>> {
    match bytes {
        None => Ok(Map::new()),
        Some(bytes) => serde_json::from_slice::<Map<String, Value>>(without_bom(bytes))
            .map_err(|_| invalid("local preferences are unreadable; repair them before importing or exporting")),
    }
}

fn read_object(path: &Path) -> io::Result<Map<String, Value>> {
    object(regular_bytes(path, MAX_LOCAL)?.as_deref())
}

fn plugin_switches(config: &Map<String, Value>) -> io::Result<Map<String, Value>> {
    match config.get("plugins") {
        None => Ok(Map::new()),
        Some(Value::Object(plugins)) => Ok(plugins.clone()),
        _ => Err(invalid("local plugin switches are unreadable")),
    }
}

fn location(config: &Map<String, Value>) -> io::Result<Option<SettingsLocation>> {
    config.get("settings_location").map(|value| serde_json::from_value(value.clone()).map_err(|_| invalid("local settings position is invalid"))).transpose()
}

fn known_value(settings: &Map<String, Value>, key: &str, kind: Kind) -> io::Result<Value> {
    let value = settings.get(key).cloned().unwrap_or(Value::Null);
    if kind.allows(&value) { Ok(value) } else { Err(invalid("local portable preference has an invalid value")) }
}

/// The export is never written through write_atomic: the user may choose an arbitrary existing output directory,
/// whose permissions must not be changed. Existing files are not overwritten.
fn write_new(path: &Path, backup: &Backup) -> io::Result<()> {
    backup.validate()?;
    let bytes = serde_json::to_vec_pretty(backup).map_err(io::Error::other)?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    if let Err(error) = file.write_all(&bytes).and_then(|()| file.sync_all()) {
        drop(file);
        _ = fs::remove_file(path);
        return Err(error);
    }
    Ok(())
}

pub fn export(paths: &Paths, destination: &Path) -> io::Result<()> {
    check_home(paths)?;
    let config = read_object(&paths.config())?;
    let plugins = plugin_switches(&config)?;
    let mut backup = Backup { settings_location: Some(location(&config)?), ..Backup::default() };
    for plugin in BUILTIN {
        if let Some(value) = plugins.get(plugin.id) {
            // Skip corrupt values rather than accidentally serializing them or resetting them on import.
            if let Some(on) = value.as_bool() {
                backup.plugins.insert(plugin.id.into(), Some(on));
            }
        } else {
            backup.plugins.insert(plugin.id.into(), None);
        }
    }
    for (id, allowed) in SAFE {
        let local = read_object(&paths.settings(id))?;
        let settings =
            allowed.iter().filter_map(|(key, kind)| known_value(&local, key, *kind).ok().map(|value| ((*key).into(), value))).collect::<BTreeMap<_, _>>();
        if !settings.is_empty() {
            backup.settings.insert((*id).into(), settings);
        }
    }
    write_new(destination, &backup)
}

pub fn read(path: &Path) -> io::Result<Backup> {
    let bytes = regular_bytes(path, MAX_BACKUP)?.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "backup file not found"))?;
    let backup: Backup = serde_json::from_slice(without_bom(&bytes)).map_err(|_| invalid("invalid portable preference backup"))?;
    backup.validate()?;
    Ok(backup)
}

struct Change {
    path: PathBuf,
    before: Option<Vec<u8>>,
    after: Vec<u8>,
}

pub struct Plan {
    changes: Vec<Change>,
    rollback: Backup,
    summary: Vec<String>,
}

impl Plan {
    pub fn preview(&self) -> &[String] {
        &self.summary
    }
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }
}

fn set_nullable(map: &mut Map<String, Value>, key: &str, value: &Value) {
    if value.is_null() {
        map.remove(key);
    } else {
        map.insert(key.into(), value.clone());
    }
}

fn shown(value: &Value) -> String {
    if value.is_null() { "default".into() } else { value.to_string() }
}

fn changed_file(path: PathBuf, before: Option<Vec<u8>>, original: &Map<String, Value>, new: Map<String, Value>) -> io::Result<Option<Change>> {
    if *original == new {
        return Ok(None);
    }
    Ok(Some(Change { path, before, after: serde_json::to_vec_pretty(&new).map_err(io::Error::other)? }))
}

/// Compute an exact, bounded change plan without writing anything. Reject invalid current values before
/// any write, because a rollback could not faithfully represent them in the portable format.
pub fn plan(paths: &Paths, backup: &Backup) -> io::Result<Plan> {
    backup.validate()?;
    check_home(paths)?;
    let mut plan = Plan { changes: Vec::new(), rollback: Backup::default(), summary: Vec::new() };
    let path = paths.config();
    let bytes = regular_bytes(&path, MAX_LOCAL)?;
    let original = object(bytes.as_deref())?;
    let mut config = original.clone();
    let mut plugins = plugin_switches(&config)?;
    for (id, wanted) in &backup.plugins {
        let before = plugins.get(id).map(|value| value.as_bool().ok_or_else(|| invalid("local portable plugin switch is invalid"))).transpose()?;
        if before == *wanted {
            continue;
        }
        plan.rollback.plugins.insert(id.clone(), before);
        let value = wanted.map(Value::Bool).unwrap_or(Value::Null);
        set_nullable(&mut plugins, id, &value);
        plan.summary.push(format!("plugin {id}: {} -> {}", shown(&before.map(Value::Bool).unwrap_or(Value::Null)), shown(&value)));
    }
    if config.contains_key("plugins") || !plugins.is_empty() {
        config.insert("plugins".into(), Value::Object(plugins));
    }
    if let Some(wanted) = backup.settings_location {
        let prior = location(&config)?;
        let wanted_value = wanted.unwrap_or_default();
        let differs = match wanted {
            None => config.contains_key("settings_location"),
            Some(_) => prior != Some(wanted_value),
        };
        if differs {
            plan.rollback.settings_location = Some(prior);
            if wanted.is_none() {
                config.remove("settings_location");
            } else {
                config.insert("settings_location".into(), serde_json::to_value(wanted_value).map_err(io::Error::other)?);
            }
            plan.summary.push(format!(
                "Settings sidebar position: {} -> {}",
                prior.unwrap_or_default().label(),
                if wanted.is_none() { SettingsLocation::default().label() } else { wanted_value.label() }
            ));
        }
    }
    if let Some(change) = changed_file(path, bytes, &original, config)? {
        plan.changes.push(change);
    }
    for (id, settings) in &backup.settings {
        let path = paths.settings(id);
        let bytes = regular_bytes(&path, MAX_LOCAL)?;
        let original = object(bytes.as_deref())?;
        let mut local = original.clone();
        for (key, wanted) in settings {
            let kind = setting_kind(id, key).ok_or_else(|| invalid("unsupported portable preference"))?;
            let before = known_value(&local, key, kind)?;
            if before == *wanted {
                continue;
            }
            plan.rollback.settings.entry(id.clone()).or_default().insert(key.clone(), before.clone());
            set_nullable(&mut local, key, wanted);
            plan.summary.push(format!("{id}.{key}: {} -> {}", shown(&before), shown(wanted)));
        }
        if let Some(change) = changed_file(path, bytes, &original, local)? {
            plan.changes.push(change);
        }
    }
    Ok(plan)
}

/// Apply the same plan the caller displayed and confirmed. The portable undo file is saved before any live
/// preference writes. Check the inputs still match the preview, and roll back completed writes on failure.
pub fn apply(paths: &Paths, plan: &Plan) -> io::Result<Option<PathBuf>> {
    if plan.is_empty() {
        return Ok(None);
    }
    check_home(paths)?;
    for change in &plan.changes {
        if regular_bytes(&change.path, MAX_LOCAL)? != change.before {
            return Err(io::Error::other("preferences changed since the preview; review again"));
        }
    }
    let folder = paths.root.join("preference-backups");
    check_directory(&folder)?;
    fs::create_dir_all(&folder)?;
    crate::restrict_dir(&folder);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_millis());
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let rollback = folder.join(format!("before-import-{now}-{}-{next}.json", std::process::id()));
    write_new(&rollback, &plan.rollback)?;
    for (index, change) in plan.changes.iter().enumerate() {
        if let Err(error) = write_atomic(&change.path, &change.after) {
            let mut rollback_failed = false;
            for previous in plan.changes[..index].iter().rev() {
                let result = match &previous.before {
                    Some(bytes) => write_atomic(&previous.path, bytes),
                    None => fs::remove_file(&previous.path),
                };
                rollback_failed |= result.is_err();
            }
            return Err(io::Error::other(format!(
                "import failed ({error}); {}. Undo file: {}",
                if rollback_failed { "automatic rollback incomplete" } else { "previous writes rolled back" },
                rollback.display()
            )));
        }
    }
    Ok(Some(rollback))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(name: &str) -> Paths {
        let paths = Paths::at(std::env::temp_dir().join(format!("endcord-portable-{name}-{}", std::process::id())));
        _ = fs::remove_dir_all(&paths.root);
        paths
    }

    #[test]
    fn exports_only_known_data_and_import_preserves_other_local_preferences() {
        let source = root("source");
        let target = root("target");
        write_atomic(&source.config(), br#"{"plugins":{"oneko":true,"private-plugin":true},"settings_location":"top","plugin_links":{"private-plugin":"https://example.test?token=SECRET"},"plugin_approvals":{"private-plugin":"SECRET"},"offline_mode":true}"#).unwrap();
        write_atomic(&source.settings("oneko"), br#"{"panda":false,"private":"SECRET","cat":"SECRET"}"#).unwrap();
        write_atomic(&source.settings("custom-profile"), br#"{"email":"SECRET","id":"123456789012345678"}"#).unwrap();
        write_atomic(&source.storage("oneko"), b"SECRET").unwrap();
        let file = source.root.join("portable.json");
        export(&source, &file).unwrap();
        let exported = fs::read_to_string(&file).unwrap();
        for forbidden in ["SECRET", "private-plugin", "plugin_links", "plugin_approvals", "123456789012345678", "offline_mode"] {
            assert!(!exported.contains(forbidden));
        }
        assert!(export(&source, &file).is_err(), "never overwrite a backup");
        assert_eq!(read(&file).unwrap().settings["oneko"]["panda"], Value::Bool(false));
        write_atomic(
            &target.config(),
            br#"{"plugins":{"oneko":false,"private-plugin":true},"plugin_links":{"private-plugin":"local-link"},"offline_mode":true}"#,
        )
        .unwrap();
        write_atomic(&target.settings("oneko"), br#"{"panda":true,"cat":true,"private":"local-secret"}"#).unwrap();
        let changes = plan(&target, &read(&file).unwrap()).unwrap();
        assert!(!changes.preview().join("\n").contains("local-secret"));
        assert_eq!(read_object(&target.settings("oneko")).unwrap()["panda"], true, "preview is read-only");
        let undo = apply(&target, &changes).unwrap().unwrap();
        assert_eq!(read_object(&target.settings("oneko")).unwrap()["panda"], false);
        assert_eq!(read_object(&target.settings("oneko")).unwrap()["private"], "local-secret");
        assert_eq!(read_object(&target.settings("oneko")).unwrap()["cat"], true, "malformed export source omitted");
        let config = read_object(&target.config()).unwrap();
        assert_eq!(config["plugins"]["private-plugin"], true);
        assert_eq!(config["plugin_links"]["private-plugin"], "local-link");
        assert_eq!(config["offline_mode"], true);
        let undone = plan(&target, &read(&undo).unwrap()).unwrap();
        apply(&target, &undone).unwrap();
        assert_eq!(read_object(&target.settings("oneko")).unwrap()["panda"], true);
        _ = fs::remove_dir_all(source.root);
        _ = fs::remove_dir_all(target.root);
    }

    #[test]
    fn rejects_unknown_keys_and_values_and_stale_preview() {
        let paths = root("validate");
        let mut backup = Backup::default();
        backup.plugins.insert("third-party".into(), Some(true));
        assert!(backup.validate().is_err());
        backup.plugins.clear();
        backup.settings.entry("oneko".into()).or_default().insert("panda".into(), Value::String("private".into()));
        assert!(backup.validate().is_err());
        backup.settings.clear();
        backup.plugins.insert("oneko".into(), Some(true));
        let changes = plan(&paths, &backup).unwrap();
        write_atomic(&paths.config(), br#"{"plugins":{"oneko":false}}"#).unwrap();
        assert!(apply(&paths, &changes).is_err());
        assert_eq!(read_object(&paths.config()).unwrap()["plugins"]["oneko"], false);
        backup.version += 1;
        assert!(backup.validate().is_err());
        _ = fs::remove_dir_all(paths.root);
    }

    #[test]
    fn default_sidebar_position_is_exported_and_restores_the_default() {
        let source = root("default-location-source");
        let target = root("default-location-target");
        write_atomic(&source.config(), br#"{"plugins":{"oneko":true}}"#).unwrap();
        let file = source.root.join("portable.json");
        export(&source, &file).unwrap();
        assert_eq!(read(&file).unwrap().settings_location, Some(None));
        write_atomic(&target.config(), br#"{"plugins":{"oneko":true},"settings_location":"top"}"#).unwrap();
        let changes = plan(&target, &read(&file).unwrap()).unwrap();
        assert!(changes.preview().iter().any(|line| line.contains("sidebar position")));
        let undo = apply(&target, &changes).unwrap().unwrap();
        assert!(!read_object(&target.config()).unwrap().contains_key("settings_location"));
        let undone = plan(&target, &read(&undo).unwrap()).unwrap();
        apply(&target, &undone).unwrap();
        assert_eq!(read_object(&target.config()).unwrap()["settings_location"], "top");
        _ = fs::remove_dir_all(source.root);
        _ = fs::remove_dir_all(target.root);
    }

    #[cfg(unix)]
    #[test]
    fn mode_and_symlink_boundaries() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let paths = root("mode");
        let exported = root("export-folder");
        fs::create_dir_all(&exported.root).unwrap();
        fs::set_permissions(&exported.root, fs::Permissions::from_mode(0o755)).unwrap();
        let output = exported.root.join("portable.json");
        export(&paths, &output).unwrap();
        assert_eq!(fs::metadata(&output).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::metadata(&exported.root).unwrap().permissions().mode() & 0o777, 0o755);
        fs::create_dir_all(&paths.root).unwrap();
        symlink(&exported.root, paths.root.join("settings")).unwrap();
        let file = exported.root.join("not-through-symlink.json");
        assert!(export(&paths, &file).is_err());
        assert!(plan(&paths, &read(&output).unwrap()).is_err());
        assert!(!file.exists());
        _ = fs::remove_dir_all(paths.root);
        _ = fs::remove_dir_all(exported.root);
    }
}
