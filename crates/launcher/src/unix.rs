//! Linux and macOS: Discord starts with the loader added to its preload list. Nothing is injected into a running
//! process, and the loader there only reports, so this waits for its `status.json` instead of an init call.

use std::ffi::{OsString, c_int};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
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

/// Processes running `exe`: through `/proc` on Linux, and `ps` where there is no `/proc` (macOS).
/// When `exe` is `discord-phoenix`, also matches an older auto-updated `phoenix-2.0.*` instance.
pub fn running(exe: &Path) -> Vec<u32> {
    let Ok(wanted) = exe.canonicalize() else { return Vec::new() };
    let match_phoenix = wanted.file_name().and_then(|n| n.to_str()) == Some("discord-phoenix");
    if let Ok(entries) = std::fs::read_dir("/proc") {
        return entries
            .flatten()
            .filter_map(|entry| {
                let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
                let link = std::fs::read_link(entry.path().join("exe")).ok()?;
                let same = link == wanted
                    || (match_phoenix
                        && link.file_name().and_then(|n| n.to_str()).is_some_and(|n| n == "discord-phoenix" || n.starts_with("discord-phoenix ")));
                same.then_some(pid)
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

/// Common install paths for Discord Phoenix on Linux and macOS
pub fn phoenix_exe() -> Option<PathBuf> {
    #[cfg(target_vendor = "apple")]
    {
        let mut paths = vec![PathBuf::from("/Applications/Discord Phoenix.app/Contents/MacOS/Discord Phoenix")];
        if let Some(home) = std::env::var_os("HOME") {
            paths.push(PathBuf::from(home).join("Applications/Discord Phoenix.app/Contents/MacOS/Discord Phoenix"));
        }
        paths.into_iter().find(|path| path.is_file())
    }
    #[cfg(not(target_vendor = "apple"))]
    {
        let mut paths = vec![
            PathBuf::from("/opt/discord-phoenix/Discord"),
            PathBuf::from("/opt/DiscordPhoenix/Discord"),
            PathBuf::from("/usr/share/discord-phoenix/Discord"),
            PathBuf::from("/usr/lib/discord-phoenix/Discord"),
        ];
        if let Some(home) = std::env::var_os("HOME") {
            let home = PathBuf::from(home);
            let config_root = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|path| path.is_absolute()).unwrap_or_else(|| home.join(".config"));
            // Official Discord Canary / PTB / Stable Phoenix installs under $XDG_CONFIG_HOME/<channel>/phoenix-<ver>/bin/discord-phoenix
            for channel in ["discordcanary", "discordptb", "discord"] {
                if let Ok(entries) = std::fs::read_dir(config_root.join(channel)) {
                    let mut versions: Vec<(Option<endcord_common::update::Version>, String, PathBuf)> = entries
                        .flatten()
                        .filter_map(|entry| {
                            let dir = entry.path();
                            let name = dir.file_name()?.to_str()?.to_owned();
                            let parsed = endcord_common::update::Version::parse(name.strip_prefix("phoenix-")?);
                            let exe = dir.join("bin/discord-phoenix");
                            exe.is_file().then_some((parsed, name, exe))
                        })
                        .collect();
                    versions.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
                    if let Some((_, _, newest)) = versions.pop() {
                        return Some(newest);
                    }
                }
            }
            paths.push(home.join(".local/opt/discord-phoenix/bin/discord-phoenix"));
            paths.push(home.join(".local/share/discord-phoenix/Discord"));
            paths.push(home.join(".local/opt/discord-phoenix/Discord"));
        }
        if let Some(found) = paths.into_iter().find(|path| path.is_file()) {
            return Some(found);
        }
        if let Some(path_var) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path_var) {
                for name in ["discord-phoenix", "DiscordPhoenix"] {
                    let candidate = dir.join(name);
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
        None
    }
}

unsafe extern "C" {
    fn kill(pid: c_int, sig: c_int) -> c_int;
}

const SIGTERM: c_int = 15;
const SIGKILL: c_int = 9;

fn alive(pid: u32) -> bool {
    let Ok(raw) = c_int::try_from(pid) else { return false };
    if raw <= 0 {
        return false;
    }
    // SAFETY: signal 0 only checks whether the process exists and can be signalled.
    if unsafe { kill(raw, 0) } != 0 {
        return false;
    }
    // A zombie still answers kill(0); treat it as gone
    if let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat"))
        && let Some(after) = stat.rsplit_once(')').map(|(_, rest)| rest.trim_start())
        && after.starts_with('Z')
    {
        return false;
    }
    true
}

/// Asks each process to exit with SIGTERM, then SIGKILL after `timeout`. Returns the PIDs still alive.
pub fn stop(pids: &[u32], timeout: Duration) -> Vec<u32> {
    for &pid in pids {
        if let Ok(pid) = c_int::try_from(pid)
            && pid > 0
        {
            // SAFETY: positive pid targets that single process with SIGTERM.
            unsafe { kill(pid, SIGTERM) };
        }
    }
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if pids.iter().all(|&pid| !alive(pid)) {
            return Vec::new();
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let mut left = Vec::new();
    for &pid in pids {
        if alive(pid) {
            if let Ok(raw) = c_int::try_from(pid)
                && raw > 0
            {
                // SAFETY: positive pid targets that single process with SIGKILL.
                unsafe { kill(raw, SIGKILL) };
            }
            std::thread::sleep(Duration::from_millis(50));
            if alive(pid) {
                left.push(pid);
            }
        }
    }
    left
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::process::Command;
    use std::time::Duration;

    #[test]
    fn this_process_is_found_running_its_executable() {
        let pids = super::running(&std::env::current_exe().unwrap());
        assert!(pids.contains(&std::process::id()), "{pids:?}");
    }

    #[test]
    fn stop_ends_a_running_process() {
        let mut child = Command::new("sleep").arg("60").spawn().unwrap();
        let pid = child.id();
        let left = super::stop(&[pid], Duration::from_secs(2));
        _ = child.wait();
        assert!(left.is_empty(), "{left:?}");
    }
}
