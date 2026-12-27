//! Experimental protected plugin files. No runtime or launcher call site uses this module yet.

mod provider;

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};
use zeroize::Zeroizing;

use crate::Paths;

pub const MARKER_NAME: &str = "protected-data.marker";
pub const KEY_FILE_NAME: &str = "protected-data.key";
pub const LOCK_FILE_NAME: &str = "protected-data.lock";
const MARKER: &[u8] = b"ENDCORD-MODE\x01";
const REFERENCE: &[u8] = b"ENDCORD-KEY\x01";
const ENVELOPE: &[u8] = b"ENDCORD-DATA\x01";
const LIMIT: usize = 16 << 20;
const NONCE_BYTES: usize = 24;
const TAG_BYTES: usize = 16;
const ENVELOPE_LIMIT: usize = LIMIT + ENVELOPE.len() + NONCE_BYTES + TAG_BYTES;
const REFERENCE_LIMIT: usize = 16 << 10;
const MAX_FILES: usize = 8192;

type Key = Zeroizing<[u8; 32]>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    Settings,
    Storage,
}

impl Area {
    fn folder(self) -> &'static str {
        match self {
            Self::Settings => "settings",
            Self::Storage => "storage",
        }
    }

    fn path(self, paths: &Paths, id: &str) -> PathBuf {
        match self {
            Self::Settings => paths.settings(id),
            Self::Storage => paths.storage(id),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Plain,
    Migrating,
    Encrypted,
}

struct State {
    mode: Mode,
    installation: Option<[u8; 16]>,
    reference: Option<Vec<u8>>,
}

fn unavailable() -> io::Error {
    io::Error::other("Protected plugin data is locked or unavailable")
}

fn invalid() -> io::Error {
    io::Error::other("Invalid protected plugin data")
}

fn random<const N: usize>() -> io::Result<Zeroizing<[u8; N]>> {
    let mut bytes = Zeroizing::new([0; N]);
    getrandom::fill(bytes.as_mut()).map_err(|_| unavailable())?;
    Ok(bytes)
}

fn check_file(meta: &fs::Metadata) -> io::Result<()> {
    if !meta.is_file() {
        return Err(invalid());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return Err(invalid());
        }
    }
    check_reparse(meta)
}

fn check_reparse(meta: &fs::Metadata) -> io::Result<()> {
    if meta.file_type().is_symlink() {
        return Err(invalid());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(invalid());
        }
    }
    Ok(())
}

fn directory(path: &Path, create: bool) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            check_reparse(&meta)?;
            if !meta.is_dir() {
                return Err(invalid());
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound && !create => return Ok(false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            fs::create_dir_all(path)?;
            let meta = fs::symlink_metadata(path)?;
            check_reparse(&meta)?;
            if !meta.is_dir() {
                return Err(invalid());
            }
        }
        Err(error) => return Err(error),
    }
    if create {
        crate::restrict_dir(path);
    }
    Ok(true)
}

fn no_follow(options: &mut OpenOptions) {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).mode(0o600);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
}

fn bounded(path: &Path, limit: usize) -> io::Result<Option<Vec<u8>>> {
    if let Some(parent) = path.parent()
        && !directory(parent, false)?
    {
        return Ok(None);
    }
    let mut options = OpenOptions::new();
    options.read(true);
    no_follow(&mut options);
    let file = match options.open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let meta = file.metadata()?;
    check_file(&meta)?;
    if meta.len() > limit as u64 {
        return Err(invalid());
    }
    let mut out = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut out)?;
    if out.len() > limit {
        return Err(invalid());
    }
    Ok(Some(out))
}

fn durable(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path.parent().ok_or_else(invalid)?;
    directory(parent, true)?;
    let name = path.file_name().and_then(|n| n.to_str()).ok_or_else(invalid)?;
    let suffix = crate::sha256::hex(random::<16>()?.as_ref());
    let temporary = parent.join(format!(".{name}.{suffix}.tmp"));
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    no_follow(&mut options);
    let mut file = options.open(&temporary)?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)?;
        #[cfg(unix)]
        File::open(parent)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        _ = fs::remove_file(temporary);
    }
    result
}

/// Cross-process exclusion for the protected-data prototype. Mode and generation can be read under this guard;
/// read, write, encode and migration acquire their own guard and must not be called while it is held.
pub struct Guard {
    _file: File,
}

