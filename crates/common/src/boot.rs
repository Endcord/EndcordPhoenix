//! Starts that end early. The loader writes `starting.json` when Discord starts and removes it once Discord has stayed
//! up for [`HEALTHY_AFTER`] or exits normally, so a file still there at the next start means that one crashed, hung
//! and was killed, or closed some other way that wasn't an exit. After [`HELD_AFTER`] such starts in a row, one start
//! runs with every plugin off, and the plugins turned on since the last start that stayed up are named.

use std::fs;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::{Paths, write_atomic};

/// How long Discord has to stay up for a start to count as a good one
pub const HEALTHY_AFTER: Duration = Duration::from_secs(30);
/// Starts in a row that end early before one runs with plugins off
pub const HELD_AFTER: u32 = 3;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Starting {
    /// Early ends before the start that wrote this
    failed: u32,
    /// Unix milliseconds of the first start in this run of early ends
    since: u64,
    /// Written by a start that ran with plugins held back
    held: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct LastGood {
    plugins: Vec<String>,
}

/// What [`begin`] decided for this start
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Start {
    /// Starts in a row before this one that ended early
    pub failed: u32,
    /// Plugins stay off this time
    pub held: bool,
}

/// Counts the start that is beginning. A start with plugins held back counts from zero again, so the next one is
/// normal whatever happens to it.
pub fn begin(paths: &Paths) -> Start {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64);
    let (failed, since) = match early_ends(paths) {
        Some((failed, since)) => (failed, since),
        None => (0, now),
    };
    let held = failed >= HELD_AFTER;
    let note = Starting { failed: if held { 0 } else { failed }, since: if held { now } else { since }, held };
    if let Ok(json) = serde_json::to_vec(&note) {
        _ = write_atomic(&paths.starting(), &json);
    }
    Start { failed, held }
}

/// How many starts in a row have ended early, counting the last one, and since when (Unix milliseconds). None when the
/// last start ended well.
pub fn early_ends(paths: &Paths) -> Option<(u32, u64)> {
    let bytes = fs::read(paths.starting()).ok()?;
    Some(match serde_json::from_slice::<Starting>(&bytes) {
        Ok(starting) => (starting.failed + 1, starting.since),
        Err(_) => (1, 0),
    })
}

/// When the last start ran with plugins held back and still ended early, when that start was (Unix milliseconds). Then
/// plugins aren't the cause.
pub fn held_start_ended_early(paths: &Paths) -> Option<u64> {
    let starting: Starting = serde_json::from_slice(&fs::read(paths.starting()).ok()?).ok()?;
    starting.held.then_some(starting.since)
}

/// When the last start that stayed up was, in Unix milliseconds
pub fn last_good_at(paths: &Paths) -> Option<u64> {
    let modified = fs::metadata(paths.last_good()).and_then(|meta| meta.modified()).ok()?;
    Some(modified.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64)
}

/// Discord stayed up: the start was a good one. `plugins` are the ones running, kept to name suspects later; None
/// leaves the last list alone (a start with plugins held back says nothing about them).
pub fn confirm(paths: &Paths, plugins: Option<Vec<String>>) {
    _ = fs::remove_file(paths.starting());
    if let Some(plugins) = plugins
        && let Ok(json) = serde_json::to_vec_pretty(&LastGood { plugins })
    {
        _ = write_atomic(&paths.last_good(), &json);
    }
}

/// Discord was closed on purpose (by the launcher, to restart it), so its start didn't end early
pub fn forget(paths: &Paths) {
    _ = fs::remove_file(paths.starting());
}

/// The plugins in `on` that weren't running at the last good start. Empty when no start has been good yet.
pub fn suspects(paths: &Paths, on: &[String]) -> Vec<String> {
    let Some(last) = fs::read(paths.last_good()).ok().and_then(|bytes| serde_json::from_slice::<LastGood>(&bytes).ok()) else {
        return Vec::new();
    };
    on.iter().filter(|id| !last.plugins.contains(id)).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> Paths {
        let root = std::env::temp_dir().join(format!("endcord-boot-{name}-{}", std::process::id()));
        _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Paths::at(&root)
    }

    #[test]
    fn plugins_are_held_back_after_three_early_ends_then_the_count_starts_over() {
        let paths = scratch("count");
        assert_eq!(begin(&paths), Start { failed: 0, held: false });
        assert_eq!(begin(&paths), Start { failed: 1, held: false });
        assert_eq!(begin(&paths), Start { failed: 2, held: false });
        assert_eq!(begin(&paths), Start { failed: 3, held: true });
        assert_eq!(begin(&paths), Start { failed: 1, held: false }, "the held start ended early too, and counts as one");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn a_good_start_or_a_closed_discord_clears_the_count() {
        let paths = scratch("clear");
        begin(&paths);
        begin(&paths);
        confirm(&paths, Some(vec!["a".into()]));
        assert_eq!(begin(&paths).failed, 0);
        begin(&paths);
        forget(&paths);
        assert_eq!(begin(&paths).failed, 0);
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn suspects_are_the_plugins_turned_on_since_the_last_good_start() {
        let paths = scratch("suspects");
        let on = vec!["a".to_owned(), "b".to_owned()];
        assert!(suspects(&paths, &on).is_empty(), "no good start yet, so no one to suspect");
        confirm(&paths, Some(vec!["a".into()]));
        assert_eq!(suspects(&paths, &on), ["b"]);
        confirm(&paths, None);
        assert_eq!(suspects(&paths, &on), ["b"], "a held start keeps the last list");
        _ = fs::remove_dir_all(&paths.root);
    }
}
