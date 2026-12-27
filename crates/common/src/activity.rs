//! Bounded, in-memory record of plugin network destinations for the Endcord Privacy page. Only a plugin id, host,
//! counts, byte total and last time are kept; URLs, queries, headers and content never reach this module.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// Enough to show every active plugin without letting a runaway script grow memory.
pub const MAX_ENTRIES: usize = 256;
const MAX_PLUGIN: usize = 64;
const MAX_HOST: usize = 253;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Counts {
    allowed: u64,
    blocked: u64,
    bytes: u64,
    last_at: u64,
}

/// One plugin-host pair as shown on the Privacy page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub plugin: String,
    pub host: String,
    pub allowed: u64,
    pub blocked: u64,
    pub bytes: u64,
    /// Unix seconds of the latest request
    pub last_at: u64,
}

static LOG: Mutex<BTreeMap<(String, String), Counts>> = Mutex::new(BTreeMap::new());

/// Tests that read or change the shared log take this first so they cannot clear each other's entries.
#[cfg(test)]
pub(crate) static TEST_LOCK: Mutex<()> = Mutex::new(());

fn plugin_name(name: &str) -> String {
    if !name.is_empty() && name.len() <= MAX_PLUGIN && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')) {
        name.to_owned()
    } else {
        "unknown".into()
    }
}

fn host_name(host: &str) -> String {
    if host.is_empty() || host.len() > MAX_HOST {
        return "invalid".into();
    }
    let lower = host.to_ascii_lowercase();
    if lower.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_')) { lower } else { "invalid".into() }
}

fn now_seconds() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

fn record(plugin: &str, host: &str, allowed: bool, bytes: usize) {
    let key = (plugin_name(plugin), host_name(host));
    let mut log = LOG.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let counts = if log.contains_key(&key) {
        log.get_mut(&key).expect("checked above")
    } else if log.len() < MAX_ENTRIES {
        log.entry(key).or_default()
    } else {
        return;
    };
    if allowed {
        counts.allowed = counts.allowed.saturating_add(1);
        counts.bytes = counts.bytes.saturating_add(u64::try_from(bytes).unwrap_or(u64::MAX));
    } else {
        counts.blocked = counts.blocked.saturating_add(1);
    }
    counts.last_at = now_seconds();
}

/// Counts a request that was allowed to leave after the plugin's destination checks passed.
pub fn record_allowed(plugin: &str, host: &str, bytes: usize) {
    record(plugin, host, true, bytes);
}

/// Counts a request rejected by offline mode, a plugin host grant or an invalid HTTPS destination.
pub fn record_blocked(plugin: &str, host: &str) {
    record(plugin, host, false, 0);
}

/// Forget everything recorded since Discord started.
pub fn clear() {
    LOG.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clear();
}

/// Snapshot sorted by plugin and host. The snapshot cannot change the live counters.
pub fn entries() -> Vec<Entry> {
    LOG.lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .iter()
        .map(|((plugin, host), counts)| Entry {
            plugin: plugin.clone(),
            host: host.clone(),
            allowed: counts.allowed,
            blocked: counts.blocked,
            bytes: counts.bytes,
            last_at: counts.last_at,
        })
        .collect()
}

/// Compact byte count for the page, never the transferred content.
pub fn format_bytes(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * 1024;
    if bytes < KIB {
        format!("{bytes} B")
    } else if bytes < MIB {
        format!("{:.1} KiB", bytes as f64 / KIB as f64)
    } else {
        format!("{:.1} MiB", bytes as f64 / MIB as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_are_bounded_and_never_store_urls() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        clear();
        record_allowed("clear-urls", "RAW.githubusercontent.com/path?token=secret", 2048);
        let found = entries();
        assert_eq!(found.len(), 1, "a URL path is refused, not stored");
        assert_eq!(found[0].plugin, "clear-urls");
        assert_eq!(found[0].host, "invalid");
        clear();
        record_allowed("clear-urls", "raw.githubusercontent.com", 1024);
        record_allowed("clear-urls", "RAW.GITHUBUSERCONTENT.COM", 1024);
        record_blocked("clear-urls", "raw.githubusercontent.com");
        let found = entries();
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].allowed, found[0].blocked, found[0].bytes), (2, 1, 2048));
        assert_eq!(found[0].host, "raw.githubusercontent.com");
        assert!(found[0].last_at > 0);
        for index in 0..MAX_ENTRIES + 20 {
            record_blocked(&format!("plugin-{index}"), &format!("host{index}.example"));
        }
        assert_eq!(entries().len(), MAX_ENTRIES);
        clear();
        assert!(entries().is_empty());
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2.0 KiB");
        assert_eq!(format_bytes(2 * 1024 * 1024), "2.0 MiB");
    }
}