pub fn lock(paths: &Paths) -> io::Result<Guard> {
    directory(&paths.root, true)?;
    let mut options = OpenOptions::new();
    options.create(true).truncate(false).read(true).write(true);
    no_follow(&mut options);
    let file = options.open(paths.root.join(LOCK_FILE_NAME))?;
    check_file(&file.metadata()?)?;
    file.try_lock().map_err(|_| unavailable())?;
    Ok(Guard { _file: file })
}

fn state(paths: &Paths) -> io::Result<State> {
    let marker = bounded(&paths.root.join(MARKER_NAME), MARKER.len() + 17)?;
    let reference = bounded(&paths.root.join(KEY_FILE_NAME), REFERENCE_LIMIT)?;
    let Some(reference) = reference else {
        if marker.is_some() {
            return Err(unavailable());
        }
        check_plain_files(paths)?;
        return Ok(State { mode: Mode::Plain, installation: None, reference: None });
    };
    let reference = reference.strip_prefix(REFERENCE).ok_or_else(invalid)?;
    let installation: [u8; 16] = reference.get(..16).ok_or_else(invalid)?.try_into().map_err(|_| invalid())?;
    let mode = if let Some(marker) = marker {
        let marker = marker.strip_prefix(MARKER).ok_or_else(invalid)?;
        if marker.len() != 17 || marker[1..] != installation {
            return Err(invalid());
        }
        match marker[0] {
            1 => Mode::Migrating,
            2 => Mode::Encrypted,
            _ => return Err(invalid()),
        }
    } else {
        // The provider reference is durable before the migration marker. Resume explicitly, never revert to plaintext.
        Mode::Migrating
    };
    Ok(State { mode, installation: Some(installation), reference: Some(reference[16..].to_vec()) })
}

/// This does not open a native key store.
pub fn mode(paths: &Paths) -> io::Result<Mode> {
    Ok(state(paths)?.mode)
}

pub fn generation(paths: &Paths) -> io::Result<Option<[u8; 16]>> {
    Ok(state(paths)?.installation)
}

fn mark(paths: &Paths, id: [u8; 16], mode: Mode) -> io::Result<()> {
    let mut bytes = MARKER.to_vec();
    bytes.push(match mode {
        Mode::Migrating => 1,
        Mode::Encrypted => 2,
        Mode::Plain => return Err(invalid()),
    });
    bytes.extend_from_slice(&id);
    durable(&paths.root.join(MARKER_NAME), &bytes)
}

fn aad(installation: [u8; 16], plugin: &str, area: Area) -> Vec<u8> {
    let mut aad = ENVELOPE.to_vec();
    aad.extend_from_slice(&installation);
    aad.extend_from_slice(area.folder().as_bytes());
    aad.push(0);
    aad.extend_from_slice(plugin.as_bytes());
    aad
}

fn seal(key: &Key, installation: [u8; 16], plugin: &str, area: Area, bytes: &[u8]) -> io::Result<Vec<u8>> {
    if bytes.len() > LIMIT {
        return Err(invalid());
    }
    let nonce = random::<NONCE_BYTES>()?;
    let cipher = XChaCha20Poly1305::new_from_slice(key.as_ref()).map_err(|_| invalid())?;
    let mut out = ENVELOPE.to_vec();
    out.extend_from_slice(nonce.as_ref());
    out.extend_from_slice(
        &cipher.encrypt(XNonce::from_slice(nonce.as_ref()), Payload { msg: bytes, aad: &aad(installation, plugin, area) }).map_err(|_| unavailable())?,
    );
    Ok(out)
}

fn open_envelope(key: &Key, installation: [u8; 16], plugin: &str, area: Area, bytes: &[u8]) -> io::Result<Vec<u8>> {
    let bytes = bytes.strip_prefix(ENVELOPE).ok_or_else(invalid)?;
    if !(NONCE_BYTES + TAG_BYTES..=NONCE_BYTES + TAG_BYTES + LIMIT).contains(&bytes.len()) {
        return Err(invalid());
    }
    let (nonce, ciphertext) = bytes.split_at(NONCE_BYTES);
    let cipher = XChaCha20Poly1305::new_from_slice(key.as_ref()).map_err(|_| invalid())?;
    cipher.decrypt(XNonce::from_slice(nonce), Payload { msg: ciphertext, aad: &aad(installation, plugin, area) }).map_err(|_| invalid())
}

trait Provider {
    fn save(&self, installation: [u8; 16], key: &Key) -> io::Result<Vec<u8>>;
    fn load(&self, installation: [u8; 16], reference: &[u8]) -> io::Result<Key>;
}

