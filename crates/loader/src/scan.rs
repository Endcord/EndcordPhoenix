//! Finding the functions the loader hooks, in the Discord image as it sits in memory.
//!
//! The manifest is resolved once per Discord build. The answer is cached under the build's fingerprint with the first
//! bytes of each function, so the next start of the same build skips the scan, and a cache that doesn't match what is
//! in memory is ignored rather than trusted.

use std::fs;
use std::path::Path;
use std::time::Instant;

use endcord_common::{LocatorStatus, write_atomic};
use endcord_sigscan::{Function, Image, Manifest, Outcome, XrefIndex};
use serde::{Deserialize, Serialize};

pub const MANIFEST: &str = include_str!("../../../manifests/phoenix.json");

/// How many bytes of each function the cache keeps to check it against memory
const HEAD: usize = 32;

#[derive(Debug, Clone)]
pub struct Located {
    pub functions: Vec<(String, Function)>,
    pub statuses: Vec<LocatorStatus>,
    pub from_cache: bool,
    pub millis: u64,
}

#[derive(Serialize, Deserialize)]
struct Cached {
    manifest: String,
    functions: Vec<CachedFunction>,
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

fn read_cache(path: &Path, manifest_hash: &str, image: &Image<'_>) -> Option<Vec<(String, Function)>> {
    let cached: Cached = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    if cached.manifest != manifest_hash {
        return None;
    }
    cached
        .functions
        .into_iter()
        .map(|entry| {
            let head = image.read(entry.begin, HEAD)?;
            (hex(head) == entry.head).then_some((entry.name, Function { begin: entry.begin, end: entry.end, guessed: false }))
        })
        .collect()
}

/// Resolves the manifest against `image`, from the cache when it holds this build. Err carries what failed: the gate.
pub fn locate(image: &Image<'_>, cache_dir: &Path, fingerprint: &str) -> Result<Located, Located> {
    let started = Instant::now();
    let manifest = Manifest::parse(MANIFEST).expect("the manifest is checked by the tests");
    let manifest_hash = fnv(MANIFEST);
    let cache = cache_dir.join(format!("{fingerprint}.json"));

    if let Some(functions) = read_cache(&cache, &manifest_hash, image)
        && functions.len() == manifest.locators.len()
    {
        let statuses = functions.iter().map(|(name, function)| found(name, function)).collect();
        return Ok(Located { functions, statuses, from_cache: true, millis: started.elapsed().as_millis() as u64 });
    }

    let index = XrefIndex::build(image);
    let table = image.str_table();
    let resolved = manifest.resolve(image, &index, &table);
    let statuses: Vec<LocatorStatus> = resolved
        .iter()
        .map(|entry| match &entry.outcome {
            Outcome::Found(function) => found(entry.name, function),
            Outcome::None => missing(entry.name, "nothing in this build matches"),
            Outcome::Empty => missing(entry.name, "the locator has no constraints"),
            Outcome::Many(hits) => missing(entry.name, &format!("{} functions match, so none is trusted", hits.len())),
        })
        .collect();
    let functions: Vec<(String, Function)> =
        resolved.iter().filter_map(|entry| entry.outcome.found().map(|function| (entry.name.to_owned(), function))).collect();
    let millis = started.elapsed().as_millis() as u64;
    let located = Located { functions, statuses, from_cache: false, millis };
    if located.functions.len() != manifest.locators.len() {
        return Err(located);
    }

    let cached = Cached {
        manifest: manifest_hash,
        functions: located
            .functions
            .iter()
            .filter_map(|(name, function)| {
                Some(CachedFunction { name: name.clone(), begin: function.begin, end: function.end, head: hex(image.read(function.begin, HEAD)?) })
            })
            .collect(),
    };
    if let Ok(json) = serde_json::to_vec_pretty(&cached) {
        _ = write_atomic(&cache, &json);
    }
    Ok(located)
}

fn found(name: &str, function: &Function) -> LocatorStatus {
    LocatorStatus { name: name.into(), found: Some(format!("{:#x}..{:#x}", function.begin, function.end)), problem: None }
}

fn missing(name: &str, why: &str) -> LocatorStatus {
    LocatorStatus { name: name.into(), found: None, problem: Some(why.into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_parses_and_every_locator_has_a_constraint() {
        let manifest = Manifest::parse(MANIFEST).unwrap();
        assert!(manifest.locators.iter().any(|locator| locator.name == "gateway.frame"));
        for locator in &manifest.locators {
            assert!(!locator.uses_str.is_empty() || !locator.uses_string.is_empty() || locator.in_file.is_some(), "{} matches nothing", locator.name);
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
    }
}
