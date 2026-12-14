//! Finds the functions the loader hooks in Discord's in-memory image. Results are cached per build fingerprint with each
//! function's first bytes, and a cache that doesn't match memory is ignored. Gate locators are optional: a build where
//! one misses still runs the plugin engine, and only that gate patch stays off.

use std::fs;
use std::path::Path;
use std::time::Instant;

use endcord_common::{LocatorStatus, write_atomic};
use endcord_sigscan::{Function, Image, Manifest, Outcome, Resolved, XrefIndex};
use serde::{Deserialize, Serialize};

pub const MANIFEST: &str = include_str!("../../../manifests/phoenix.json");

/// Bytes per function kept in the cache to check against memory
const HEAD: usize = 32;

/// A manifest name and the function it resolved to
type NamedFunctions = Vec<(String, Function)>;

#[derive(Debug, Clone)]
pub struct Located {
    pub functions: NamedFunctions,
    /// The optional gate patches. A miss here costs the gate, not the plugin engine.
    pub gates: NamedFunctions,
    pub statuses: Vec<LocatorStatus>,
    pub gate_statuses: Vec<LocatorStatus>,
    pub from_cache: bool,
    pub millis: u64,
}

#[derive(Serialize, Deserialize)]
struct Cached {
    manifest: String,
    functions: Vec<CachedFunction>,
    #[serde(default)]
    gates: Vec<CachedFunction>,
}

#[derive(Serialize, Deserialize)]
struct CachedFunction {
    name: String,
    begin: u32,
    end: u32,
    head: String,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// FNV-1a: stable across builds of Endcord, unlike `DefaultHasher`
fn fnv(text: &str) -> String {
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| (hash ^ byte as u64).wrapping_mul(0x100_0000_01b3));
    format!("{hash:016x}")
}

/// The PE header's link time, size of image and checksum. Discord rebuilds the exe for every release, so two builds
/// never share all three.
pub fn fingerprint(image: &[u8]) -> Option<String> {
    let at = |offset: usize| image.get(offset..offset + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let pe = at(0x3c)? as usize;
    let stamp = at(pe + 8)?;
    let size = at(pe + 24 + 56)?;
    let checksum = at(pe + 24 + 64)?;
    Some(format!("{stamp:08x}-{size:08x}-{checksum:08x}"))
}

/// Reads the GNU build ID from a 64-bit little-endian ELF's `PT_NOTE` program headers (`NT_GNU_BUILD_ID = 3`),
/// avoiding hashing a 400+ MB executable on every start.
fn elf_build_id(file: &[u8]) -> Option<String> {
    if file.len() < 64 || !file.starts_with(b"\x7fELF") || file[4] != 2 || file[5] != 1 {
        return None;
    }
    let u16_at = |o: usize| file.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |o: usize| file.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let u64_at = |o: usize| file.get(o..o + 8).map(|b| u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]));

    let phoff = usize::try_from(u64_at(32)?).ok()?;
    let phentsize = usize::from(u16_at(54)?);
    let phnum = usize::from(u16_at(56)?);
    if phentsize < 56 || phnum == 0 {
        return None;
    }
    const PT_NOTE: u32 = 4;
    const NT_GNU_BUILD_ID: u32 = 3;
    for idx in 0..phnum {
        let ph = phoff.checked_add(idx.checked_mul(phentsize)?)?;
        if u32_at(ph)? != PT_NOTE {
            continue;
        }
        let off = usize::try_from(u64_at(ph + 8)?).ok()?;
        let filesz = usize::try_from(u64_at(ph + 32)?).ok()?;
        let end = off.checked_add(filesz)?;
        let mut cur = off;
        while cur + 12 <= end && cur + 12 <= file.len() {
            let namesz = u32_at(cur)? as usize;
            let descsz = u32_at(cur + 4)? as usize;
            let ntype = u32_at(cur + 8)?;
            let name_start = cur + 12;
            let desc_start = name_start.checked_add((namesz + 3) & !3)?;
            let desc_end = desc_start.checked_add(descsz)?;
            let next = desc_start.checked_add((descsz + 3) & !3)?;
            if desc_end > end || desc_end > file.len() {
                break;
            }
            if ntype == NT_GNU_BUILD_ID && file.get(name_start..name_start + namesz) == Some(b"GNU\0") && descsz >= 12 {
                return Some(hex(&file[desc_start..desc_end.min(desc_start + 12)]));
            }
            if next <= cur {
                break;
            }
            cur = next;
        }
    }
    None
}