struct CachedKey {
    root: PathBuf,
    installation: [u8; 16],
    reference_hash: String,
    key: Option<Key>,
    attempted: Instant,
}

static CACHE: OnceLock<Mutex<Option<CachedKey>>> = OnceLock::new();

fn native_key(paths: &Paths, state: &State) -> io::Result<Key> {
    let installation = state.installation.ok_or_else(invalid)?;
    let reference = state.reference.as_deref().ok_or_else(invalid)?;
    let root = fs::canonicalize(&paths.root)?;
    let reference_hash = crate::sha256::hex(reference);
    let mut cache = CACHE.get_or_init(|| Mutex::new(None)).try_lock().map_err(|_| unavailable())?;
    if let Some(cached) = cache.as_ref()
        && cached.root == root
        && cached.installation == installation
        && cached.reference_hash == reference_hash
    {
        if let Some(key) = &cached.key {
            return Ok(key.clone());
        }
        if cached.attempted.elapsed() < Duration::from_secs(30) {
            return Err(unavailable());
        }
    }
    let key = provider::Native.load(installation, reference).ok();
    let result = key.clone().ok_or_else(unavailable);
    *cache = Some(CachedKey { root, installation, reference_hash, key, attempted: Instant::now() });
    result
}

fn check_id(plugin: &str) -> io::Result<()> {
    if crate::valid_plugin_id(plugin) { Ok(()) } else { Err(invalid()) }
}

fn decode(state: &State, plugin: &str, area: Area, key: Option<&Key>, raw: Vec<u8>) -> io::Result<Vec<u8>> {
    match state.mode {
        Mode::Plain if raw.len() <= LIMIT && !raw.starts_with(ENVELOPE) => Ok(raw),
        Mode::Encrypted => open_envelope(key.ok_or_else(unavailable)?, state.installation.ok_or_else(invalid)?, plugin, area, &raw),
        _ => Err(invalid()),
    }
}

fn runtime_key(paths: &Paths, state: &State) -> io::Result<Option<Key>> {
    match state.mode {
        Mode::Plain => Ok(None),
        Mode::Migrating => Err(unavailable()),
        Mode::Encrypted => native_key(paths, state).map(Some),
    }
}

pub fn read(paths: &Paths, plugin: &str, area: Area) -> io::Result<Option<Vec<u8>>> {
    check_id(plugin)?;
    if !directory(&paths.root, false)? {
        return Ok(None);
    }
    let _guard = lock(paths)?;
    let state = state(paths)?;
    let key = runtime_key(paths, &state)?;
    bounded(&area.path(paths, plugin), ENVELOPE_LIMIT)?.map(|raw| decode(&state, plugin, area, key.as_ref(), raw)).transpose()
}

fn encode_locked(paths: &Paths, plugin: &str, area: Area, bytes: &[u8]) -> io::Result<Vec<u8>> {
    check_id(plugin)?;
    if bytes.len() > LIMIT {
        return Err(invalid());
    }
    let state = state(paths)?;
    let key = runtime_key(paths, &state)?;
    if let Some(raw) = bounded(&area.path(paths, plugin), ENVELOPE_LIMIT)? {
        // Do not overwrite an unreadable or swapped encrypted file with defaults.
        let _previous = Zeroizing::new(decode(&state, plugin, area, key.as_ref(), raw)?);
    }
    match key {
        Some(key) => seal(&key, state.installation.ok_or_else(invalid)?, plugin, area, bytes),
        None => Ok(bytes.to_vec()),
    }
}

/// For a backup plan to stage raw bytes. The caller must lock, recheck generation/mode and compare exact originals
/// before applying any staged writes; use write for normal changes.
pub fn encode(paths: &Paths, plugin: &str, area: Area, bytes: &[u8]) -> io::Result<Vec<u8>> {
    let _guard = lock(paths)?;
    encode_locked(paths, plugin, area, bytes)
}

pub fn write(paths: &Paths, plugin: &str, area: Area, bytes: &[u8]) -> io::Result<()> {
    let _guard = lock(paths)?;
    let encoded = Zeroizing::new(encode_locked(paths, plugin, area, bytes)?);
    durable(&area.path(paths, plugin), &encoded)
}

