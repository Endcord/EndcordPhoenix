//! Starts Discord Phoenix with Endcord from a terminal: `endcord-launch [--restart] [--plain] [--no-panel] [--panel-only]
//! [--exe <Discord.exe>] [--dll <endcord.dll>] [--home <dir>] [--dry-run]`. `--restart` closes a running Phoenix first;
//! `--plain` starts it without Endcord; `--no-panel` leaves the control panel alone; `--panel-only` starts just the panel
//! in the tray; `--dry-run` loads and initialises Endcord in a Discord that never runs, then ends it, to check a build
//! while the real one keeps running. Prints what the loader said and its status. Unless told otherwise, the panel is
//! started in the tray when Discord is up.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

#[cfg(windows)]
fn main() -> ExitCode {
    use endcord_common::{Config, Paths, Status};
    use endcord_launcher::{Init, Launch, bundled_dll, launch, phoenix_exe, running, stop};

    let mut args = std::env::args().skip(1);
    let (mut restart, mut plain, mut dry_run, mut no_panel, mut panel_only) = (false, false, false, false, false);
    let (mut exe, mut dll, mut home): (Option<PathBuf>, Option<PathBuf>, Option<PathBuf>) = (None, None, None);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--restart" => restart = true,
            "--plain" => plain = true,
            "--dry-run" => dry_run = true,
            "--no-panel" => no_panel = true,
            "--panel-only" => panel_only = true,
            "--exe" => exe = args.next().map(PathBuf::from),
            "--dll" => dll = args.next().map(PathBuf::from),
            "--home" => home = args.next().map(PathBuf::from),
            other => {
                eprintln!("unknown argument {other}");
                return ExitCode::from(2);
            }
        }
    }
    let paths = home.clone().map(Paths::at).unwrap_or_else(Paths::discover);
    if panel_only {
        _ = Config::seed_if_missing(&paths);
        start_panel(&paths.root);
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
    // A staged update goes in now: Discord is closed, so the loader isn't in use. Only for an installed copy (no
    // `--dll`), so a development build is never overwritten by a release.
    if dll.is_none()
        && !dry_run
        && let Some(install) = std::env::current_exe().ok().and_then(|exe| exe.parent().map(std::path::Path::to_path_buf))
    {
        match endcord_common::update::apply_staged(&paths, &install) {
            Ok(Some(version)) => println!("updated Endcord to {version}; a control panel that is already open keeps the old version until it restarts"),
            Ok(None) => {}
            Err(error) => eprintln!("couldn't apply the staged update, starting the current version: {error}"),
        }
    }
    let Some(dll) = dll.or_else(bundled_dll) else {
        eprintln!("endcord.dll isn't next to this program; pass --dll");
        return ExitCode::from(1);
    };
    let paths = home.clone().map(Paths::at).unwrap_or_else(Paths::discover);
    match Config::seed_if_missing(&paths) {
        Ok(true) => println!("set up {} with the built-in plugins (all off); turn one on in config.json", paths.root.display()),
        Ok(false) => {}
        Err(error) => eprintln!("couldn't write the default config: {error}"),
    }
    let launched = match launch(&Launch { exe: &exe, dll: &dll, home: home.as_deref(), args: &[], init_timeout: Duration::from_secs(30), dry_run }) {
        Ok(launched) => launched,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
    };
    println!("Discord pid {}: {:?}", launched.pid, launched.init);
    if !no_panel && !dry_run {
        start_panel(&paths.root);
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
    eprintln!("Endcord Native's launcher runs on Windows");
    ExitCode::from(1)
}

/// Starts the control panel next to this program in the tray. A panel that is already running makes the new process
/// leave immediately, so this is safe to call on every launch.
#[cfg(windows)]
fn start_panel(home: &std::path::Path) {
    let Some(panel) = std::env::current_exe().ok().map(|exe| exe.with_file_name("endcord.exe")).filter(|exe| exe.is_file()) else {
        return;
    };
    match std::process::Command::new(&panel).arg("--hidden").arg("--home").arg(home).spawn() {
        Ok(_) => println!("control panel in the tray: Ctrl+Shift+E"),
        Err(error) => eprintln!("couldn't start the control panel: {error}"),
    }
}
