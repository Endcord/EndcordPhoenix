//! The crash guard's files. The loader notes a fault inside one of its features in `crash.json` as it happens. The next
//! start folds the note into `guard.json`, strikes per Discord build and feature, and a feature with a strike on the
//! running build stays off until the user turns it back on. A new build starts clean.
//!
//! ```text
//! { "<fingerprint>": { "<feature>": 1, "last": { "feature": "…", "code": "0xc0000005", "address": "Discord.exe+0x…", … } } }
//! ```

use std::collections::BTreeMap;
use std::fs;
use std::io;

use serde::{Deserialize, Serialize};

use crate::{Paths, without_bom, write_atomic};

/// A fault in Endcord's own code outside any feature. Shown, but turns nothing off.
pub const ENDCORD: &str = "endcord";
/// A skipped hook's problem in the status
pub const TURNED_OFF: &str = "turned off after a crash on this build";

/// `crash.json`, as the loader's exception handler writes it
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Crash {
    /// A feature id, or [`ENDCORD`]
    pub feature: String,
    /// The exception code, as `0xc0000005`
    pub code: String,
    /// `Discord.exe+0x…`, `endcord.dll+0x…`, or the bare address
    pub address: String,
    pub fingerprint: String,
    /// The Endcord version that crashed
    pub version: String,
    /// Unix seconds
    pub time: u64,
    pub pid: u32,
}

/// One build's strikes per feature, and its last crash
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Build {
    /// The Endcord version the strikes are from: a newer one may have fixed the crash, so it starts clean
    #[serde(skip_serializing_if = "String::is_empty")]
    pub version: String,
    #[serde(flatten)]
    pub strikes: BTreeMap<String, u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last: Option<Crash>,
}

/// `guard.json`: the builds that crashed, by fingerprint
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Guard {
    pub builds: BTreeMap<String, Build>,
}

/// A feature the guard keeps off, for the status
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Tripped {
    /// Its id in `guard.json`
    pub id: String,
    /// In plain words, for the Endcord page
    pub name: String,
}

impl Guard {
    /// The file on disk, or nothing when there is none or it doesn't parse
    pub fn load(paths: &Paths) -> Self {
        fs::read(paths.guard()).ok().and_then(|bytes| serde_json::from_slice(without_bom(&bytes)).ok()).unwrap_or_default()
    }

    /// Writes the file, or removes it when no build has a strike
    pub fn save(&self, paths: &Paths) -> io::Result<()> {
        if self.builds.is_empty() {
            return remove(&paths.guard());
        }
        let json = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        write_atomic(&paths.guard(), &json)
    }

    /// One more strike for the crash's feature on its build
    pub fn fold(&mut self, crash: Crash) {
        let build = self.builds.entry(crash.fingerprint.clone()).or_default();
        if build.version != crash.version {
            build.strikes.clear();
            build.version = crash.version.clone();
        }
        *build.strikes.entry(crash.feature.clone()).or_default() += 1;
        build.last = Some(crash);
    }

    pub fn strikes(&self, fingerprint: &str, feature: &str) -> u32 {
        self.builds.get(fingerprint).and_then(|build| build.strikes.get(feature)).copied().unwrap_or(0)
    }

    /// The features `fingerprint` keeps off: each with a strike, but [`ENDCORD`]
    pub fn tripped(&self, fingerprint: &str) -> Vec<String> {
        let Some(build) = self.builds.get(fingerprint) else { return Vec::new() };
        build.strikes.iter().filter(|(feature, strikes)| **strikes > 0 && *feature != ENDCORD).map(|(feature, _)| feature.clone()).collect()
    }

    /// Forgets `fingerprint`'s crashes when they happened under another Endcord version. Returns whether it did.
    pub fn forget_other_version(&mut self, fingerprint: &str, version: &str) -> bool {
        let older = self.builds.get(fingerprint).is_some_and(|build| build.version != version);
        older && self.builds.remove(fingerprint).is_some()
    }

    /// Forgets one build's crashes, or every build's. Returns whether there were any.
    pub fn reset(&mut self, fingerprint: Option<&str>) -> bool {
        match fingerprint {
            Some(fingerprint) => self.builds.remove(fingerprint).is_some(),
            None => !std::mem::take(&mut self.builds).is_empty(),
        }
    }
}

