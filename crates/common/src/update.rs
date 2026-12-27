//! The updater's logic without the network: versions, picking a release's files, checking what was downloaded against
//! the release's `SHA256SUMS`, staging and applying.
//! `endcord-launch` does the downloading and applies a staged update before Discord starts, so the loader never touches
//! the network.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{Config, Paths, pe, sha256, write_atomic};

/// `owner/name` on GitHub, matching the workspace manifest
pub const DEFAULT_REPOSITORY: &str = "rootpoii/EndcordPhoenix";
/// Names from before the move or unrelated Endcord repositories. A config still naming one gets the default.
const OLD_REPOSITORIES: &[&str] = &["Endcord/Endcord", "Endcord/EndcordNative", "Endcord/EndcordPhoenix", "rootpoii/Endcord"];

/// `owner/name`, each part letters, digits, dots, dashes or underscores
pub fn valid_repository(repository: &str) -> bool {
    let mut parts = repository.split('/');
    let ok = |part: Option<&str>| {
        part.is_some_and(|part| {
            !part.is_empty() && part.len() <= 100 && part != "." && part != ".." && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
    };
    ok(parts.next()) && ok(parts.next()) && parts.next().is_none()
}

/// The repository the config names, else the default
pub fn repository(config: &Config) -> String {
    config
        .update_repository
        .clone()
        .filter(|repository| valid_repository(repository) && !OLD_REPOSITORIES.iter().any(|old| repository.eq_ignore_ascii_case(old)))
        .unwrap_or_else(|| DEFAULT_REPOSITORY.to_owned())
}

/// The files an update may replace on Windows. Anything else in an archive is ignored, so a release can't drop
/// arbitrary files into the install folder.
pub const UPDATABLE: &[&str] = &["endcord.dll", "endcord-launch.exe", "endcord-start.exe", "endcord-check.exe"];
/// The files a Linux release replaces
pub const UPDATABLE_LINUX: &[&str] = &["libendcord.so", "endcord-launch", "endcord-check"];
/// The files the updater replaces on this OS
pub const fn platform_updatable() -> &'static [&'static str] {
    #[cfg(target_os = "linux")]
    {
        UPDATABLE_LINUX
    }
    #[cfg(not(target_os = "linux"))]
    {
        UPDATABLE
    }
}

/// The release file listing each file's SHA-256, as `sha256sum` writes it
pub const SUMS: &str = "SHA256SUMS";
/// `SUMS` signed with Endcord's release key: `openssl dgst -sha256 -sign <key> -out SHA256SUMS.sig SHA256SUMS`
pub const SIGNATURE: &str = "SHA256SUMS.sig";

/// The public keys a release's `SHA256SUMS.sig` must verify under, as hex of the uncompressed point (65 bytes, from
/// `openssl ec -in <key> -pubout -outform DER | tail -c 65`): the one every release uses and a backup kept offline.
/// While this is empty, releases aren't required to be signed. docs/RELEASING.md says how to make the keys.
pub const SIGNING_KEYS: &[&str] = &[
    // Primary release signing key (kept offline in ~/.config/endcord-release-keys/endcord-release.pem)
    "04a4912ee3b34f692c8759f7bf7d15b844e5fb2a1d2e7ed8babeb81f1d97ea2f297af17b4df76cf775574058208d8d8bbe41e319e154e8702a10fe027c28bd04c4",
    // Offline backup key (kept offline in ~/.config/endcord-release-keys/endcord-release-backup.pem)
    "047e1df134052d2a9d2821df4e127d66bf606cad2db25cf99ad4692d0f52058035fc038b23e5dd6f70184b3762cfa47fd3d18ad81a2000b58168047af047bbcb80",
];

/// Files from earlier releases (the old control panel) that an update removes. One still in use stays until a later
/// update.
pub const RETIRED: &[&str] = &["endcord.exe", "WebView2Loader.dll"];

/// A version as `major.minor.patch`, with an optional pre-release after a dash. A leading `v` is accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    /// Empty for a release. A pre-release sorts before its release.
    pub pre: String,
}

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.strip_prefix('v').or_else(|| text.strip_prefix('V')).unwrap_or(text);
        // Build metadata (`+…`) doesn't affect order and may contain dashes
        let text = text.split('+').next().unwrap_or("");
        let (numbers, pre) = match text.split_once('-') {
            Some((numbers, pre)) => (numbers, pre.to_owned()),
            None => (text, String::new()),
        };
        let mut parts = numbers.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next().map_or(Some(0), |part| part.parse().ok())?;
        let patch = parts.next().map_or(Some(0), |part| part.parse().ok())?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self { major, minor, patch, pre })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch)).then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            (false, false) => pre_order(&self.pre, &other.pre),
        })
    }
}

/// Semver pre-release order: part by part, numbers numerically and before words, a shorter tag first
fn pre_order(a: &str, b: &str) -> Ordering {
    let mut left = a.split('.');
    let mut right = b.split('.');
    loop {
        match (left.next(), right.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let order = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(x), Ok(y)) => x.cmp(&y),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => x.cmp(y),
                };
                if order != Ordering::Equal {
                    return order;
                }
            }
        }
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.pre.is_empty() {
            write!(f, "-{}", self.pre)?;
        }
        Ok(())
    }
}

