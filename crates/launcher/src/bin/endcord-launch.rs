//! Starts Discord Phoenix with Endcord: `endcord-launch [--restart] [--plain] [--no-update] [--minimized]
//! [--exe <Discord.exe>] [--dll <endcord.dll>] [--home <dir>] [--dry-run]`. `--restart` closes a running Phoenix first;
//! `--plain` starts it without Endcord; `--no-update` skips the update check this once; `--minimized` minimizes its
//! window once it shows (Start with Windows, through `endcord-start`); `--dry-run` loads and initialises Endcord in a
//! Discord that never runs, then ends it, to check a build while the real one keeps running. Prints what the loader
//! said and its status.
//!
//! `endcord-launch --check-update [--home <dir>]` only asks GitHub for a newer release now and downloads it, leaving
//! Discord alone: the Updater page's Check for Updates runs it. The update goes in the next time Discord starts.
//!
//! Before Discord starts, an installed copy looks for a newer release (when the config allows, at most once an hour) and
//! puts it in place, so the Discord it starts already runs the new loader. Endcord's settings are inside Discord: User
//! Settings → Endcord Settings.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

#[cfg(windows)]
fn main() -> ExitCode {
    use endcord_common::{Config, Paths, Status};
    use endcord_launcher::{Init, Launch, bundled_dll, launch, minimize_when_shown, phoenix_exe, running, stop};

    let mut args = std::env::args().skip(1);
    let (mut restart, mut plain, mut dry_run, mut no_update, mut check_only, mut minimized) = (false, false, false, false, false, false);
    let (mut exe, mut dll, mut home): (Option<PathBuf>, Option<PathBuf>, Option<PathBuf>) = (None, None, None);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--restart" => restart = true,
            "--plain" => plain = true,
            "--dry-run" => dry_run = true,
            "--no-update" => no_update = true,
            "--check-update" => check_only = true,
            "--minimized" => minimized = true,
            // Absolute, so Discord's working folder and the home it is told are the ones meant here
            "--exe" => exe = args.next().map(absolute),
            "--dll" => dll = args.next().map(PathBuf::from),
            "--home" => home = args.next().map(absolute),
            other => {
                eprintln!("unknown argument {other}");
                return ExitCode::from(2);
            }
        }
    }
    let paths = home.clone().map(Paths::at).unwrap_or_else(Paths::discover);
    if check_only {
        check_now(&paths);
        return ExitCode::SUCCESS;
    }
    let Some(exe) = exe.or_else(phoenix_exe) else {
        eprintln!("Discord Phoenix isn't installed where its installer puts it; pass --exe");
        return ExitCode::from(1);
    };
    let others = running(&exe);
    if !others.is_empty() && !dry_run {
        if !restart {
            eprintln!("Discord Phoenix is already running (pid {others:?}); pass --restart to close it first");
            return ExitCode::from(1);
        }
        let left = stop(&others, Duration::from_secs(10));
        if !left.is_empty() {
            eprintln!("couldn't close {left:?}");
            return ExitCode::from(1);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    if plain {
        return match std::process::Command::new(&exe).current_dir(exe.parent().unwrap_or(&exe)).spawn() {
            Ok(child) => {
                println!("started {} without Endcord (pid {})", exe.display(), child.id());
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{error}");
                ExitCode::from(1)
            }
        };
    }
    match Config::seed_if_missing(&paths) {
        Ok(true) => println!("set up {} with the built-in plugins (all off); turn them on in Discord: User Settings → Plugins", paths.root.display()),
        Ok(false) => {}
        Err(error) => eprintln!("couldn't write the default config: {error}"),
    }
    // A new release's built-ins show up (off), and a renamed one keeps its switch
    let mut config = Config::load(&paths);
    if config.sync_builtins()
        && let Err(error) = config.save(&paths)
    {
        eprintln!("couldn't add the new built-in plugins to the config: {error}");
    }
    // Updates go in now: Discord is closed, so the loader isn't in use. Only for an installed copy (no `--dll`, not a
    // build from source), so a development build is never overwritten by a release.
    if dll.is_none()
        && !dry_run
        && let Some(install) = std::env::current_exe().ok().and_then(|exe| exe.parent().map(std::path::Path::to_path_buf))
        && installed_copy(&install)
    {
        if !no_update {
            look_for_update(&paths);
        }
        match endcord_common::update::apply_staged(&paths, &install, env!("CARGO_PKG_VERSION")) {
            Ok(Some(version)) => println!("updated Endcord to {version}"),
            Ok(None) => {}
            Err(error) => eprintln!("couldn't apply the staged update, starting the current version: {error}"),
        }
    }
    let Some(dll) = dll.or_else(bundled_dll) else {
        eprintln!("endcord.dll isn't next to this program; pass --dll");
        return ExitCode::from(1);
    };
    let launched = match launch(&Launch { exe: &exe, dll: &dll, home: home.as_deref(), args: &[], init_timeout: Duration::from_secs(30), dry_run }) {
        Ok(launched) => launched,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
    };
    println!("Discord pid {}: {:?}", launched.pid, launched.init);
    if minimized && !dry_run && !minimize_when_shown(launched.pid, Duration::from_secs(60)) {
        eprintln!("Discord's window didn't show within a minute, so it wasn't minimized");
    }
    if let Some(status) = Status::load(&paths).filter(|status| status.pid == launched.pid) {
        println!("state {}, scan {} ms{}", status.state, status.scan_ms, if status.from_cache { " (cached)" } else { "" });
        if let Some(problem) = status.problem {
            println!("problem: {problem}");
        }
        for hook in status.hooks {
            println!("hook {}: {}", hook.name, if hook.active { "active".to_owned() } else { hook.problem.unwrap_or_default() });
        }
    }
    if launched.init == Init::Running { ExitCode::SUCCESS } else { ExitCode::from(3) }
}

#[cfg(not(windows))]
fn main() -> ExitCode {
    eprintln!("Endcord Phoenix's launcher runs on Windows");
    ExitCode::from(1)
}

/// How long an update check's answer is trusted before GitHub is asked again
#[cfg(windows)]
const CHECK_EVERY_MS: u64 = 60 * 60 * 1000;

/// False for a build from source (`target\debug`, `target\release`): those are never replaced by a release
/// A path from the command line, made absolute against the working folder (as it is when it can't be)
#[cfg(windows)]
fn absolute(text: String) -> PathBuf {
    let path = PathBuf::from(text);
    std::path::absolute(&path).unwrap_or(path)
}

#[cfg(windows)]
fn installed_copy(install: &std::path::Path) -> bool {
    let name = |path: Option<&std::path::Path>| path.and_then(|path| path.file_name()).map(|name| name.to_string_lossy().to_lowercase());
    let built = matches!(name(Some(install)).as_deref(), Some("debug" | "release")) && name(install.parent()).as_deref() == Some("target");
    !built
}

/// Asks GitHub now, whatever the config and the last check say, and downloads a newer release into the staging folder
#[cfg(windows)]
fn check_now(paths: &endcord_common::Paths) {
    use endcord_common::update;
    use endcord_launcher::updater;

    let check = updater::check(paths);
    if let Some(problem) = &check.problem {
        println!("update check: {problem}");
        return;
    }
    if !check.available {
        println!("Endcord is up to date");
        return;
    }
    let latest = check.latest.clone().unwrap_or_default();
    if update::staged(paths).is_some_and(|staged| staged.version == latest.trim_start_matches('v')) {
        return;
    }
    match updater::download(paths) {
        Ok(staged) => println!("downloaded Endcord {}; it goes in the next time Discord starts", staged.version),
        Err(problem) => eprintln!("couldn't download the update: {problem}"),
    }
}

/// Looks for a newer release and downloads it into the staging folder, when the config allows. A failure is printed
/// and Discord starts as it is.
#[cfg(windows)]
fn look_for_update(paths: &endcord_common::Paths) {
    use endcord_common::Config;
    use endcord_common::update;
    use endcord_launcher::updater;

    if !Config::load(paths).auto_update {
        return;
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or(0);
    let recent = update::load_check(paths)
        .filter(|check| check.current == env!("CARGO_PKG_VERSION") && check.problem.is_none() && now.saturating_sub(check.checked_at) < CHECK_EVERY_MS);
    let check = recent.unwrap_or_else(|| updater::check(paths));
    if let Some(problem) = &check.problem {
        println!("update check: {problem}");
        return;
    }
    if !check.available {
        return;
    }
    let latest = check.latest.clone().unwrap_or_default();
    if update::staged(paths).is_some_and(|staged| staged.version == latest.trim_start_matches('v')) {
        return;
    }
    println!("downloading Endcord {latest}");
    match updater::download(paths) {
        Ok(staged) => println!("downloaded Endcord {}", staged.version),
        Err(problem) => eprintln!("couldn't download the update, starting the current version: {problem}"),
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::installed_copy;

    #[test]
    fn a_build_from_source_is_not_an_installed_copy() {
        assert!(!installed_copy(std::path::Path::new(r"C:\src\EndcordNative\target\release")));
        assert!(!installed_copy(std::path::Path::new(r"C:\src\EndcordNative\target\debug")));
        assert!(installed_copy(std::path::Path::new(r"C:\Users\me\AppData\Local\EndcordNative")));
        assert!(installed_copy(std::path::Path::new(r"C:\Tools\release")), "a folder called release outside target is an install");
    }
}