fn files(paths: &Paths) -> io::Result<Vec<(String, Area)>> {
    let mut files = Vec::new();
    let mut entries = 0;
    for area in [Area::Settings, Area::Storage] {
        let folder = paths.root.join(area.folder());
        if !directory(&folder, false)? {
            continue;
        }
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            entries += 1;
            if entries > MAX_FILES {
                return Err(invalid());
            }
            let name = entry.file_name();
            if let Some(id) = name.to_str().and_then(|name| name.strip_suffix(".json")).filter(|id| crate::valid_plugin_id(id)) {
                check_file(&fs::symlink_metadata(entry.path())?)?;
                files.push((id.to_owned(), area));
            }
        }
    }
    files.sort_unstable_by(|a, b| a.1.folder().cmp(b.1.folder()).then(a.0.cmp(&b.0)));
    Ok(files)
}

fn check_plain_files(paths: &Paths) -> io::Result<()> {
    for (plugin, area) in files(paths)? {
        let mut options = OpenOptions::new();
        options.read(true);
        no_follow(&mut options);
        let mut file = options.open(area.path(paths, &plugin))?;
        let meta = file.metadata()?;
        check_file(&meta)?;
        if meta.len() > LIMIT as u64 {
            return Err(invalid());
        }
        if meta.len() >= ENVELOPE.len() as u64 {
            let mut prefix = Zeroizing::new([0; ENVELOPE.len()]);
            file.read_exact(prefix.as_mut())?;
            if prefix.as_ref() == ENVELOPE {
                return Err(unavailable());
            }
        }
    }
    Ok(())
}

fn migrate(paths: &Paths, provider: &impl Provider) -> io::Result<()> {
    let _guard = lock(paths)?;
    let mut state = state(paths)?;
    let files = files(paths)?;
    let key;
    if state.mode == Mode::Plain {
        let installation = *random::<16>()?;
        let fresh = random::<32>()?;
        let reference = provider.save(installation, &fresh)?;
        if reference.len() > REFERENCE_LIMIT - REFERENCE.len() - 16 {
            return Err(invalid());
        }
        let mut bytes = REFERENCE.to_vec();
        bytes.extend_from_slice(&installation);
        bytes.extend_from_slice(&reference);
        durable(&paths.root.join(KEY_FILE_NAME), &bytes)?;
        // Read back through the provider before writing any protected file.
        key = provider.load(installation, &reference)?;
        if key.as_ref() != fresh.as_ref() {
            return Err(unavailable());
        }
        state = State { mode: Mode::Migrating, installation: Some(installation), reference: Some(reference) };
    } else {
        key = provider.load(state.installation.ok_or_else(invalid)?, state.reference.as_deref().ok_or_else(invalid)?)?;
    }
    let installation = state.installation.ok_or_else(invalid)?;
    if state.mode != Mode::Encrypted {
        mark(paths, installation, Mode::Migrating)?;
    }
    for (plugin, area) in files {
        let path = area.path(paths, &plugin);
        let raw = Zeroizing::new(bounded(&path, ENVELOPE_LIMIT)?.ok_or_else(invalid)?);
        if raw.starts_with(ENVELOPE) {
            // Validate every already-completed file before marking the migration complete.
            let _plain = Zeroizing::new(open_envelope(&key, installation, &plugin, area, &raw)?);
        } else if state.mode == Mode::Encrypted {
            return Err(invalid());
        } else {
            let encoded = seal(&key, installation, &plugin, area, &raw)?;
            durable(&path, &encoded)?;
        }
    }
    mark(paths, installation, Mode::Encrypted)
}