/// One file of a release, as GitHub's release API lists it
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asset {
    pub name: String,
    #[serde(rename = "browser_download_url")]
    pub url: String,
    #[serde(default)]
    pub size: u64,
}

/// A release, as GitHub's `releases/latest` (or one entry of `releases`) returns it. Only the fields used are read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub tag_name: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub html_url: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

impl Release {
    pub fn version(&self) -> Option<Version> {
        Version::parse(&self.tag_name)
    }

    /// A `.zip` naming Endcord and Windows or x64, else the only `.zip`. None when nothing fits, so a missing Windows
    /// build is reported rather than guessed.
    pub fn windows_archive(&self) -> Option<&Asset> {
        let zips: Vec<&Asset> = self.assets.iter().filter(|asset| asset.name.to_ascii_lowercase().ends_with(".zip")).collect();
        let named = zips.iter().copied().find(|asset| {
            let name = asset.name.to_ascii_lowercase();
            name.contains("endcord") && (name.contains("windows") || name.contains("win64") || name.contains("x64") || name.contains("x86_64"))
        });
        named.or(if zips.len() == 1 { Some(zips[0]) } else { None })
    }

    /// The release's own copies of the files the updater replaces, by exact name
    pub fn files(&self) -> Vec<Asset> {
        platform_updatable().iter().filter_map(|name| self.assets.iter().find(|asset| asset.name == *name)).cloned().collect()
    }

    pub fn sums(&self) -> Option<&Asset> {
        self.assets.iter().find(|asset| asset.name == SUMS)
    }

    pub fn signature(&self) -> Option<&Asset> {
        self.assets.iter().find(|asset| asset.name == SIGNATURE)
    }
}

/// The newest release in GitHub's `releases` list, skipping drafts, and pre-releases unless `pre` is set
pub fn newest(releases: &[Release], pre: bool) -> Option<&Release> {
    releases
        .iter()
        .filter(|release| !release.draft && (pre || !release.prerelease))
        .filter_map(|release| release.version().map(|version| (version, release)))
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, release)| release)
}

/// What a check found, for the launcher and the in-Discord Updater page
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub current: String,
    pub latest: Option<String>,
    pub available: bool,
    pub notes: Option<String>,
    pub page: Option<String>,
    pub archive: Option<Asset>,
    /// The files the updater downloads, and the sums it checks them against
    #[serde(default)]
    pub files: Vec<Asset>,
    #[serde(default)]
    pub sums: Option<Asset>,
    /// `SHA256SUMS.sig`, required once [`SIGNING_KEYS`] has a key
    #[serde(default)]
    pub signature: Option<Asset>,
    /// The newest release, left alone because it was gone back from
    #[serde(default)]
    pub skipped: Option<String>,
    /// Unix milliseconds
    pub checked_at: u64,
    pub problem: Option<String>,
}

pub fn compare(current: &str, release: &Release, checked_at: u64) -> Check {
    let mut check = Check {
        current: current.to_owned(),
        latest: Some(release.tag_name.clone()),
        available: false,
        notes: release.body.clone(),
        page: Some(release.html_url.clone()).filter(|page| !page.is_empty()),
        archive: release.windows_archive().cloned(),
        files: release.files(),
        sums: release.sums().cloned(),
        signature: release.signature().cloned(),
        skipped: None,
        checked_at,
        problem: None,
    };
    match (Version::parse(current), release.version()) {
        (Some(running), Some(latest)) => {
            check.available = latest > running;
            if check.available && !check.files.iter().any(|file| file.name == crate::LOADER_FILE) {
                check.problem = Some(format!("{} has no {} to install", release.tag_name, crate::LOADER_FILE));
            } else if check.available && check.sums.is_none() {
                check.problem = Some(format!("{} has no {SUMS} to check its files against", release.tag_name));
            } else if check.available && !SIGNING_KEYS.is_empty() && check.signature.is_none() {
                // Signed by hand after the release is published, so it may come a little later
                check.problem = Some(format!("{} isn't signed yet", release.tag_name));
            }
        }
        (_, None) => check.problem = Some(format!("the release tag {:?} isn't a version", release.tag_name)),
        (None, _) => check.problem = Some(format!("this build's version {current:?} isn't a version")),
    }
    check
}

/// What `updates\staged\update.json` holds
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Staged {
    pub version: String,
    pub files: Vec<String>,
    /// Unix milliseconds
    pub staged_at: u64,
    /// For the kept previous version: the version that replaced it
    #[serde(default)]
    pub replaced_by: Option<String>,
}

impl Paths {
    pub fn updates(&self) -> PathBuf {
        self.root.join("updates")
    }

    pub fn staged(&self) -> PathBuf {
        self.updates().join("staged")
    }

    /// The files the last update replaced, to go back to
    pub fn previous(&self) -> PathBuf {
        self.updates().join("previous")
    }

    /// The SHA-256 of each file the last update put in
    pub fn installed(&self) -> PathBuf {
        self.updates().join("installed.json")
    }

    /// The last check of the installed files against [`Paths::installed`]
    pub fn integrity(&self) -> PathBuf {
        self.updates().join("integrity.json")
    }