fn remove(path: &std::path::Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// `guard.json` with the last run's `crash.json` folded in, and that crash. The note is removed once the strike is saved.
pub fn fold_crash(paths: &Paths) -> (Guard, Option<Crash>) {
    let mut guard = Guard::load(paths);
    let Ok(bytes) = fs::read(paths.crash()) else { return (guard, None) };
    let crash = serde_json::from_slice::<Crash>(without_bom(&bytes)).ok().filter(|crash| !crash.feature.is_empty());
    if let Some(crash) = &crash {
        guard.fold(crash.clone());
        if guard.save(paths).is_err() {
            return (guard, Some(crash.clone()));
        }
    }
    _ = remove(&paths.crash());
    (guard, crash)
}

/// Removes `crash.json` when one of `pids` wrote it. Discord was still running when they were closed, so the fault was
/// handled.
pub fn forget_crash_of(paths: &Paths, pids: &[u32]) -> bool {
    let Ok(bytes) = fs::read(paths.crash()) else { return false };
    let ran = serde_json::from_slice::<Crash>(without_bom(&bytes)).is_ok_and(|crash| pids.contains(&crash.pid));
    ran && remove(&paths.crash()).is_ok()
}

/// Turns back on what crashes turned off on one build, or on every build. Returns whether anything was off.
pub fn turn_back_on(paths: &Paths, fingerprint: Option<&str>) -> io::Result<bool> {
    let mut guard = Guard::load(paths);
    if !guard.reset(fingerprint) {
        return Ok(false);
    }
    guard.save(paths)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> Paths {
        let root = std::env::temp_dir().join(format!("endcord-guard-{name}-{}", std::process::id()));
        _ = fs::remove_dir_all(&root);
        Paths::at(root)
    }

    #[test]
    fn a_newer_endcord_retries_what_an_older_one_turned_off() {
        let mut guard = Guard::default();
        guard.fold(Crash { version: "0.1.0".into(), ..crash("messages", "build-a") });
        assert!(!guard.forget_other_version("build-a", "0.1.0"));
        assert_eq!(guard.tripped("build-a"), ["messages"]);
        assert!(guard.forget_other_version("build-a", "0.2.0"));
        assert!(guard.tripped("build-a").is_empty());
        guard.fold(Crash { version: "0.1.0".into(), ..crash("typing", "build-a") });
        guard.fold(Crash { version: "0.2.0".into(), ..crash("voice", "build-a") });
        assert_eq!(guard.tripped("build-a"), ["voice"], "a crash under a newer version starts over");
    }

    fn crash(feature: &str, fingerprint: &str) -> Crash {
        Crash {
            feature: feature.into(),
            code: "0xc0000005".into(),
            address: "Discord.exe+0x1234".into(),
            fingerprint: fingerprint.into(),
            version: String::new(),
            time: 1_765_300_000,
            pid: 42,
        }
    }

    #[test]
    fn a_strike_trips_its_feature_on_its_build_only() {
        let mut guard = Guard::default();
        guard.fold(crash("messages", "build-a"));
        assert_eq!(guard.tripped("build-a"), ["messages"]);
        assert!(guard.tripped("build-b").is_empty(), "a new build starts clean");
        guard.fold(crash("messages", "build-a"));
        guard.fold(crash("pictures", "build-a"));
        assert_eq!(guard.strikes("build-a", "messages"), 2);
        assert_eq!(guard.tripped("build-a"), ["messages", "pictures"]);
        assert_eq!(guard.builds["build-a"].last.as_ref().unwrap().feature, "pictures", "the last crash is kept");
    }

    #[test]
    fn a_crash_in_endcord_itself_trips_nothing() {
        let mut guard = Guard::default();
        guard.fold(crash(ENDCORD, "build-a"));
        assert_eq!(guard.strikes("build-a", ENDCORD), 1);
        assert!(guard.tripped("build-a").is_empty());
    }

    #[test]
    fn reset_forgets_one_build_or_all() {
        let mut guard = Guard::default();
        guard.fold(crash("typing", "build-a"));
        guard.fold(crash("typing", "build-b"));
        assert!(guard.reset(Some("build-a")));
        assert!(!guard.reset(Some("build-a")), "nothing left to forget");
        assert_eq!(guard.tripped("build-b"), ["typing"]);
        assert!(guard.reset(None));
        assert!(guard.builds.is_empty() && !guard.reset(None));
    }

    #[test]
    fn the_file_keeps_strikes_beside_the_last_crash() {
        let mut guard = Guard::default();
        guard.fold(crash("gateway", "build-a"));
        let json: serde_json::Value = serde_json::to_value(&guard).unwrap();
        assert_eq!(json["build-a"]["gateway"], 1);
        assert_eq!(json["build-a"]["last"]["address"], "Discord.exe+0x1234");
        assert_eq!(serde_json::from_value::<Guard>(json).unwrap(), guard);
    }

    #[test]
    fn the_next_start_folds_the_note_and_removes_it() {
        let paths = scratch("fold");
        assert_eq!(fold_crash(&paths), (Guard::default(), None), "no note, nothing to do");
        fs::create_dir_all(&paths.root).unwrap();
        fs::write(paths.crash(), serde_json::to_vec(&crash("profiles", "build-a")).unwrap()).unwrap();
        let (guard, folded) = fold_crash(&paths);
        assert_eq!(folded.unwrap().feature, "profiles");
        assert_eq!(guard.tripped("build-a"), ["profiles"]);
        assert!(!paths.crash().exists());
        assert_eq!(Guard::load(&paths), guard, "the strike is saved");

        fs::write(paths.crash(), b"{\"feature\":\"pro").unwrap();
        assert_eq!(fold_crash(&paths).1, None, "a torn note is dropped");
        assert!(!paths.crash().exists());

        assert!(turn_back_on(&paths, Some("build-a")).unwrap());
        assert!(!paths.guard().exists(), "an empty guard leaves no file");
        assert!(!turn_back_on(&paths, None).unwrap());
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn a_note_from_a_discord_that_was_closed_while_running_is_dropped() {
        let paths = scratch("closed");
        fs::create_dir_all(&paths.root).unwrap();
        fs::write(paths.crash(), serde_json::to_vec(&crash("voice", "build-a")).unwrap()).unwrap();
        assert!(!forget_crash_of(&paths, &[7]));
        assert!(paths.crash().exists());
        assert!(forget_crash_of(&paths, &[7, 42]));
        assert!(!paths.crash().exists());
        _ = fs::remove_dir_all(&paths.root);
    }
}
