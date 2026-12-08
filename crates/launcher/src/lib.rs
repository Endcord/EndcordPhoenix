//! Starts Discord Phoenix with Endcord.
//!
//! Discord starts suspended. `endcord.dll` is loaded into it with a remote `LoadLibraryW`, then its `endcord_init` runs
//! in a second remote thread, while Discord's main thread still hasn't run a single instruction, so the hooks are in
//! place before the gateway connects. Then Discord resumes. If anything on the way fails, Discord still resumes, just
//! without Endcord: a Discord that starts plain beats one that doesn't start.

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub mod updater;
#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub use windows::{launch, minimize_when_shown, running, stop};

/// Where the Phoenix installer puts Discord
pub fn phoenix_exe() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    let exe = PathBuf::from(local).join("DiscordPhoenix").join("app").join("Discord.exe");
    exe.is_file().then_some(exe)
}

/// `endcord.dll` next to the running executable
pub fn bundled_dll() -> Option<PathBuf> {
    let dll = std::env::current_exe().ok()?.with_file_name("endcord.dll");
    dll.is_file().then_some(dll)
}

#[derive(Debug, Clone)]
pub struct Launch<'a> {
    pub exe: &'a Path,
    pub dll: &'a Path,
    /// Passed to Discord as `ENDCORD_HOME`; the loader's default otherwise
    pub home: Option<&'a Path>,
    pub args: &'a [String],
    /// How long `endcord_init` may take. The first start of a new Discord build scans it, about a second.
    pub init_timeout: Duration,
    /// Load and initialise, then end the process instead of resuming it: checks a build without running Discord
    pub dry_run: bool,
}

/// What the loader said, by `endcord_init`'s exit code
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Init {
    /// Hooked and running
    Running,
    /// The gate refused this build, or the engine didn't start: Discord runs plain. `status.json` says why.
    Refused,
    /// The loader hit a bug; Discord runs plain
    Failed,
    /// No answer in time. Discord was resumed anyway; the loader may still finish.
    TimedOut,
    /// The library never got in: the reason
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
