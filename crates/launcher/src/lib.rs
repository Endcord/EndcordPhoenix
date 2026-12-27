//! Starts Discord Phoenix with Endcord. Discord starts suspended, `endcord.dll` goes in through a remote `LoadLibraryW`,
//! and `endcord_init` runs before Discord's main thread does, so the hooks are in place before the gateway connects. If
//! any step fails, Discord still resumes without Endcord.
//! On Linux x86-64 Discord starts with the loader preloaded and it hooks the Linux sites; macOS and unsupported
//! architectures stay report-only (`unix.rs`).

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[cfg(any(windows, test))]
pub mod home_acl;
pub mod http;
#[cfg(unix)]
mod unix;
pub mod updater;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
pub use unix::{HARDENED_RUNTIME, Preload, phoenix_exe, running, spawn, stop, wait_for_status};
#[cfg(windows)]
pub use windows::{install_windows, launch, minimize_when_shown, running, stop};

/// Where the Phoenix installer puts Discord
#[cfg(windows)]
pub fn phoenix_exe() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    let exe = PathBuf::from(local).join("DiscordPhoenix").join("app").join("Discord.exe");
    exe.is_file().then_some(exe)
}

/// The loader (`endcord.dll`, `libendcord.so`, `libendcord.dylib`) next to the running executable
pub fn bundled_dll() -> Option<PathBuf> {
    let dll = std::env::current_exe().ok()?.with_file_name(endcord_common::LOADER_FILE);
    dll.is_file().then_some(dll)
}

#[derive(Debug, Clone)]
pub struct Launch<'a> {
    pub exe: &'a Path,
    pub dll: &'a Path,
    /// Passed to Discord as `ENDCORD_HOME`, else the loader's default
    pub home: Option<&'a Path>,
    pub args: &'a [String],
    /// How long `endcord_init` may take. The first start of a new Discord build scans it, about a second.
    pub init_timeout: Duration,
    /// Load and initialise, then end the process instead of resuming it, to check a build without running Discord
    pub dry_run: bool,
}

/// The loader's answer, from `endcord_init`'s exit code
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Init {
    /// Hooked and running
    Running,
    /// The gate refused this build or the engine didn't start. Discord runs plain and `status.json` says why.
    Refused,
    /// The loader hit a bug. Discord runs plain.
    Failed,
    /// No answer in time. Discord was resumed anyway and the loader may still finish.
    TimedOut,
    /// The DLL never loaded, with the reason
    NotInjected(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launched {
    pub pid: u32,
    pub init: Init,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Discord itself couldn't be started
    Start(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Start(why) => write!(f, "Discord didn't start: {why}"),
        }
    }
}

impl std::error::Error for Error {}

/// A command line from arguments, quoted the way `CommandLineToArgvW` reads them back
pub fn command_line(exe: &Path, args: &[String]) -> String {
    std::iter::once(exe.display().to_string()).chain(args.iter().cloned()).map(|arg| quote(&arg)).collect::<Vec<_>>().join(" ")
}

fn quote(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_owned();
    }
    let mut out = String::from('"');
    let mut backslashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.push_str(&"\\".repeat(backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    out.push_str(&"\\".repeat(backslashes * 2));
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_are_quoted_only_when_needed() {
        let exe = Path::new(r"C:\Users\a b\Discord.exe");
        assert_eq!(command_line(exe, &[]), r#""C:\Users\a b\Discord.exe""#);
        assert_eq!(command_line(Path::new("d.exe"), &["--flag".into(), "two words".into(), "".into()]), r#"d.exe --flag "two words" """#);
        assert_eq!(quote(r#"say "hi""#), r#""say \"hi\"""#);
        assert_eq!(quote(r"ends\ "), r#""ends\ ""#);
        assert_eq!(quote(r"dir\ x\"), r#""dir\ x\\""#);
    }
}
