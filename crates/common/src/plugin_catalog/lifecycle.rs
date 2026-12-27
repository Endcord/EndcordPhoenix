use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{Entry, MAX_CONFIG, MAX_INDEX, MAX_SIGNATURE, catalog_id, invalid, read_bounded, verify};
use crate::{
    Config, Paths, sha256,
    tab::MAX_PLUGIN_FILE,
    update::{SIGNING_KEYS, Version},
    without_bom, write_atomic,
};

const MAX_RECEIPT: usize = 32 << 20;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SignedSource {
    index: String,
    signature: Vec<u8>,
    source: String,
}

impl SignedSource {
    fn entry(&self, id: &str, keys: &[&str]) -> io::Result<Entry> {
        let entry = verify(self.index.as_bytes(), &self.signature, keys)?
            .plugins
            .into_iter()
            .find(|entry| entry.id == id)
            .ok_or_else(|| invalid("plugin is not in the signed catalog"))?;
        if self.source.len() > MAX_PLUGIN_FILE
            || self.source.trim_start().starts_with('<')
            || !self.source.contains("definePlugin")
            || sha256::hex(self.source.as_bytes()) != entry.sha256
        {
            return Err(invalid("source is not the signed plugin file"));
        }
        Ok(entry)
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    current: SignedSource,
    previous: Option<SignedSource>,
}

fn no_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    !meta.file_type().is_symlink()
}