/// [`fingerprint`] for a PE file. ELF reads `NT_GNU_BUILD_ID` from `PT_NOTE` (instant); other binaries fall back to
/// the start of the file's SHA-256.
pub fn file_fingerprint(file: &[u8]) -> String {
    if file.starts_with(b"MZ")
        && let Some(fingerprint) = fingerprint(file)
    {
        return fingerprint;
    }
    if let Some(id) = elf_build_id(file) {
        return id;
    }
    endcord_common::sha256::hex(file)[..24].to_owned()
}

fn read_cache(path: &Path, manifest_hash: &str, image: &Image<'_>) -> Option<(NamedFunctions, NamedFunctions)> {
    let cached: Cached = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    if cached.manifest != manifest_hash {
        return None;
    }
    Some((read_cached(cached.functions, image)?, read_cached(cached.gates, image)?))
}

fn read_cached(entries: Vec<CachedFunction>, image: &Image<'_>) -> Option<NamedFunctions> {
    entries
        .into_iter()
        .map(|entry| {
            let head = image.read(entry.begin, HEAD)?;
            // The bounds were guessed unless the exception table lists a function starting here
            let guessed = image.function_containing(entry.begin).is_none_or(|function| function.guessed || function.begin != entry.begin);
            (hex(head) == entry.head).then_some((entry.name, Function { begin: entry.begin, end: entry.end, guessed }))
        })
        .collect()
}

fn write_cached(functions: &[(String, Function)], image: &Image<'_>) -> Option<Vec<CachedFunction>> {
    functions
        .iter()
        .map(|(name, function)| {
            Some(CachedFunction { name: name.clone(), begin: function.begin, end: function.end, head: hex(image.read(function.begin, HEAD)?) })
        })
        .collect()
}

/// Resolves the manifest against `image`, from the cache when it holds this build. Err carries what failed: the gate.
pub fn locate(image: &Image<'_>, cache_dir: &Path, fingerprint: &str) -> Result<Located, Located> {
    let started = Instant::now();
    let manifest = Manifest::parse(MANIFEST).expect("the manifest is checked by the tests");
    // The version too: an Endcord update can find what an older one missed, with the same manifest
    let manifest_hash = fnv(&format!("{MANIFEST}{}", env!("CARGO_PKG_VERSION")));
    let cache = cache_dir.join(format!("{fingerprint}.json"));

    // A build where some locator missed is cached too, so it isn't scanned again on every start while Discord waits
    if let Some((functions, gates)) = read_cache(&cache, &manifest_hash, image) {
        let statuses = manifest
            .locators
            .iter()
            .map(|locator| match functions.iter().find(|(name, _)| *name == locator.name) {
                Some((name, function)) => found(name, function),
                None => missing(&locator.name, "nothing in this build matches"),
            })
            .collect();
        let gate_statuses = gate_statuses(&manifest, &gates);
        let complete = functions.len() == manifest.locators.len();
        let located = Located { functions, gates, statuses, gate_statuses, from_cache: true, millis: started.elapsed().as_millis() as u64 };
        return if complete { Ok(located) } else { Err(located) };
    }

    let index = XrefIndex::build(image);
    let table = image.str_table();
    let resolved = manifest.resolve(image, &index, &table);
    let statuses: Vec<LocatorStatus> = resolved.iter().map(status).collect();
    let functions: Vec<(String, Function)> =
        resolved.iter().filter_map(|entry| entry.outcome.found().map(|function| (entry.name.to_owned(), function))).collect();
    let resolved_gates = manifest.resolve_gates(image, &index, &table, &resolved);
    let gate_statuses: Vec<LocatorStatus> = resolved_gates.iter().map(status).collect();
    let gates: Vec<(String, Function)> =
        resolved_gates.iter().filter_map(|entry| entry.outcome.found().map(|function| (entry.name.to_owned(), function))).collect();
    let millis = started.elapsed().as_millis() as u64;
    let located = Located { functions, gates, statuses, gate_statuses, from_cache: false, millis };
    if let Some(functions) = write_cached(&located.functions, image)
        && let Some(gates) = write_cached(&located.gates, image)
    {
        let cached = Cached { manifest: manifest_hash, functions, gates };
        if let Ok(json) = serde_json::to_vec_pretty(&cached) {
            _ = write_atomic(&cache, &json);
        }
    }
    if located.functions.len() == manifest.locators.len() { Ok(located) } else { Err(located) }
}

