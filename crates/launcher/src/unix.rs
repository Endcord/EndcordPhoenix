//! Linux and macOS: Discord starts with the loader added to its preload list. Nothing is injected into a running
//! process; the loader initializes itself from its library constructor, so the launcher waits for its `status.json`
//! instead of calling an init entry point.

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

/// A versioned Phoenix executable belongs to the install root above its version directory.
fn phoenix_install_root(exe: &Path) -> Option<&Path> {
    let bin = exe.parent()?;
    let version = bin.parent()?;
    if exe.file_name()? != "discord-phoenix" || bin.file_name()? != "bin" {
        return None;
    }
    endcord_common::update::Version::parse(version.file_name()?.to_str()?.strip_prefix("phoenix-")?)?;
    version.parent()
}

fn same_linux_install(wanted: &Path, link: &Path) -> bool {
    // procfs marks an executable removed by the updater with this exact suffix.
    let link = Path::new(std::ffi::OsStr::from_bytes(link.as_os_str().as_bytes().strip_suffix(b" (deleted)").unwrap_or(link.as_os_str().as_bytes())));
    link == wanted || phoenix_install_root(wanted).is_some_and(|root| phoenix_install_root(link) == Some(root))
}

/// Processes running `exe`: through `/proc` on Linux, and `ps` where there is no `/proc` (macOS).
/// Also matches older auto-updated builds under the same Phoenix install root.
pub fn running(exe: &Path) -> Vec<u32> {
    let Ok(wanted) = exe.canonicalize() else { return Vec::new() };
    if let Ok(entries) = std::fs::read_dir("/proc") {
        return entries
            .flatten()
            .filter_map(|entry| {
                let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
                let link = std::fs::read_link(entry.path().join("exe")).ok()?;
                same_linux_install(&wanted, &link).then_some(pid)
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

/// The newest versioned Phoenix executable for one Linux config channel.
#[cfg(not(target_vendor = "apple"))]
fn versioned_linux_channel(config_root: &Path, channel: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(config_root.join(channel)).ok()?;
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
    versions.pop().map(|(_, _, newest)| newest)
}

/// Linux Phoenix in the user's home, preferring every Stable install (including the standalone
/// `~/.local/opt/discord-phoenix` install) over versioned Canary, PTB and Development configs.
#[cfg(not(target_vendor = "apple"))]
fn user_linux_phoenix(home: &Path, config_root: &Path) -> Option<PathBuf> {
    if let Some(found) = versioned_linux_channel(config_root, "discord") {
        return Some(found);
    }
    for stable in [
        home.join(".local/opt/discord-phoenix/bin/discord-phoenix"),
        home.join(".local/share/discord-phoenix/Discord"),
        home.join(".local/opt/discord-phoenix/Discord"),
    ] {
        if stable.is_file() {
            return Some(stable);
        }
    }
    for channel in ["discordcanary", "discordptb", "discorddevelopment"] {
        if let Some(found) = versioned_linux_channel(config_root, channel) {
            return Some(found);
        }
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
        let system_stable = [
            PathBuf::from("/opt/discord-phoenix/Discord"),
            PathBuf::from("/opt/DiscordPhoenix/Discord"),
            PathBuf::from("/usr/share/discord-phoenix/Discord"),
            PathBuf::from("/usr/lib/discord-phoenix/Discord"),
        ];
        if let Some(found) = system_stable.into_iter().find(|path| path.is_file()) {
            return Some(found);
        }
        if let Some(home) = std::env::var_os("HOME") {
            let home = PathBuf::from(home);
            let config_root = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|path| path.is_absolute()).unwrap_or_else(|| home.join(".config"));
            if let Some(found) = user_linux_phoenix(&home, &config_root) {
                return Some(found);
            }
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

    #[test]
    fn user_linux_phoenix_prefers_standalone_stable_then_canary_ptb_development() {
        let root = std::env::temp_dir().join(format!("endcord-linux-phoenix-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&root);
        let home = root.join("home");
        let config = root.join("config");
        let touch = |path: &std::path::Path| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"x").unwrap();
            path.to_path_buf()
        };
        let channel = |name: &str, version: &str| touch(&config.join(name).join(format!("phoenix-{version}/bin/discord-phoenix")));
        let development = channel("discorddevelopment", "2.0.1");
        let ptb = channel("discordptb", "2.0.1");
        let canary = channel("discordcanary", "2.0.350");
        _ = channel("discord", "2.0.0");
        let stable_config = channel("discord", "2.0.204");
        let stable = touch(&home.join(".local/opt/discord-phoenix/bin/discord-phoenix"));

        assert_eq!(super::versioned_linux_channel(&config, "discord"), Some(stable_config.clone()));
        assert_eq!(super::user_linux_phoenix(&home, &config), Some(stable_config));
        std::fs::remove_dir_all(config.join("discord")).unwrap();
        assert_eq!(super::user_linux_phoenix(&home, &config), Some(stable.clone()));
        std::fs::remove_file(&stable).unwrap();
        assert_eq!(super::user_linux_phoenix(&home, &config), Some(canary.clone()));
        std::fs::remove_dir_all(config.join("discordcanary")).unwrap();
        assert_eq!(super::user_linux_phoenix(&home, &config), Some(ptb.clone()));
        std::fs::remove_dir_all(config.join("discordptb")).unwrap();
        assert_eq!(super::user_linux_phoenix(&home, &config), Some(development));
        std::fs::remove_dir_all(config.join("discorddevelopment")).unwrap();
        assert_eq!(super::user_linux_phoenix(&home, &config), None);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(all(test, target_os = "linux"))]
mod install_tests {
    use super::*;
    use std::fs;

    #[test]
    fn running_matches_only_the_target_install_including_retired_builds() {
        let root = std::env::temp_dir().join(format!("endcord-launcher-channels-{}", std::process::id()));
        let fifo = root.join("wait");
        fs::create_dir_all(&root).unwrap();
        assert!(Command::new("mkfifo").arg(&fifo).status().unwrap().success());
        let shell = if Path::new("/bin/bash").is_file() { "/bin/bash" } else { "/usr/bin/bash" };
        let executable = |channel: &str, version: &str| root.join(channel).join(format!("phoenix-{version}/bin/discord-phoenix"));
        let start = |exe: &Path| {
            fs::create_dir_all(exe.parent().unwrap()).unwrap();
            // A copied shell blocks on a FIFO read, so its /proc/PID/exe names this path. Coreutils binaries
            // reject an unknown argv[0], so they cannot stand in for discord-phoenix here.
            fs::copy(shell, exe).unwrap();
            Command::new(exe).arg("-c").arg("read -r _ < \"$1\"").arg("bash").arg(&fifo).spawn().unwrap()
        };
        let old_path = executable("discordcanary", "2.0.1");
        let target = executable("discordcanary", "2.0.2");
        let stable = executable("discord", "2.0.2");
        let ptb = executable("discordptb", "2.0.2");
        let mut children = [start(&old_path), start(&target), start(&stable), start(&ptb)];
        fs::remove_file(old_path).unwrap();

        let found = running(&target);
        let expected = [children[0].id(), children[1].id()];
        let unrelated = [children[2].id(), children[3].id()];
        let test_pids: Vec<_> = found.iter().copied().filter(|pid| expected.contains(pid) || unrelated.contains(pid)).collect();
        let remaining = crate::stop(&test_pids, Duration::from_secs(2));
        let running_other_channels = children[2..].iter_mut().all(|child| child.try_wait().unwrap().is_none());
        for child in &mut children {
            let _ = child.kill();
            let _ = child.wait();
        }
        fs::remove_dir_all(root).unwrap();

        assert_eq!(found.len(), expected.len());
        assert!(expected.iter().all(|pid| found.contains(pid)));
        assert!(unrelated.iter().all(|pid| !found.contains(pid)));
        assert!(remaining.is_empty());
        assert!(running_other_channels);
    }
}
