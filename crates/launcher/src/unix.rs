//! Linux and macOS: Discord starts with the loader added to its preload list. Nothing is injected into a running
//! process, and the loader there only reports, so this waits for its `status.json` instead of an init call.

use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use endcord_common::{HOME_VARIABLE, PRELOAD, Paths, Status, preload_with};

use crate::Error;

/// Why Endcord can't start in Discord on macOS, printed by the launcher there
pub const HARDENED_RUNTIME: &str = "Discord Phoenix on macOS is signed with the hardened runtime, so macOS ignores DYLD_INSERT_LIBRARIES \
for it and starts it without Endcord. Endcord doesn't re-sign or modify Discord, so it can't start there yet. A build signed \
without the hardened runtime, or one that allows DYLD environment variables, can still be started with --exe.";

#[derive(Debug, Clone)]
pub struct Preload<'a> {
    pub exe: &'a Path,
    /// Absolute, since Discord runs from its own folder
    pub library: &'a Path,
    /// Passed to Discord as `ENDCORD_HOME`, else the loader's default
    pub home: Option<&'a Path>,
    pub args: &'a [String],
}

/// Starts Discord with the loader last in the preload list, after whatever the user already preloads
pub fn spawn(preload: &Preload) -> Result<Child, Error> {
    let (variable, _) = PRELOAD;
    let list = std::env::var_os(variable).unwrap_or_default();
    let list = preload_with(list.as_bytes(), preload.library.as_os_str().as_bytes());
    let mut command = Command::new(preload.exe);
    command.args(preload.args).env(variable, OsString::from_vec(list));
    if let Some(folder) = preload.exe.parent() {
        command.current_dir(folder);
    }
    if let Some(home) = preload.home {
        command.env(HOME_VARIABLE, home);
    }
    command.spawn().map_err(|error| Error::Start(error.to_string()))
}

/// Processes running `exe`: through `/proc` on Linux, and `ps` where there is no `/proc` (macOS)
pub fn running(exe: &Path) -> Vec<u32> {
    let Ok(wanted) = exe.canonicalize() else { return Vec::new() };
    if let Ok(entries) = std::fs::read_dir("/proc") {
        return entries
            .flatten()
            .filter_map(|entry| {
                let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
                (std::fs::read_link(entry.path().join("exe")).ok()? == wanted).then_some(pid)
            })
            .collect();
    }
    // `comm` is the path the program was started by on macOS; -ww keeps a long one whole
    let Ok(output) = Command::new("ps").args(["-axww", "-o", "pid=,comm="]).output() else { return Vec::new() };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let (pid, command) = line.trim_start().split_once(' ')?;
            let command = Path::new(command.trim());
            let same = command == wanted || command.canonicalize().is_ok_and(|path| path == wanted);
            same.then(|| pid.parse().ok()).flatten()
        })
        .collect()
}

/// The status the loader in `child` writes, once it has. None when Discord exits first or `timeout` passes.
pub fn wait_for_status(paths: &Paths, child: &mut Child, timeout: Duration) -> Option<Status> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Some(status) = Status::load(paths).filter(|status| status.pid == child.id()) {
            return Some(status);
        }
        if !matches!(child.try_wait(), Ok(None)) {
            return None;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #[test]
    fn this_process_is_found_running_its_executable() {
        let pids = super::running(&std::env::current_exe().unwrap());
        assert!(pids.contains(&std::process::id()), "{pids:?}");
    }
}