fn check_directory(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() && no_link(&meta) => Ok(()),
        Ok(_) => Err(invalid("catalog destination is not a regular directory")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn local_bytes(path: &Path, max: usize) -> io::Result<Option<Vec<u8>>> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if !meta.is_file() || !no_link(&meta) {
        return Err(invalid("linked or non-regular catalog destination"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return Err(invalid("linked catalog destination"));
        }
    }
    read_bounded(path, max).map(Some)
}

struct Files {
    config: PathBuf,
    receipt: PathBuf,
    source: PathBuf,
    root: PathBuf,
}

impl Files {
    fn new(paths: &Paths, id: &str) -> io::Result<Self> {
        if !catalog_id(id) {
            return Err(invalid("invalid or reserved catalog plugin id"));
        }
        let files = Self {
            config: paths.config(),
            receipt: paths.root.join("catalog").join(format!("{id}.json")),
            source: paths.plugins().join(format!("{id}.js")),
            root: paths.root.clone(),
        };
        files.check_directories()?;
        Ok(files)
    }

    fn check_directories(&self) -> io::Result<()> {
        check_directory(&self.root)?;
        check_directory(self.receipt.parent().unwrap())?;
        check_directory(self.source.parent().unwrap())
    }

    fn snapshot(&self) -> io::Result<Snapshot> {
        self.check_directories()?;
        Ok(Snapshot {
            config: local_bytes(&self.config, MAX_CONFIG)?,
            receipt: local_bytes(&self.receipt, MAX_RECEIPT)?,
            source: local_bytes(&self.source, MAX_PLUGIN_FILE)?,
        })
    }
}

#[derive(PartialEq, Eq)]
struct Snapshot {
    config: Option<Vec<u8>>,
    receipt: Option<Vec<u8>>,
    source: Option<Vec<u8>>,
}

impl Snapshot {
    fn receipt(&self, id: &str, keys: &[&str]) -> io::Result<Option<Receipt>> {
        match (&self.receipt, &self.source) {
            (None, None) => Ok(None),
            (Some(receipt), Some(source)) => {
                let receipt: Receipt = serde_json::from_slice(receipt).map_err(|_| invalid("invalid catalog receipt"))?;
                receipt.current.entry(id, keys)?;
                if receipt.current.source.as_bytes() != source {
                    return Err(invalid("installed source changed since its catalog receipt"));
                }
                if let Some(previous) = &receipt.previous {
                    previous.entry(id, keys)?;
                }
                Ok(Some(receipt))
            }
            _ => Err(invalid("plugin is not owned by the catalog or its receipt is incomplete")),
        }
    }

    fn disabled_config(&self, id: &str) -> io::Result<Vec<u8>> {
        let config: Config = match &self.config {
            Some(bytes) => serde_json::from_slice(without_bom(bytes)).map_err(|_| invalid("unreadable config; no plugin was changed"))?,
            None => Config::default(),
        };
        if config.plugin_links.contains_key(id)
            || (self.receipt.is_none()
                && (config.plugins.contains_key(id)
                    || config.plugin_approvals.contains_key(id)
                    || config.plugin_permission_approvals.contains_key(id)
                    || config.plugin_network_approvals.contains_key(id)))
        {
            return Err(invalid("plugin has existing non-catalog configuration"));
        }
        // Preserve fields this launcher may not know about.
        let mut json = match &self.config {
            Some(bytes) => serde_json::from_slice(without_bom(bytes)).map_err(|_| invalid("unreadable config"))?,
            None => serde_json::to_value(config).map_err(io::Error::other)?,
        };
        let object = json.as_object_mut().ok_or_else(|| invalid("invalid config"))?;
        object
            .entry("plugins")
            .or_insert_with(|| serde_json::json!({}))
            .as_object_mut()
            .ok_or_else(|| invalid("invalid plugin switches"))?
            .insert(id.into(), false.into());
        for field in ["plugin_approvals", "plugin_permission_approvals", "plugin_network_approvals"] {
            if let Some(value) = object.get_mut(field) {
                value.as_object_mut().ok_or_else(|| invalid("invalid plugin approvals"))?.remove(id);
            }
        }
        let bytes = serde_json::to_vec_pretty(&json).map_err(io::Error::other)?;
        if bytes.len() > MAX_CONFIG {
            return Err(invalid("config too large after disabling plugin"));
        }
        Ok(bytes)
    }
}

struct CatalogLock(PathBuf);

impl CatalogLock {
    fn acquire(files: &Files) -> io::Result<Self> {
        files.check_directories()?;
        fs::create_dir_all(&files.root)?;
        crate::restrict_dir(&files.root);
        files.check_directories()?;
        let dir = files.receipt.parent().unwrap();
        fs::create_dir_all(dir)?;
        crate::restrict_dir(dir);
        files.check_directories()?;
        let path = dir.join("change.lock");
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.open(&path).map_err(|error| {
            if error.kind() == io::ErrorKind::AlreadyExists { invalid("another catalog change is in progress or left a lock; review locally") } else { error }
        })?;
        Ok(Self(path))
    }
}

impl Drop for CatalogLock {
    fn drop(&mut self) {
        _ = fs::remove_file(&self.0);
    }
}

pub struct Plan {
    files: Files,
    before: Snapshot,
    config: Vec<u8>,
    after: Receipt,
    summary: Vec<String>,
}

impl Plan {
    fn new(files: Files, before: Snapshot, id: &str, after: Receipt, from: Option<Entry>, to: Entry) -> io::Result<Self> {
        let config = before.disabled_config(id)?;
        let mut summary = vec![format!("{}: {} -> {} ({})", id, from.as_ref().map_or("not installed", |entry| &entry.version), to.version, to.sha256)];
        if let Some(from) = &from {
            for (name, old, new) in [("permissions", &from.permissions, &to.permissions), ("network hosts", &from.network_hosts, &to.network_hosts)] {
                summary.push(format!("Signed {name} changes: +{}; -{}", super::difference(new, old).join(", "), super::difference(old, new).join(", ")));
            }
        }
        let approvals = match &before.config {
            Some(bytes) => serde_json::from_slice::<super::Approvals>(without_bom(bytes)).map_err(|_| invalid("invalid stored approvals"))?,
            None => super::Approvals::default(),
        };
        summary.push("Differences from recorded approvals:".into());
        summary.extend(super::lines(&super::Catalog { schema: 1, plugins: vec![to] }, &approvals)?);
        summary.push("Plugin will be disabled; source and permission approvals will be removed.".into());
        Ok(Self { files, before, config, after, summary })
    }

    pub fn preview(&self) -> &[String] {
        &self.summary
    }

    pub fn discord_paths(&self) -> io::Result<Vec<PathBuf>> {
        #[derive(Deserialize)]
        struct Build {
            path: String,
        }
        #[derive(Deserialize)]
        struct Status {
            discord: Build,
            pid: u32,
        }
        let mut paths = Vec::new();
        if let Some(bytes) = &self.before.config {
            let config: Config = serde_json::from_slice(without_bom(bytes)).map_err(|_| invalid("invalid config"))?;
            if let Some(path) = config.discord {
                paths.push(PathBuf::from(path));
            }
        }
        if let Some(bytes) = local_bytes(&self.files.root.join("status.json"), MAX_CONFIG)? {
            let status: Status =
                serde_json::from_slice(without_bom(&bytes)).map_err(|_| invalid("invalid Discord status; close Discord and review locally"))?;
            if status.pid != 0 && !status.discord.path.is_empty() {
                paths.push(PathBuf::from(status.discord.path));
            }
        }
        Ok(paths)
    }

    pub fn apply(self) -> io::Result<()> {
        self.apply_with(write_atomic)
    }

    fn apply_with(self, write_source: impl FnOnce(&Path, &[u8]) -> io::Result<()>) -> io::Result<()> {
        let receipt = serde_json::to_vec(&self.after).map_err(io::Error::other)?;
        if receipt.len() > MAX_RECEIPT {
            return Err(invalid("catalog receipt too large"));
        }
        let _lock = CatalogLock::acquire(&self.files)?;
        if self.files.snapshot()? != self.before {
            return Err(invalid("catalog destination changed; review again"));
        }
        // Disable first. Even if a later write fails, the new source cannot inherit an old approval.
        write_atomic(&self.files.config, &self.config)?;
        write_atomic(&self.files.receipt, &receipt)?;
        if let Err(error) = write_source(&self.files.source, self.after.current.source.as_bytes()) {
            // Restore the old receipt only if the failed write left the old source intact.
            if local_bytes(&self.files.source, MAX_PLUGIN_FILE).is_ok_and(|bytes| bytes == self.before.source) {
                let restored = match &self.before.receipt {
                    Some(bytes) => write_atomic(&self.files.receipt, bytes),
                    None => fs::remove_file(&self.files.receipt),
                };
                if restored.is_ok() {
                    return Err(error);
                }
            }
            return Err(invalid("source write failed and receipt could not be restored; plugin remains disabled, review locally"));
        }
        Ok(())
    }
}

fn install(paths: &Paths, id: &str, incoming: SignedSource, keys: &[&str]) -> io::Result<Plan> {
    let to = incoming.entry(id, keys)?;
    let files = Files::new(paths, id)?;
    let before = files.snapshot()?;
    let (from, previous) = match before.receipt(id, keys)? {
        Some(receipt) => {
            let old = receipt.current.entry(id, keys)?;
            if Version::parse(&to.version) <= Version::parse(&old.version) {
                return Err(invalid("catalog update must have a newer version; use rollback for the previous source"));
            }
            (Some(old), Some(receipt.current))
        }
        None => (None, None),
    };
    Plan::new(files, before, id, Receipt { current: incoming, previous }, from, to)
}

pub fn plan_install(paths: &Paths, index: &Path, signature: &Path, id: &str, source: &Path) -> io::Result<Plan> {
    let incoming = SignedSource {
        index: String::from_utf8(read_bounded(index, MAX_INDEX)?).map_err(|_| invalid("index is not UTF-8"))?,
        signature: read_bounded(signature, MAX_SIGNATURE)?,
        source: String::from_utf8(read_bounded(source, MAX_PLUGIN_FILE)?).map_err(|_| invalid("source is not UTF-8"))?,
    };
    install(paths, id, incoming, SIGNING_KEYS)
}

fn rollback(paths: &Paths, id: &str, keys: &[&str]) -> io::Result<Plan> {
    let files = Files::new(paths, id)?;
    let before = files.snapshot()?;
    let receipt = before.receipt(id, keys)?.ok_or_else(|| invalid("no catalog installation"))?;
    let current = receipt.current.entry(id, keys)?;
    let previous = receipt.previous.ok_or_else(|| invalid("no previous catalog source"))?;
    let to = previous.entry(id, keys)?;
    Plan::new(files, before, id, Receipt { current: previous, previous: Some(receipt.current) }, Some(current), to)
}

pub fn plan_rollback(paths: &Paths, id: &str) -> io::Result<Plan> {
    rollback(paths, id, SIGNING_KEYS)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "04bf5c3c19c60b643c3760a4b90b5382ced01acff10904aff48b0c779f9f6b5c4ebb045fcef721cad54a2a50303a5f93a31b7586863fde505fd73198ffa4e8d0b6";
    const SOURCE_1: &str = r#"export default definePlugin({name: "fixture 1"});"#;
    const INDEX_1: &str = r#"{"schema":1,"plugins":[{"id":"catalog-fixture","version":"1.0.0","sha256":"344dd43b4f99f42319c73e1592d82270637e0e7b49ac3e6dd20216e91cd5ef81","permissions":[],"networkHosts":[]}]}"#;
    const SIG_1: &str =
        "3045022051173f5996d0e9636b3a1c0f8003eaca7d10e4faeadf32aa3c9fcd5ee7f96c050221008f706d90497db55e65e9f8c3d89eb18b03f9221ff5badf957661415da924e846";
    const SOURCE_2: &str = r#"export default definePlugin({name: "fixture 2"});"#;
    const INDEX_2: &str = r#"{"schema":1,"plugins":[{"id":"catalog-fixture","version":"2.0.0","sha256":"89d5578c4761ab5ec7d22a9489a794b7aa77f9386729260c64be88e4453a684d","permissions":["net"],"networkHosts":["api.example.com"]}]}"#;
    const SIG_2: &str =
        "3045022100c4602854762e60ddd2265074b7f553412eacd50f97298c7181fada80c1a5430c02205951a86a6018f5548ce9f9d41dface8854e4a9a7ca047c97108538feb0b07d28";

    const ID: &str = "catalog-fixture";

    fn fixture(version: u8) -> SignedSource {
        let (index, signature, source) = if version == 1 { (INDEX_1, SIG_1, SOURCE_1) } else { (INDEX_2, SIG_2, SOURCE_2) };
        SignedSource {
            index: index.into(),
            signature: (0..signature.len()).step_by(2).map(|i| u8::from_str_radix(&signature[i..i + 2], 16).unwrap()).collect(),
            source: source.into(),
        }
    }

    struct Scratch(Paths);
    impl Scratch {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!("catalog-{name}-{}", std::process::id()));
            fs::create_dir(&root).unwrap();
            Self(Paths::at(root))
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0.root).unwrap();
        }
    }

    fn assert_disabled(paths: &Paths, source: &str) {
        let config = Config::load(paths);
        assert!(!config.enabled(ID));
        assert!(!config.plugin_approvals.contains_key(ID));
        assert!(!config.plugin_permission_approvals.contains_key(ID));
        assert!(!config.plugin_network_approvals.contains_key(ID));
        assert_eq!(fs::read_to_string(paths.plugins().join(format!("{ID}.js"))).unwrap(), source);
    }

    #[test]
    fn install_update_rollback_require_exact_bytes_and_revoke_approvals() {
        let scratch = Scratch::new("lifecycle");
        let paths = &scratch.0;
        let plan = install(paths, ID, fixture(1), &[KEY]).unwrap();
        assert!(!paths.config().exists());
        assert!(!paths.plugins().exists());
        plan.apply().unwrap();
        assert_disabled(paths, SOURCE_1);
        assert!(rollback(paths, ID, &[KEY]).is_err());
        assert!(install(paths, ID, fixture(1), &[KEY]).is_err());
        let mut config = Config::load(paths);
        config.plugins.insert(ID.into(), true);
        config.plugin_approvals.insert(ID.into(), sha256::hex(SOURCE_1.as_bytes()));
        config.plugin_permission_approvals.insert(ID.into(), vec!["net".into()]);
        config.plugin_network_approvals.insert(ID.into(), vec!["api.example.com".into()]);
        config.save(paths).unwrap();
        let plan = install(paths, ID, fixture(2), &[KEY]).unwrap();
        assert!(plan.preview().join("\n").contains("api.example.com"));
        plan.apply().unwrap();
        assert_disabled(paths, SOURCE_2);
        assert!(install(paths, ID, fixture(1), &[KEY]).is_err());
        rollback(paths, ID, &[KEY]).unwrap().apply().unwrap();
        assert_disabled(paths, SOURCE_1);
        rollback(paths, ID, &[KEY]).unwrap().apply().unwrap();
        assert_disabled(paths, SOURCE_2);
    }

    #[test]
    fn refuses_tampering_manual_sources_and_changes_after_review() {
        let scratch = Scratch::new("rejected");
        let paths = &scratch.0;
        let mut bad = fixture(1);
        bad.source.push(' ');
        assert!(install(paths, ID, bad, &[KEY]).is_err());
        assert!(install(paths, ID, fixture(1), SIGNING_KEYS).is_err());
        let plan = install(paths, ID, fixture(1), &[KEY]).unwrap();
        fs::create_dir(paths.plugins()).unwrap();
        let destination = paths.plugins().join(format!("{ID}.js"));
        fs::write(&destination, SOURCE_1).unwrap();
        assert!(plan.apply().is_err());
        assert!(install(paths, ID, fixture(1), &[KEY]).is_err());
        assert!(!paths.config().exists());
        fs::remove_file(&destination).unwrap();
        install(paths, ID, fixture(1), &[KEY]).unwrap().apply().unwrap();
        fs::write(&destination, SOURCE_2).unwrap();
        assert!(install(paths, ID, fixture(2), &[KEY]).is_err());
        fs::write(&destination, SOURCE_1).unwrap();
        fs::write(paths.root.join("catalog").join(format!("{ID}.json")), b"{}").unwrap();
        assert!(install(paths, ID, fixture(2), &[KEY]).is_err());
    }

    #[test]
    fn invalid_config_and_catalog_lock_fail_closed() {
        let scratch = Scratch::new("config");
        let paths = &scratch.0;
        fs::write(paths.config(), b"invalid").unwrap();
        assert!(install(paths, ID, fixture(1), &[KEY]).is_err());
        assert_eq!(fs::read(paths.config()).unwrap(), b"invalid");
        fs::remove_file(paths.config()).unwrap();
        let plan = install(paths, ID, fixture(1), &[KEY]).unwrap();
        fs::create_dir(paths.root.join("catalog")).unwrap();
        fs::write(paths.root.join("catalog/change.lock"), b"").unwrap();
        assert!(plan.apply().is_err());
        assert!(!paths.config().exists());
        assert!(!paths.plugins().exists());
    }

    #[test]
    fn source_write_failure_restores_receipt_but_not_approvals() {
        let scratch = Scratch::new("write-error");
        let paths = &scratch.0;
        install(paths, ID, fixture(1), &[KEY]).unwrap().apply().unwrap();
        let receipt = paths.root.join("catalog").join(format!("{ID}.json"));
        let before = fs::read(&receipt).unwrap();
        let mut config = Config::load(paths);
        config.plugins.insert(ID.into(), true);
        config.plugin_approvals.insert(ID.into(), sha256::hex(SOURCE_1.as_bytes()));
        config.save(paths).unwrap();
        let plan = install(paths, ID, fixture(2), &[KEY]).unwrap();
        assert!(plan.apply_with(|_, _| Err(io::Error::other("simulated write error"))).is_err());
        assert_eq!(fs::read(&receipt).unwrap(), before);
        assert_disabled(paths, SOURCE_1);
        install(paths, ID, fixture(2), &[KEY]).unwrap().apply().unwrap();
        assert_disabled(paths, SOURCE_2);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_linked_destinations() {
        use std::os::unix::fs::symlink;
        let scratch = Scratch::new("links");
        let paths = &scratch.0;
        let victim = paths.root.join("victim");
        fs::create_dir(&victim).unwrap();
        symlink(&victim, paths.plugins()).unwrap();
        assert!(install(paths, ID, fixture(1), &[KEY]).is_err());
        assert_eq!(fs::read_dir(victim).unwrap().count(), 0);
    }
}