    /// The last update check, so the in-Discord Updater page can show it
    pub fn update_check(&self) -> PathBuf {
        self.updates().join("check.json")
    }
}

/// The staged update, when there is a complete one
pub fn staged(paths: &Paths) -> Option<Staged> {
    let staged: Staged = serde_json::from_slice(&fs::read(paths.staged().join("update.json")).ok()?).ok()?;
    staged.files.iter().all(|file| platform_updatable().contains(&file.as_str()) && paths.staged().join(file).is_file()).then_some(staged)
}

/// `SHA256SUMS`'s lines, `<hex>  <name>` (or `<hex> *<name>`), by file name
pub fn parse_sums(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|line| {
            let (hash, name) = line.trim().split_once(char::is_whitespace)?;
            let name = name.trim_start().trim_start_matches('*');
            (hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) && !name.is_empty()).then(|| (name.to_owned(), hash.to_ascii_lowercase()))
        })
        .collect()
}

/// Ok when `sums` (the bytes of `SHA256SUMS`) is signed by one of `keys`, or when there are no keys yet
pub fn check_signature(sums: &[u8], signature: Option<&[u8]>, keys: &[&str]) -> Result<(), String> {
    if keys.is_empty() {
        return Ok(());
    }
    let signature = signature.ok_or_else(|| format!("the release has no {SIGNATURE}"))?;
    let signed = keys.iter().any(|key| {
        let key: Option<Vec<u8>> = (0..key.len()).step_by(2).map(|at| key.get(at..at + 2).and_then(|pair| u8::from_str_radix(pair, 16).ok())).collect();
        key.is_some_and(|key| crate::p256::verify(&key, sums, signature))
    });
    if signed { Ok(()) } else { Err(format!("{SIGNATURE} isn't signed by Endcord's release key, so nothing was installed")) }
}

/// Ok when `bytes` is the `name` the release's sums list, and a whole x86-64 binary of the kind its name says
pub fn verify(name: &str, bytes: &[u8], sums: &BTreeMap<String, String>) -> Result<(), String> {
    let wanted = sums.get(name).ok_or_else(|| format!("{SUMS} doesn't list {name}"))?;
    if sha256::hex(bytes) != *wanted {
        return Err(format!("{name} doesn't match its SHA-256 in {SUMS}"));
    }
    match pe::Kind::of(name) {
        Some(kind) => pe::check(bytes, kind).map_err(|problem| format!("{name}: {problem}")),
        None => Err(format!("{name} isn't a file the updater installs")),
    }
}

/// Writes checked files into `updates\staged\`, only the updatable ones. Refuses an update without `endcord.dll`.
pub fn stage(paths: &Paths, files: &[(String, Vec<u8>)], version: &str, now: u64) -> io::Result<Staged> {
    let target = paths.staged();
    _ = fs::remove_dir_all(&target);
    fs::create_dir_all(&target)?;
    let mut staged_files = Vec::new();
    for name in platform_updatable() {
        let Some((_, bytes)) = files.iter().find(|(file, _)| file == name) else { continue };
        fs::write(target.join(name), bytes)?;
        staged_files.push((*name).to_owned());
    }
    if !staged_files.iter().any(|file| file == crate::LOADER_FILE) {
        _ = fs::remove_dir_all(&target);
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("the update has no {}", crate::LOADER_FILE)));
    }
    let staged = Staged { version: version.to_owned(), files: staged_files, staged_at: now, replaced_by: None };
    write_atomic(&target.join("update.json"), &serde_json::to_vec_pretty(&staged).map_err(io::Error::other)?)?;
    Ok(staged)
}

/// Puts a staged update into `install`. A file in use is renamed to `<name>.old` first, which Windows allows for a
/// running program. A staged version not newer than `current` (one may have been installed by hand) is discarded.
/// Returns the version applied.
pub fn apply_staged(paths: &Paths, install: &Path, current: &str) -> io::Result<Option<String>> {
    cleanup_old(install);
    let Some(staged) = staged(paths) else { return Ok(None) };
    if !is_newer(&staged.version, current) {
        _ = fs::remove_dir_all(paths.staged());
        return Ok(None);
    }
    keep_previous(paths, install, current, &staged.version, &staged.files)?;
    let hashes: BTreeMap<String, String> =
        staged.files.iter().filter_map(|file| Some((file.clone(), sha256::hex(&fs::read(paths.staged().join(file)).ok()?)))).collect();
    put_in_place(&paths.staged(), install, &staged.files)?;
    if let Ok(json) = serde_json::to_vec_pretty(&Installed { version: staged.version.clone(), files: hashes }) {
        _ = write_atomic(&paths.installed(), &json);
    }
    for file in RETIRED {
        _ = fs::remove_file(install.join(file));
    }
    _ = fs::remove_dir_all(paths.staged());
    Ok(Some(staged.version))
}

