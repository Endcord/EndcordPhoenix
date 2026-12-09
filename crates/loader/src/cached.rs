//! A function found once per Discord build and kept in the cache with its first bytes, so the next start checks those
//! bytes and the exception table instead of searching again.

use endcord_common::{Paths, write_atomic};
use endcord_sigscan::{Function, Image};
use serde::{Deserialize, Serialize};

/// Bytes kept to check against the code
const HEAD: usize = 16;

#[derive(Serialize, Deserialize)]
struct Cached {
    begin: u32,
    end: u32,
    head: String,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `name`'s function on this build: from `cache\<name>-<fingerprint>.json` when its bytes and bounds still match,
/// else from `derive`, then cached
pub fn function(
    image: &Image<'_>,
    paths: &Paths,
    name: &str,
    fingerprint: &str,
    derive: impl FnOnce() -> Result<Function, String>,
) -> Result<Function, String> {
    let cache = paths.cache().join(format!("{name}-{fingerprint}.json"));
    if let Some(cached) = std::fs::read(&cache).ok().and_then(|bytes| serde_json::from_slice::<Cached>(&bytes).ok())
        && image.read(cached.begin, HEAD).is_some_and(|bytes| hex(bytes) == cached.head)
        && let Some(function) = image.function_containing(cached.begin).filter(|function| function.begin == cached.begin && function.end == cached.end)
    {
        return Ok(function);
    }
    let function = derive()?;
    let head = image.read(function.begin, HEAD).map(hex).ok_or_else(|| format!("{name}'s code isn't readable"))?;
    if let Ok(json) = serde_json::to_vec(&Cached { begin: function.begin, end: function.end, head }) {
        _ = write_atomic(&cache, &json);
    }
    Ok(function)
}