/// Prototype entry point. The caller must obtain explicit consent and stop every old/unprotected reader and writer.
/// Not connected to a command, setting, or existing data path.
pub fn migrate_or_resume(paths: &Paths) -> io::Result<()> {
    migrate(paths, &provider::Native)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeProvider(Mutex<Option<Key>>);

    impl Provider for FakeProvider {
        fn save(&self, _: [u8; 16], key: &Key) -> io::Result<Vec<u8>> {
            *self.0.lock().unwrap() = Some(key.clone());
            Ok(vec![])
        }

        fn load(&self, _: [u8; 16], reference: &[u8]) -> io::Result<Key> {
            assert!(reference.is_empty());
            self.0.lock().unwrap().clone().ok_or_else(unavailable)
        }
    }

    fn root() -> Paths {
        let suffix = crate::sha256::hex(random::<16>().unwrap().as_ref());
        Paths::at(std::env::temp_dir().join(format!("endcord-protected-test-{suffix}")))
    }

    #[test]
    fn authenticated_envelope_binds_installation_area_and_id() {
        let key = random::<32>().unwrap();
        let id = [1; 16];
        let first = seal(&key, id, "plugin", Area::Storage, b"private").unwrap();
        let second = seal(&key, id, "plugin", Area::Storage, b"private").unwrap();
        assert_ne!(first, second);
        assert_eq!(open_envelope(&key, id, "plugin", Area::Storage, &first).unwrap(), b"private");
        for (install, plugin, area) in [([2; 16], "plugin", Area::Storage), (id, "other", Area::Storage), (id, "plugin", Area::Settings)] {
            assert!(open_envelope(&key, install, plugin, area, &first).is_err());
        }
        let mut tampered = first.clone();
        *tampered.last_mut().unwrap() ^= 1;
        assert!(open_envelope(&key, id, "plugin", Area::Storage, &tampered).is_err());
        assert!(open_envelope(&key, id, "plugin", Area::Storage, &first[..16]).is_err());
        assert!(seal(&key, id, "plugin", Area::Storage, &vec![0; LIMIT + 1]).is_err());
    }

    #[test]
    fn migration_resumes_without_plaintext_fallback() {
        let paths = root();
        let fake = FakeProvider(Mutex::new(None));
        write(&paths, "a", Area::Settings, b"settings").unwrap();
        write(&paths, "b", Area::Storage, b"storage").unwrap();
        let id = [3; 16];
        let key = random::<32>().unwrap();
        fake.save(id, &key).unwrap();
        let mut reference = REFERENCE.to_vec();
        reference.extend_from_slice(&id);
        durable(&paths.root.join(KEY_FILE_NAME), &reference).unwrap();
        assert_eq!(mode(&paths).unwrap(), Mode::Migrating);
        assert!(read(&paths, "missing", Area::Storage).is_err());
        assert!(write(&paths, "missing", Area::Storage, b"not saved").is_err());
        mark(&paths, id, Mode::Migrating).unwrap();
        let done = seal(&key, id, "a", Area::Settings, b"settings").unwrap();
        durable(&paths.settings("a"), &done).unwrap();
        migrate(&paths, &fake).unwrap();
        assert_eq!(mode(&paths).unwrap(), Mode::Encrypted);
        assert_eq!(fs::read(paths.settings("a")).unwrap(), done);
        assert_eq!(open_envelope(&key, id, "b", Area::Storage, &fs::read(paths.storage("b")).unwrap()).unwrap(), b"storage");
        *fake.0.lock().unwrap() = None;
        assert!(migrate(&paths, &fake).is_err());
        fs::remove_file(paths.root.join(MARKER_NAME)).unwrap();
        assert_eq!(mode(&paths).unwrap(), Mode::Migrating);
        assert!(write(&paths, "new", Area::Storage, b"private").is_err());
        fs::remove_file(paths.root.join(KEY_FILE_NAME)).unwrap();
        assert!(mode(&paths).is_err());
        assert!(write(&paths, "b", Area::Storage, b"private").is_err());
        assert!(write(&paths, "new", Area::Settings, b"private").is_err());
        assert!(!paths.settings("new").exists());
        assert!(migrate(&paths, &fake).is_err());
        _ = fs::remove_dir_all(paths.root);
    }

    #[test]
    fn migration_creates_no_plaintext_backups_and_rejects_bad_envelopes() {
        let paths = root();
        let fake = FakeProvider(Mutex::new(None));
        write(&paths, "one", Area::Storage, b"data").unwrap();
        migrate(&paths, &fake).unwrap();
        let data = fs::read(paths.storage("one")).unwrap();
        assert!(data.starts_with(ENVELOPE));
        assert_eq!(fs::read_dir(paths.root.join("storage")).unwrap().count(), 1);
        let mut tampered = data;
        *tampered.last_mut().unwrap() ^= 1;
        durable(&paths.storage("one"), &tampered).unwrap();
        assert!(migrate(&paths, &fake).is_err());
        assert_eq!(fs::read(paths.storage("one")).unwrap(), tampered);
        _ = fs::remove_dir_all(paths.root);
    }

    #[test]
    fn lock_excludes_other_protected_calls() {
        let paths = root();
        let guard = lock(&paths).unwrap();
        assert!(lock(&paths).is_err());
        assert!(mode(&paths).is_ok());
        drop(guard);
        assert!(lock(&paths).is_ok());
        _ = fs::remove_dir_all(paths.root);
    }
}