/// Copies `files` from `from` into `install`. On Unix, each file is copied to a sibling temp path and atomically
/// renamed into place so a running process's mmap'd shared library is never overwritten in place. On Windows, a file
/// in use is renamed to `<name>.old` first.
fn put_in_place(from: &Path, install: &Path, files: &[String]) -> io::Result<()> {
    for file in files {
        let source = from.join(file);
        let to = install.join(file);
        #[cfg(unix)]
        {
            let tmp = install.join(format!("{file}.new"));
            _ = fs::remove_file(&tmp);
            fs::copy(&source, &tmp)?;
            make_executable(&tmp);
            fs::rename(&tmp, &to)?;
        }
        #[cfg(not(unix))]
        {
            if to.exists() && fs::copy(&source, &to).is_ok() {
                make_executable(&to);
                continue;
            }
            if to.exists() {
                let aside = install.join(format!("{file}.old"));
                _ = fs::remove_file(&aside);
                fs::rename(&to, &aside)?;
            }
            fs::copy(&source, &to)?;
            make_executable(&to);
        }
    }
    Ok(())
}

#[cfg(unix)]
fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    _ = fs::set_permissions(path, fs::Permissions::from_mode(0o755));
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) {}

/// Saves the installed copies of what an update is about to replace, as `current`
fn keep_previous(paths: &Paths, install: &Path, current: &str, replaced_by: &str, files: &[String]) -> io::Result<()> {
    // An apply that failed partway is being retried: what's installed is half new, and the copy already kept is right
    if previous(paths).is_some_and(|kept| kept.version == current) {
        return Ok(());
    }
    let keep = paths.previous();
    _ = fs::remove_dir_all(&keep);
    fs::create_dir_all(&keep)?;
    let mut kept = Vec::new();
    for file in files {
        if install.join(file).is_file() {
            fs::copy(install.join(file), keep.join(file))?;
            kept.push(file.clone());
        }
    }
    // When it was put aside, which is when the update went in
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64);
    let previous = Staged { version: current.to_owned(), files: kept, staged_at: now, replaced_by: Some(replaced_by.to_owned()) };
    write_atomic(&keep.join("update.json"), &serde_json::to_vec_pretty(&previous).map_err(io::Error::other)?)
}

/// The version the last update replaced, when its files are all still kept
pub fn previous(paths: &Paths) -> Option<Staged> {
    let previous: Staged = serde_json::from_slice(&fs::read(paths.previous().join("update.json")).ok()?).ok()?;
    let whole =
        !previous.files.is_empty() && previous.files.iter().all(|file| platform_updatable().contains(&file.as_str()) && paths.previous().join(file).is_file());
    whole.then_some(previous)
}

/// Whether the version the last update put in keeps ending early: no start has stayed up since it went in, and even a
/// start with plugins held back ended early. Then it's the release, not a plugin.
pub fn never_started(paths: &Paths) -> bool {
    let Some(previous) = previous(paths) else { return false };
    let Some(held_at) = crate::boot::held_start_ended_early(paths) else { return false };
    held_at >= previous.staged_at && crate::boot::last_good_at(paths).is_none_or(|good| good < previous.staged_at)
}

/// The release a `SHA256SUMS` names on its `version` line, signed with the rest, so an old signed release can't be
/// passed off under a newer tag
pub fn sums_version(text: &str) -> Option<&str> {
    text.lines().find_map(|line| line.trim().strip_prefix("version ")).map(str::trim)
}

/// What [`apply_staged`] put in: the version and each file's SHA-256, as checked against the release's sums
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    pub version: String,
    pub files: BTreeMap<String, String>,
}

/// The last check of the installed files, for the Updater page's Safety section
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Integrity {
    pub version: String,
    /// Unix milliseconds
    pub checked_at: u64,
    /// The first file that no longer matches, or None when every one does
    pub changed: Option<String>,
}

/// Hashes the files the last update put in and records whether they still match. None when no update put them in.
pub fn check_installed(paths: &Paths, install: &Path, now: u64) -> Option<Integrity> {
    let installed: Installed = serde_json::from_slice(&fs::read(paths.installed()).ok()?).ok()?;
    let differs = |file: &String, hash: &String| fs::read(install.join(file)).ok().is_none_or(|bytes| sha256::hex(&bytes) != *hash);
    // Nothing matches: Endcord was put in by hand since, so the record is about files that are gone
    if installed.files.iter().all(|(file, hash)| differs(file, hash)) {
        _ = fs::remove_file(paths.installed());
        _ = fs::remove_file(paths.integrity());
        return None;
    }
    let changed = installed.files.iter().find(|(file, hash)| differs(file, hash)).map(|(file, _)| file.clone());
    let integrity = Integrity { version: installed.version, checked_at: now, changed };
    if let Ok(json) = serde_json::to_vec_pretty(&integrity) {
        _ = write_atomic(&paths.integrity(), &json);
    }
    Some(integrity)
}

pub fn integrity(paths: &Paths) -> Option<Integrity> {
    serde_json::from_slice(&fs::read(paths.integrity()).ok()?).ok()
}

/// Puts back the version the last update replaced. Returns it.
pub fn roll_back(paths: &Paths, install: &Path) -> io::Result<Option<String>> {
    let Some(previous) = previous(paths) else { return Ok(None) };
    put_in_place(&paths.previous(), install, &previous.files)?;
    _ = fs::remove_dir_all(paths.previous());
    // What's installed now didn't come from the last update
    _ = fs::remove_file(paths.installed());
    _ = fs::remove_file(paths.integrity());
    _ = fs::remove_dir_all(paths.staged());
    // The last check offered the version gone back from; the next start checks afresh
    _ = fs::remove_file(paths.update_check());
    Ok(Some(previous.version))
}

