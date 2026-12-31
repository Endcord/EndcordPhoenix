//! Starts a stand-in for Discord with the real loader preloaded. It must report from inside, hook nothing, and leave
//! the program running.
#![cfg(unix)]

use std::path::PathBuf;
use std::time::Duration;

use endcord_common::{LOADER_FILE, Paths, REPORT_ONLY};
use endcord_launcher::{Preload, spawn, wait_for_status};

/// The workspace's build output, with the loader and the examples
fn build_dir() -> PathBuf {
    let target = option_env!("CARGO_TARGET_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"));
    target.join(if cfg!(debug_assertions) { "debug" } else { "release" })
}

#[test]
fn the_loader_reports_from_inside_and_hooks_nothing() {
    let library = std::path::absolute(build_dir().join(LOADER_FILE)).unwrap();
    let exe = std::path::absolute(build_dir().join("examples").join("target_app")).unwrap();
    assert!(library.is_file(), "{} wasn't built: run cargo build --workspace --all-targets", library.display());
    assert!(exe.is_file(), "{} wasn't built", exe.display());

    let home = std::env::temp_dir().join(format!("endcord-preload-{}", std::process::id()));
    _ = std::fs::remove_dir_all(&home);
    let args = ["30000".to_owned()];
    let mut child = spawn(&Preload { exe: &exe, library: &library, home: Some(&home), args: &args }).unwrap();
    let status = wait_for_status(&Paths::at(&home), &mut child, Duration::from_secs(60));
    let alive = child.try_wait().unwrap().is_none();
    _ = child.kill();
    _ = child.wait();

    let status = status.expect("the loader wrote its status");
    assert_eq!(status.state, REPORT_ONLY);
    let problem = status.problem.unwrap();
    assert!(problem.starts_with("report only") || problem.contains("no hooks installed"), "{problem}");
    // Linux x86-64 scans for native locators; reporting unavailable hooks is not installing them.
    assert!(status.hooks.iter().all(|hook| !hook.active), "nothing was hooked");
    assert!(status.discord.path.ends_with("target_app"), "{}", status.discord.path);
    assert!(alive, "the program kept running");
    let log = std::fs::read_to_string(Paths::at(&home).log()).unwrap();
    assert!(log.contains("hooks aren't measured") || log.contains("located 0 of"));
    _ = std::fs::remove_dir_all(&home);
}