fn status(entry: &Resolved<'_>) -> LocatorStatus {
    match &entry.outcome {
        Outcome::Found(function) => found(entry.name, function),
        Outcome::None => missing(entry.name, "nothing in this build matches"),
        Outcome::Empty => missing(entry.name, "the locator has no constraints"),
        Outcome::Many(hits) => missing(entry.name, &format!("{} functions match, so none is trusted", hits.len())),
        Outcome::Dependency(caller) => missing(entry.name, &format!("it needs {caller}, which didn't resolve")),
    }
}

/// The gate statuses for a cache hit, where a gate that is absent didn't resolve on the scan that wrote the cache
fn gate_statuses(manifest: &Manifest, gates: &[(String, Function)]) -> Vec<LocatorStatus> {
    manifest
        .gates
        .iter()
        .map(|gate| match gates.iter().find(|(name, _)| name == &gate.name) {
            Some((name, function)) => found(name, function),
            None => missing(&gate.name, "nothing in this build matches"),
        })
        .collect()
}

fn found(name: &str, function: &Function) -> LocatorStatus {
    LocatorStatus { name: name.into(), found: Some(format!("{:#x}..{:#x}", function.begin, function.end)), problem: None }
}

fn missing(name: &str, why: &str) -> LocatorStatus {
    LocatorStatus { name: name.into(), found: None, problem: Some(why.into()) }
}

/// The image's xref index and `&str` table, built on first use. Never built when the sidebar map comes from cache.
pub struct LazyIndex<'i, 'a> {
    image: &'i Image<'a>,
    cell: std::sync::OnceLock<(XrefIndex, Vec<endcord_sigscan::StrRef>)>,
}

impl<'i, 'a> LazyIndex<'i, 'a> {
    pub fn new(image: &'i Image<'a>) -> Self {
        Self { image, cell: std::sync::OnceLock::new() }
    }

    pub fn image(&self) -> &'i Image<'a> {
        self.image
    }

    pub fn get(&self) -> (&XrefIndex, &[endcord_sigscan::StrRef]) {
        let (index, table) = self.cell.get_or_init(|| (XrefIndex::build(self.image), self.image.str_table()));
        (index, table)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn the_manifest_parses_and_every_locator_has_a_constraint() {
        let manifest = Manifest::parse(MANIFEST).unwrap();
        assert!(manifest.locators.iter().any(|locator| locator.name == "gateway.frame"));
        assert!(manifest.gates.iter().any(|locator| locator.name == "client.access.read"));
        for locator in manifest.locators.iter().chain(&manifest.gates) {
            assert!(
                !locator.uses_str.is_empty() || !locator.uses_string.is_empty() || locator.in_file.is_some() || locator.via_stub.is_some(),
                "{} matches nothing",
                locator.name
            );
        }
    }

    #[test]
    fn every_via_stub_names_a_locator_that_resolves_before_it() {
        let manifest = Manifest::parse(MANIFEST).unwrap();
        let mut known = BTreeSet::new();
        for locator in manifest.locators.iter().chain(&manifest.gates) {
            if let Some(stub) = &locator.via_stub {
                assert!(known.contains(stub.caller.as_str()), "{} needs {} before it", locator.name, stub.caller);
            }
            known.insert(locator.name.as_str());
        }
    }

    #[test]
    fn fingerprints_read_the_pe_header() {
        let mut image = vec![0u8; 0x200];
        image[0x3c] = 0x80;
        image[0x88..0x8c].copy_from_slice(&0x1122_3344u32.to_le_bytes());
        image[0x80 + 24 + 56..0x80 + 24 + 60].copy_from_slice(&0x1000u32.to_le_bytes());
        image[0x80 + 24 + 64..0x80 + 24 + 68].copy_from_slice(&0xabcdu32.to_le_bytes());
        assert_eq!(fingerprint(&image).as_deref(), Some("11223344-00001000-0000abcd"));
        assert_eq!(fingerprint(&[0u8; 8]), None);
        image[..2].copy_from_slice(b"MZ");
        assert_eq!(file_fingerprint(&image), "11223344-00001000-0000abcd");
        assert_eq!(file_fingerprint(b"\x7fELF"), &endcord_common::sha256::hex(b"\x7fELF")[..24]);
    }
}