/// Whether `version` is the one the user went back from, so it's never installed again
pub fn is_skipped(config: &Config, version: &str) -> bool {
    match (config.skip_version.as_deref().and_then(Version::parse), Version::parse(version)) {
        (Some(skipped), Some(version)) => skipped == version,
        _ => false,
    }
}

/// Whether `candidate` is newer than `current`, `v` optional. False when either isn't a version.
pub fn is_newer(candidate: &str, current: &str) -> bool {
    matches!((Version::parse(candidate), Version::parse(current)), (Some(candidate), Some(current)) if candidate > current)
}

/// Removes `.old` files left by a previous apply. One still in use stays until next time.
pub fn cleanup_old(install: &Path) {
    for file in platform_updatable() {
        _ = fs::remove_file(install.join(format!("{file}.old")));
    }
}

pub fn save_check(paths: &Paths, check: &Check) -> io::Result<()> {
    write_atomic(&paths.update_check(), &serde_json::to_vec_pretty(check).map_err(io::Error::other)?)
}

/// Leaves `problem` where the Updater page shows it. The launcher runs windowless from Discord, so nobody reads what
/// it prints.
pub fn report_problem(paths: &Paths, current: &str, problem: String, now: u64) -> io::Result<()> {
    let check = Check {
        current: current.to_owned(),
        latest: None,
        available: false,
        notes: None,
        page: None,
        archive: None,
        files: Vec::new(),
        sums: None,
        signature: None,
        skipped: None,
        checked_at: now,
        problem: Some(problem),
    };
    save_check(paths, &check)
}

