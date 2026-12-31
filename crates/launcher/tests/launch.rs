//! Launches a stand-in for Discord with the real loader. The gate must refuse it, yet the whole path (suspend, inject,
//! init, resume) runs, the status says why, and the program keeps running.
#![cfg(windows)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use endcord_common::{Paths, Status};
use endcord_launcher::{Init, Launch, launch, running};

/// The workspace's build output, with `endcord.dll` and the examples
fn build_dir() -> PathBuf {
    let target = option_env!("CARGO_TARGET_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"));
    target.join(if cfg!(debug_assertions) { "debug" } else { "release" })
}

#[test]
fn the_loader_gets_in_refuses_a_stranger_and_the_program_still_runs() {
    let dll = build_dir().join("endcord.dll");
    let exe = build_dir().join("examples").join("target_app.exe");
    assert!(dll.is_file(), "{} wasn't built: run cargo test --workspace", dll.display());
    assert!(exe.is_file(), "{} wasn't built", exe.display());

    let home = std::env::temp_dir().join(format!("endcord-launch-{}", std::process::id()));
    _ = std::fs::remove_dir_all(&home);
    let launched = launch(&Launch { exe: &exe, dll: &dll, home: Some(&home), args: &[], init_timeout: Duration::from_secs(30), dry_run: false }).unwrap();
    assert_eq!(launched.init, Init::Refused, "a program that isn't Discord must be refused");
    assert!(running(&exe).contains(&launched.pid), "it was resumed and runs");

    let status = Status::load(&Paths::at(&home)).expect("the loader wrote its status");
    assert_eq!(status.pid, launched.pid);
    assert_eq!(status.state, "refused");
    assert!(status.problem.unwrap().contains("gateway.frame"));
    assert!(status.hooks.iter().all(|hook| !hook.active), "nothing was hooked");
    let log = std::fs::read_to_string(Paths::at(&home).log()).unwrap();
    assert!(log.contains("hooking nothing"));

    let deadline = Instant::now() + Duration::from_secs(10);
    while running(&exe).contains(&launched.pid) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!running(&exe).contains(&launched.pid), "it ran to its end");
    _ = std::fs::remove_dir_all(&home);
}