pub fn load_check(paths: &Paths) -> Option<Check> {
    serde_json::from_slice(&fs::read(paths.update_check()).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> Paths {
        let root = std::env::temp_dir().join(format!("endcord-update-{name}-{}", std::process::id()));
        _ = fs::remove_dir_all(&root);
        Paths::at(root)
    }

    fn release(tag: &str, assets: &[&str]) -> Release {
        Release {
            tag_name: tag.into(),
            name: None,
            html_url: format!("https://example.invalid/{tag}"),
            body: Some("notes".into()),
            draft: false,
            prerelease: false,
            published_at: None,
            assets: assets.iter().map(|name| Asset { name: (*name).into(), url: format!("https://example.invalid/{name}"), size: 1 }).collect(),
        }
    }

    #[test]
    fn versions_parse_and_order() {
        let v = |text: &str| Version::parse(text).unwrap();
        assert_eq!(v("v1.2.3"), Version { major: 1, minor: 2, patch: 3, pre: String::new() });
        assert_eq!(v("0.2"), v("0.2.0"));
        assert!(v("0.2.0") > v("0.1.9"));
        assert!(v("1.0.0") > v("1.0.0-beta.2"));
        assert!(v("1.0.0-beta.2") > v("1.0.0-beta.1"));
        assert!(v("0.10.0") > v("0.9.0"), "numeric, not textual");
        assert_eq!(v("1.0.0+build5"), v("1.0.0"));
        assert!(Version::parse("nightly").is_none());
        assert!(Version::parse("1.2.3.4").is_none());
        assert_eq!(v("v2.0.1-rc.1").to_string(), "2.0.1-rc.1");
    }

    #[test]
    fn the_windows_archive_is_picked_by_name_or_alone() {
        let named = release("v0.2.0", &["endcord-native-linux.tar.gz", "endcord-phoenix-windows-x64.zip", "source.zip"]);
        assert_eq!(named.windows_archive().unwrap().name, "endcord-phoenix-windows-x64.zip");
        let alone = release("v0.2.0", &["anything.zip", "checksums.txt"]);
        assert_eq!(alone.windows_archive().unwrap().name, "anything.zip");
        let ambiguous = release("v0.2.0", &["a.zip", "b.zip"]);
        assert!(ambiguous.windows_archive().is_none());
    }

    const LOADER: &str = crate::LOADER_FILE;
    #[cfg(target_os = "linux")]
    const LAUNCHER: &str = "endcord-launch";
    #[cfg(not(target_os = "linux"))]
    const LAUNCHER: &str = "endcord-launch.exe";

    #[test]
    fn a_newer_release_is_available_and_an_older_one_is_not() {
        let newer = compare("0.1.0", &release("v0.2.0", &["endcord-windows.zip", LOADER, "SHA256SUMS", "SHA256SUMS.sig"]), 5);
        assert!(newer.available && newer.problem.is_none());
        assert_eq!(newer.archive.unwrap().name, "endcord-windows.zip");
        let same = compare("0.2.0", &release("v0.2.0", &["endcord-windows.zip"]), 5);
        assert!(!same.available);
        let no_archive = compare("0.1.0", &release("v0.2.0", &[]), 5);
        assert!(no_archive.available && no_archive.problem.is_some());
        let bad_tag = compare("0.1.0", &release("latest", &[]), 5);
        assert!(!bad_tag.available && bad_tag.problem.is_some());
    }

    #[test]
    fn pre_releases_order_as_semver_says() {
        let v = |text: &str| Version::parse(text).unwrap();
        assert!(v("1.0.0-beta.10") > v("1.0.0-beta.2"), "numbers as numbers");
        assert!(v("1.0.0-beta") < v("1.0.0-beta.1"), "a shorter tag first");
        assert!(v("1.0.0-1") < v("1.0.0-alpha"), "numbers before words");
        assert!(v("1.0.0-rc.1") < v("1.0.0"));
        assert_eq!(v("v1.0.0+build-7"), v("1.0.0"), "build metadata, dashes and all, says nothing");
        assert!(is_newer("v0.2.0", "0.1.9") && !is_newer("0.1.0", "0.1.0") && !is_newer("x", "0.1.0"));
    }

    #[test]
    fn an_older_staged_update_is_thrown_away() {
        let paths = scratch("older-staged");
        stage(&paths, &[(LOADER.into(), b"old".to_vec())], "0.2.0", 1).unwrap();
        let install = paths.root.join("install");
        fs::create_dir_all(&install).unwrap();
        fs::write(install.join(LOADER), b"newer, put in by hand").unwrap();
        assert_eq!(apply_staged(&paths, &install, "0.3.0").unwrap(), None);
        assert_eq!(fs::read(install.join(LOADER)).unwrap(), b"newer, put in by hand");
        assert!(staged(&paths).is_none(), "and gone");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn newest_skips_drafts_and_prereleases() {
        let mut beta = release("v0.3.0-beta.1", &[]);
        beta.prerelease = true;
        let mut draft = release("v0.4.0", &[]);
        draft.draft = true;
        let list = vec![release("v0.1.0", &[]), release("v0.2.0", &[]), beta, draft];
        assert_eq!(newest(&list, false).unwrap().tag_name, "v0.2.0");
        assert_eq!(newest(&list, true).unwrap().tag_name, "v0.3.0-beta.1");
    }

    #[test]
    fn github_json_parses() {
        let json = r#"{"tag_name":"v0.2.0","name":"0.2.0","html_url":"https://github.com/x/y/releases/tag/v0.2.0","body":"Fixes","draft":false,"prerelease":false,"published_at":"2026-12-05T00:00:00Z","assets":[{"name":"endcord-phoenix-windows-x64.zip","browser_download_url":"https://github.com/x/y/releases/download/v0.2.0/a.zip","size":123,"content_type":"application/zip"}],"author":{"login":"x"}}"#;
        let release: Release = serde_json::from_str(json).unwrap();
        assert_eq!(release.version().unwrap().to_string(), "0.2.0");
        assert_eq!(release.windows_archive().unwrap().size, 123);
    }

    #[test]
    fn staging_keeps_only_our_files_and_applying_puts_them_in_place() {
        let paths = scratch("stage");
        let files = [(LOADER, "new dll"), (LAUNCHER, "new launcher"), ("endcord.exe", "retired panel"), ("evil.bat", "nope")]
            .map(|(name, bytes)| (name.to_owned(), bytes.as_bytes().to_vec()));
        let staged = stage(&paths, &files, "0.2.0", 7).unwrap();
        assert_eq!(staged.files, vec![LOADER.to_owned(), LAUNCHER.to_owned()]);
        assert_eq!(super::staged(&paths).unwrap().version, "0.2.0");
        assert!(!paths.staged().join("evil.bat").exists());

        let install = paths.root.join("install");
        fs::create_dir_all(&install).unwrap();
        fs::write(install.join(LOADER), b"old dll").unwrap();
        fs::write(install.join("endcord.exe"), b"old panel").unwrap();
        assert_eq!(apply_staged(&paths, &install, "0.1.0").unwrap().as_deref(), Some("0.2.0"));
        assert_eq!(fs::read(install.join(LOADER)).unwrap(), b"new dll");
        assert_eq!(fs::read(install.join(LAUNCHER)).unwrap(), b"new launcher");
        assert!(!install.join("endcord.exe").exists(), "the retired panel is removed");
        assert!(!install.join("evil.bat").exists());
        assert!(super::staged(&paths).is_none(), "the staged folder is gone once applied");
        assert_eq!(apply_staged(&paths, &install, "0.2.0").unwrap(), None, "nothing to apply twice");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn an_update_can_be_taken_back() {
        let paths = scratch("roll-back");
        let install = paths.root.join("install");
        fs::create_dir_all(&install).unwrap();
        fs::write(install.join(LOADER), b"0.1.0 dll").unwrap();
        fs::write(install.join(LAUNCHER), b"0.1.0 launcher").unwrap();
        assert!(previous(&paths).is_none());
        stage(&paths, &[(LOADER.into(), b"0.2.0 dll".to_vec()), (LAUNCHER.into(), b"0.2.0 launcher".to_vec())], "0.2.0", 1).unwrap();
        apply_staged(&paths, &install, "0.1.0").unwrap();
        assert_eq!(fs::read(install.join(LOADER)).unwrap(), b"0.2.0 dll");
        assert_eq!(previous(&paths).unwrap().version, "0.1.0");
        assert_eq!(previous(&paths).unwrap().replaced_by.as_deref(), Some("0.2.0"));
        assert_eq!(check_installed(&paths, &install, 5).unwrap().changed, None, "the files match what the update put in");
        fs::write(install.join(LAUNCHER), b"something else").unwrap();
        assert_eq!(check_installed(&paths, &install, 6).unwrap().changed.as_deref(), Some(LAUNCHER));
        assert_eq!(integrity(&paths).unwrap().checked_at, 6);
        fs::write(install.join(LAUNCHER), b"0.2.0 launcher").unwrap();
        // Every file different: put in by hand since, so the record goes rather than claim they changed
        let kept_installed = fs::read(paths.installed()).unwrap();
        fs::write(install.join(LOADER), b"by hand").unwrap();
        fs::write(install.join(LAUNCHER), b"by hand").unwrap();
        assert!(check_installed(&paths, &install, 8).is_none() && !paths.installed().exists() && integrity(&paths).is_none());
        fs::write(paths.installed(), kept_installed).unwrap();
        fs::write(install.join(LOADER), b"0.2.0 dll").unwrap();
        fs::write(install.join(LAUNCHER), b"0.2.0 launcher").unwrap();
        fs::write(paths.update_check(), b"{}").unwrap();
        assert_eq!(roll_back(&paths, &install).unwrap().as_deref(), Some("0.1.0"));
        assert_eq!(fs::read(install.join(LOADER)).unwrap(), b"0.1.0 dll");
        assert_eq!(fs::read(install.join(LAUNCHER)).unwrap(), b"0.1.0 launcher");
        assert!(previous(&paths).is_none(), "once");
        assert_eq!(roll_back(&paths, &install).unwrap(), None);
        assert!(!paths.update_check().exists(), "the check that offered it is gone");
        assert!(check_installed(&paths, &install, 7).is_none() && integrity(&paths).is_none(), "what's in now didn't come from an update");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn a_retried_update_keeps_the_copy_it_kept_first() {
        let paths = scratch("retry");
        let install = paths.root.join("install");
        fs::create_dir_all(&install).unwrap();
        fs::write(install.join(LOADER), b"0.1.0").unwrap();
        keep_previous(&paths, &install, "0.1.0", "0.2.0", &[LOADER.into()]).unwrap();
        fs::write(install.join(LOADER), b"half of 0.2.0").unwrap();
        keep_previous(&paths, &install, "0.1.0", "0.2.0", &[LOADER.into()]).unwrap();
        assert_eq!(fs::read(paths.previous().join(LOADER)).unwrap(), b"0.1.0");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn the_version_gone_back_from_is_skipped_however_it_is_written() {
        let config = Config { skip_version: Some("0.2.0".into()), ..Config::default() };
        assert!(is_skipped(&config, "v0.2.0") && is_skipped(&config, "0.2") && !is_skipped(&config, "0.2.1"));
        assert!(!is_skipped(&Config::default(), "0.2.0"));
    }

    #[test]
    fn an_update_without_the_loader_is_refused() {
        let paths = scratch("refuse");
        assert!(stage(&paths, &[(LAUNCHER.into(), b"launcher only".to_vec())], "0.2.0", 1).is_err());
        assert!(super::staged(&paths).is_none());
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn a_release_needs_the_loader_and_its_sums() {
        let full = compare("0.1.0", &release("v0.2.0", &[LOADER, LAUNCHER, "SHA256SUMS", "SHA256SUMS.sig", "endcord-phoenix-windows-x64.zip"]), 5);
        assert!(full.available && full.problem.is_none(), "{:?}", full.problem);
        assert_eq!(full.files.iter().map(|file| file.name.as_str()).collect::<Vec<_>>(), [LOADER, LAUNCHER]);
        let unsummed = compare("0.1.0", &release("v0.2.0", &[LOADER]), 5);
        assert_eq!(unsummed.problem.as_deref(), Some("v0.2.0 has no SHA256SUMS to check its files against"));
        let zip_only = compare("0.1.0", &release("v0.2.0", &["endcord-phoenix-windows-x64.zip", "SHA256SUMS"]), 5);
        assert_eq!(zip_only.problem.as_deref(), Some(format!("v0.2.0 has no {LOADER} to install").as_str()));
    }

    #[test]
    fn downloads_are_checked_against_the_sums() {
        let sums = parse_sums(&format!("{}  endcord.dll\n{} *endcord-launch.exe\nnot a line\n", sha256::hex(b"not a dll"), "AB".repeat(32)));
        assert_eq!(sums.len(), 2);
        assert_eq!(sums["endcord-launch.exe"], "ab".repeat(32), "star for binary mode, any case");
        assert!(verify("endcord.dll", b"not a dll", &sums).unwrap_err().contains("isn't a Windows binary"), "the right bytes, but no binary");
        assert!(verify("endcord.dll", b"other bytes", &sums).unwrap_err().contains("doesn't match"));
        assert!(verify("endcord-start.exe", b"x", &sums).unwrap_err().contains("doesn't list"));
    }

    #[test]
    fn repositories_are_owner_slash_name() {
        assert!(valid_repository("Endcord/Endcord"));
        assert!(valid_repository("Endcord/EndcordPhoenix"));
        assert!(valid_repository("a-b/c.d_e"));
        assert!(!valid_repository("Endcord"));
        assert!(!valid_repository("a/b/c"));
        assert!(!valid_repository("a/../b"), "three parts");
        assert!(!valid_repository("a/b c"));
        assert!(!valid_repository("/b"));
        assert!(!valid_repository("a/.."));
    }

    #[test]
    fn the_default_repository_is_used_when_none_or_invalid() {
        let mut config = Config::default();
        assert_eq!(repository(&config), DEFAULT_REPOSITORY);
        config.update_repository = Some("me/fork".into());
        assert_eq!(repository(&config), "me/fork");
        config.update_repository = Some("not valid".into());
        assert_eq!(repository(&config), DEFAULT_REPOSITORY);
        assert_eq!(DEFAULT_REPOSITORY, "rootpoii/EndcordPhoenix");
        for old in ["Endcord/Endcord", "rootpoii/EndcordPhoenix", "rootpoii/Endcord", "Endcord/EndcordPhoenix"] {
            config.update_repository = Some(old.into());
            assert_eq!(repository(&config), DEFAULT_REPOSITORY, "{old} means the default");
        }
    }

    #[test]
    fn a_check_round_trips() {
        let paths = scratch("check");
        let check = compare("0.1.0", &release("v0.2.0", &["endcord-windows.zip"]), 9);
        save_check(&paths, &check).unwrap();
        assert_eq!(load_check(&paths), Some(check));
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn a_reported_problem_is_on_the_updater_page() {
        let paths = scratch("problem");
        report_problem(&paths, "0.2.0", "Couldn't go back to the previous version: denied".into(), 9).unwrap();
        let check = load_check(&paths).unwrap();
        assert_eq!(check.problem.as_deref(), Some("Couldn't go back to the previous version: denied"));
        assert!(!check.available, "nothing is offered with it");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn sums_must_be_signed_once_there_is_a_key() {
        // A throwaway key, and OpenSSL's signature over these sums
        let key = "04255b34d8e0635fc12d885182897d17baa9c1ca9f178984ac2e3f2e34f7cce159cbe533fe5fc283bb575372507cd1f02ada50b5031a41a2ef24f5bdc80e47417b";
        let sums = b"abc123  endcord.dll\nmessage 1\n";
        let signature =
            "3046022100ef94cbc68210f3db977578094d62ecdccdc68fca277717a40f1a672515c71eb60221008f4f42e6cfab7158549e157336d7a44adfcb85d02e4980d640ad562336fc768d";
        let signature: Vec<u8> = (0..signature.len()).step_by(2).map(|at| u8::from_str_radix(&signature[at..at + 2], 16).unwrap()).collect();

        assert_eq!(check_signature(sums, None, &[]), Ok(()), "no keys yet, so nothing is required");
        assert_eq!(check_signature(sums, Some(&signature), &["04ff", key]), Ok(()), "the backup key may be the one that signed");
        assert!(check_signature(sums, None, &[key]).unwrap_err().contains("has no SHA256SUMS.sig"));
        assert!(check_signature(b"abc123  endcord.dll\nmessage 2\n", Some(&signature), &[key]).unwrap_err().contains("isn't signed by"));

        let release = release("v0.2.0", &[LOADER, "SHA256SUMS", "SHA256SUMS.sig"]);
        assert!(compare("0.1.0", &release, 5).signature.is_some_and(|asset| asset.name == SIGNATURE));
    }

    #[test]
    fn the_sums_name_their_release() {
        assert_eq!(sums_version("abc  endcord.dll\nversion v0.3.0\n"), Some("v0.3.0"));
        assert_eq!(sums_version("abc  endcord.dll\n"), None);
        assert_eq!(parse_sums("version v0.3.0\n").len(), 0, "the version line isn't a file");
    }

    #[test]
    fn an_update_that_never_started_is_spotted_but_not_one_that_did() {
        let paths = scratch("never-started");
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
        let keep = |kept_at: u64| {
            fs::create_dir_all(paths.previous()).unwrap();
            fs::write(paths.previous().join(LOADER), b"old").unwrap();
            let previous = Staged { version: "0.1.0".into(), files: vec![LOADER.into()], staged_at: kept_at, replaced_by: None };
            fs::write(paths.previous().join("update.json"), serde_json::to_vec(&previous).unwrap()).unwrap();
        };
        keep(now - 60_000);
        assert!(!never_started(&paths), "no start yet");
        for _ in 0..3 {
            crate::boot::begin(&paths);
        }
        assert!(!never_started(&paths), "three early ends, but plugins could still be the cause");
        assert!(crate::boot::begin(&paths).held, "so the next start holds them back");
        assert!(never_started(&paths), "and when that start ends early too, it's the release");

        crate::boot::confirm(&paths, Some(vec![]));
        for _ in 0..4 {
            crate::boot::begin(&paths);
        }
        assert!(!never_started(&paths), "it stayed up once since the update, so it's not the release");

        crate::boot::forget(&paths);
        _ = fs::remove_file(paths.last_good());
        for _ in 0..4 {
            crate::boot::begin(&paths);
        }
        keep(now + 60_000);
        assert!(!never_started(&paths), "the held start was before the update");
        _ = fs::remove_dir_all(&paths.root);
    }
}
