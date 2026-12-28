//! Starts Discord Phoenix with Endcord, putting a newer release in place first. `--restart` closes a running Phoenix,
//! `--plain` starts it without Endcord, `--no-update` skips the update check, `--minimized` is for Start with Windows,
//! `--dry-run` loads Endcord into a Discord that never runs, and `--exe`, `--dll` and `--home` take paths.
//! `--check-update` only downloads a newer release, for the Updater page's button. `--reset-guard` turns back on what
//! the crash guard turned off, on every Discord build. `--rollback` puts back the version the last update replaced and
//! never installs the one it went back from again. `--uninstall --purge-data` also erases known Endcord user data (Discord must be closed).
//! `--export-backup`, `--preview-backup`, and `--import-backup` take a portable preferences JSON path.
//! On Linux the same flags work, with the loader preloaded through `LD_PRELOAD`. macOS takes `--exe` and the same
//! preload, but a Discord signed with the hardened runtime ignores it.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

fn backup_command(paths: &endcord_common::Paths, action: &str, file: &std::path::Path, discord: Option<&std::path::Path>) -> ExitCode {
    use endcord_common::backup;
    use std::io::{self, Write};

    let result = (|| -> io::Result<()> {
        if action == "--export-backup" {
            backup::export(paths, file)?;
            println!("Exported portable preferences to {}. No private settings, data, plugin code or approvals are included.", file.display());
            return Ok(());
        }
        let plan = backup::plan(paths, &backup::read(file)?)?;
        if plan.is_empty() {
            println!("No portable preferences would change.");
            return Ok(());
        }
        println!("Review these Endcord preference changes (no plugin code or permissions are imported):");
        for change in plan.preview() {
            println!("  {change}");
        }
        if action == "--preview-backup" {
            return Ok(());
        }
        println!("Enabling a plugin may change Discord behavior. Review each switch before continuing.");
        print!("Type IMPORT to save an undo backup and apply these changes, or anything else to cancel: ");
        io::stdout().flush()?;
        let mut answer = String::new();
        io::stdin().read_line(&mut answer)?;
        if answer.trim() != "IMPORT" {
            println!("Cancelled. No preferences changed.");
            return Ok(());
        }
        if discord.is_some_and(|exe| !endcord_launcher::running(exe).is_empty()) {
            return Err(io::Error::other("Discord is running; close it and review the import again"));
        }
        if let Some(undo) = backup::apply(paths, &plan)? {
            println!("Preferences imported. Undo backup: {}", undo.display());
        }
        Ok(())
    })();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Backup operation failed: {error}");
            ExitCode::from(1)
        }
    }
}

fn catalog_command() -> Option<ExitCode> {
    use endcord_common::{Paths, plugin_catalog};
    use std::io::{self, Write};
    use std::path::Path;

    const FLAGS: &[&str] = &["--list-plugin-catalog", "--preview-plugin-catalog", "--install-plugin-catalog", "--rollback-plugin-catalog"];
    let mut args: Vec<_> = std::env::args().skip(1).collect();
    if !args.iter().any(|arg| FLAGS.contains(&arg.as_str())) {
        return None;
    }
    let home = if args.first().is_some_and(|arg| arg == "--home") && args.len() >= 2 {
        let home = args.remove(1);
        args.remove(0);
        Some(home)
    } else if args.len() >= 2 && args[args.len() - 2] == "--home" {
        let home = args.pop();
        args.pop();
        home
    } else {
        None
    };
    let valid = match args.as_slice() {
        [flag, _, _] => matches!(flag.as_str(), "--list-plugin-catalog" | "--preview-plugin-catalog"),
        [flag, _, _, _, _] => flag == "--install-plugin-catalog",
        [flag, _] => flag == "--rollback-plugin-catalog",
        _ => false,
    };
    if !valid || args[1..].iter().chain(home.iter()).any(|arg| arg.starts_with("--")) {
        eprintln!(
            "--list-plugin-catalog INDEX SIGNATURE, --preview-plugin-catalog INDEX SIGNATURE, --install-plugin-catalog INDEX SIGNATURE ID SOURCE, or --rollback-plugin-catalog ID; optionally --home PATH"
        );
        return Some(ExitCode::from(2));
    }
    let paths = home.map(Paths::at).unwrap_or_else(endcord_common::backup::discover);
    let result = (|| -> io::Result<()> {
        let action = args[0].as_str();
        if matches!(action, "--list-plugin-catalog" | "--preview-plugin-catalog") {
            let catalog = plugin_catalog::read(Path::new(&args[1]), Path::new(&args[2]))?;
            let lines = if action == "--list-plugin-catalog" { plugin_catalog::list(&catalog) } else { plugin_catalog::preview(&catalog, &paths)? };
            println!("Signed catalog:");
            for line in lines {
                println!("  {line}");
            }
            println!("No source was downloaded, executed or approved. Every changed source needs fresh review.");
            return Ok(());
        }
        let plan = if action == "--install-plugin-catalog" {
            plugin_catalog::plan_install(&paths, Path::new(&args[1]), Path::new(&args[2]), &args[3], Path::new(&args[4]))?
        } else {
            plugin_catalog::plan_rollback(&paths, &args[1])?
        };
        for line in plan.preview() {
            println!("  {line}");
        }
        println!("Close Discord before changing plugin code. No permissions will be granted.");
        let word = if action == "--install-plugin-catalog" { "INSTALL" } else { "ROLLBACK" };
        print!("Type {word} to proceed, or anything else to cancel: ");
        io::stdout().flush()?;
        let mut answer = String::new();
        io::stdin().read_line(&mut answer)?;
        if answer.trim() != word {
            println!("Cancelled. No plugin changed.");
            return Ok(());
        }
        #[cfg(any(windows, unix))]
        {
            let mut candidates = plan.discord_paths()?;
            candidates.extend(endcord_launcher::phoenix_exe());
            if candidates.into_iter().any(|exe| !endcord_launcher::running(&exe).is_empty()) {
                return Err(io::Error::other("Discord is running; close it and review the catalog change again"));
            }
        }
        plan.apply()?;
        println!("Plugin source saved, disabled. Review and approve it explicitly before enabling.");
        Ok(())
    })();
    Some(match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Catalog operation failed: {error}");
            ExitCode::from(1)
        }
    })
}

#[cfg(windows)]
fn main() -> ExitCode {
    if let Some(result) = catalog_command() {
        return result;
    }
    use endcord_common::{Config, Paths, Status};
    use endcord_launcher::{Init, Launch, bundled_dll, launch, minimize_when_shown, phoenix_exe, running, stop};

    let mut args = std::env::args().skip(1);
    let (mut restart, mut plain, mut dry_run, mut no_update, mut check_only, mut minimized) = (false, false, false, false, false, false);
    let (mut reset_guard, mut roll_back) = (false, false);
    let (mut install_menu, mut uninstall_menu, mut purge_data) = (false, false, false);
    let (mut exe, mut dll, mut home): (Option<PathBuf>, Option<PathBuf>, Option<PathBuf>) = (None, None, None);
    let mut backup = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--restart" => restart = true,
            "--plain" => plain = true,
            "--dry-run" => dry_run = true,
            "--no-update" => no_update = true,
            "--check-update" => check_only = true,
            "--minimized" => minimized = true,
            "--quiet" => {}
            "--reset-guard" => reset_guard = true,
            "--rollback" => roll_back = true,
            "--install" => install_menu = true,
            "--uninstall" => uninstall_menu = true,
            "--purge-data" => purge_data = true,
            "--export-backup" | "--preview-backup" | "--import-backup" => {
                if backup.is_some() {
                    eprintln!("choose one backup operation at a time");
                    return ExitCode::from(2);
                }
                let Some(file) = args.next().filter(|file| !file.starts_with("--")) else {
                    eprintln!("{arg} requires a JSON file path");
                    return ExitCode::from(2);
                };
                backup = Some((arg, absolute(file)));
            }

            // Absolute, since Discord runs from its own folder
            "--exe" => exe = args.next().map(absolute),
            "--dll" => dll = args.next().map(PathBuf::from),
            "--home" => home = args.next().map(absolute),
            other => {
                eprintln!("unknown argument {other}");
                return ExitCode::from(2);
            }
        }
    }
    let paths = home.clone().map(Paths::at).unwrap_or_else(|| if backup.is_some() { endcord_common::backup::discover() } else { Paths::discover() });
    if let Some((action, file)) = backup {
        if restart
            || plain
            || dry_run
            || no_update
            || check_only
            || minimized
            || reset_guard
            || roll_back
            || install_menu
            || uninstall_menu
            || purge_data
            || dll.is_some()
        {
            eprintln!("backup operations may be combined only with --home and --exe");
            return ExitCode::from(2);
        }
        let discord = exe.clone().or_else(phoenix_exe);
        if action == "--import-backup" && discord.as_deref().is_some_and(|exe| !running(exe).is_empty()) {
            eprintln!("close Discord Phoenix before importing preferences");
            return ExitCode::from(1);
        }
        return backup_command(&paths, &action, &file, discord.as_deref());
    }

    if purge_data {
        if !uninstall_menu || install_menu {
            eprintln!("--purge-data requires --uninstall, not --install");
            return ExitCode::from(2);
        }
        if let Some(discord) = exe.clone().or_else(phoenix_exe)
            && !running(&discord).is_empty()
        {
            eprintln!("close Discord Phoenix before uninstalling its Endcord data");
            return ExitCode::from(1);
        }
        if let Err(error) = endcord_common::privacy_data::purge_closed(&paths, endcord_common::privacy_data::Purge::All) {
            eprintln!("couldn't erase Endcord data: {error}");
            return ExitCode::from(1);
        }
        println!("erased known Endcord user data");
    }

    if check_only {
        check_now(&paths);
        return ExitCode::SUCCESS;
    }
    if install_menu || uninstall_menu {
        return match endcord_launcher::install_windows(&paths, install_menu) {
            Ok(message) => {
                println!("{message}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{error}");
                ExitCode::from(1)
            }
        };
    }
    if reset_guard {
        return match endcord_common::guard::turn_back_on(&paths, None) {
            Ok(true) => {
                println!("turned back on what crashes turned off; it applies the next time Discord starts");
                ExitCode::SUCCESS
            }
            Ok(false) => {
                println!("nothing was turned off after a crash");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("couldn't clear {}: {error}", paths.guard().display());
                ExitCode::from(1)
            }
        };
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
        // It was running, so a fault it noted didn't crash it, and closing it isn't a start that ended early
        endcord_common::guard::forget_crash_of(&paths, &others);
        endcord_common::boot::forget(&paths);
        std::thread::sleep(Duration::from_millis(500));
    }
    if !dry_run && let Err(error) = endcord_common::privacy_data::apply_pending(&paths) {
        eprintln!("couldn't complete the confirmed Endcord data deletion: {error}");
        return ExitCode::from(1);
    }
    endcord_common::privacy_data::protect_existing(&paths);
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
    if home.is_some() || std::env::var_os(endcord_common::HOME_VARIABLE).is_some() {
        eprintln!("{}", endcord_launcher::home_acl::warning(&paths.root));
    }
    match Config::seed_if_missing(&paths) {
        Ok(true) => println!("set up {} with the built-in plugins, all off. Turn them on in Discord under User Settings → Plugins", paths.root.display()),
        Ok(false) => {}
        Err(error) => eprintln!("couldn't write the default config: {error}"),
    }
    let mut config = Config::load(&paths);
    if config.sync_builtins()
        && let Err(error) = config.save(&paths)
    {
        eprintln!("couldn't add the new built-in plugins to the config: {error}");
    }
    // Apply updates while Discord is closed and the loader isn't in use. Only for an installed copy (no `--dll`, not
    // built from source), so a release never overwrites a development build.
    if dll.is_none()
        && !dry_run
        && let Some(install) = std::env::current_exe().ok().and_then(|exe| exe.parent().map(std::path::Path::to_path_buf))
        && installed_copy(&install)
    {
        // The version the last update installed. A release without a launcher leaves this binary's own version behind.
        let replaced_by =
            endcord_common::update::previous(&paths).and_then(|previous| previous.replaced_by).unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned());
        if roll_back {
            match endcord_common::update::roll_back(&paths, &install) {
                Ok(Some(version)) => {
                    let mut config = Config::load(&paths);
                    config.skip_version = Some(replaced_by.clone());
                    // An older updater doesn't know about skipping, so it would install this version again
                    config.auto_update = false;
                    _ = config.save(&paths);
                    println!("went back to Endcord {version}; {replaced_by} won't be installed again, and automatic updates are off");
                }
                Ok(None) => println!("there's no earlier version to go back to"),
                Err(error) => {
                    eprintln!("couldn't go back: {error}");
                    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or(0);
                    let problem = format!("Couldn't go back to the previous version: {error}");
                    _ = endcord_common::update::report_problem(&paths, env!("CARGO_PKG_VERSION"), problem, now);
                }
            }
        } else if endcord_common::update::never_started(&paths) {
            // The last update has ended early on every start since it went in: the release, not a plugin, so it goes
            let broken = replaced_by.as_str();
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or(0);
            match endcord_common::update::roll_back(&paths, &install) {
                Ok(Some(version)) => {
                    let mut config = Config::load(&paths);
                    config.skip_version = Some(broken.to_owned());
                    config.auto_update = false;
                    _ = config.save(&paths);
                    endcord_common::boot::forget(&paths);
                    let problem = format!(
                        "Discord closed early on every start with Endcord {broken}, so Endcord went back to {version}. Updates are off until you turn them on."
                    );
                    println!("{problem}");
                    _ = endcord_common::update::report_problem(&paths, &version, problem, now);
                }
                Ok(None) => {}
                Err(error) => eprintln!("couldn't go back from {broken}, which keeps closing early: {error}"),
            }
        } else {
            if !no_update {
                look_for_update(&paths);
            }
            match endcord_common::update::apply_staged(&paths, &install, env!("CARGO_PKG_VERSION")) {
                Ok(Some(version)) => println!("updated Endcord to {version}"),
                Ok(None) => {}
                Err(error) => eprintln!("couldn't apply the staged update, starting the current version: {error}"),
            }
            // For the Updater page's Safety section: do the files the last update put in still match?
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or(0);
            if let Some(integrity) = endcord_common::update::check_installed(&paths, &install, now)
                && let Some(file) = integrity.changed
            {
                eprintln!("{file} changed after the update to {} put it in", integrity.version);
            }
        }
    }
    let Some(dll) = dll.or_else(bundled_dll) else {
        eprintln!("endcord.dll isn't next to this program; pass --dll");
        return ExitCode::from(1);
    };
    // A dry run ends Discord before it can exit normally, so its start would count as one that ended early
    let starting_before = dry_run.then(|| std::fs::read(paths.starting()).ok());
    let launched = launch(&Launch { exe: &exe, dll: &dll, home: home.as_deref(), args: &[], init_timeout: Duration::from_secs(30), dry_run });
    match starting_before {
        Some(Some(bytes)) => _ = endcord_common::write_atomic(&paths.starting(), &bytes),
        Some(None) => _ = std::fs::remove_file(paths.starting()),
        None => {}
    }
    let launched = match launched {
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
        let running = status.plugins.iter().filter(|plugin| plugin.running).count();
        println!("{running} of {} plugins running", status.plugins.len());
        if !status.tripped.is_empty() {
            let names: Vec<&str> = status.tripped.iter().map(|tripped| tripped.name.as_str()).collect();
            println!("turned off after a crash: {} (--reset-guard turns them back on)", names.join(", "));
        }
    }
    if launched.init == Init::Running { ExitCode::SUCCESS } else { ExitCode::from(3) }
}

#[cfg(unix)]
fn main() -> ExitCode {
    if let Some(result) = catalog_command() {
        return result;
    }
    use endcord_common::{Config, LOADER_FILE, Paths, REPORT_ONLY};
    use endcord_launcher::{HARDENED_RUNTIME, Preload, bundled_dll, phoenix_exe, running, spawn, stop, wait_for_status};

    let mut args = std::env::args().skip(1);
    let (mut restart, mut plain, mut no_update, mut check_only) = (false, false, false, false);
    let (mut reset_guard, mut roll_back, mut install_menu, mut uninstall_menu, mut purge_data) = (false, false, false, false, false);
    let (mut exe, mut dll, mut home): (Option<PathBuf>, Option<PathBuf>, Option<PathBuf>) = (None, None, None);
    let mut backup = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--restart" => restart = true,
            "--plain" => plain = true,
            "--no-update" => no_update = true,
            "--check-update" => check_only = true,
            "--minimized" | "--quiet" => {}
            "--reset-guard" => reset_guard = true,
            "--rollback" => roll_back = true,
            "--install" => install_menu = true,
            "--uninstall" => uninstall_menu = true,
            "--purge-data" => purge_data = true,
            "--export-backup" | "--preview-backup" | "--import-backup" => {
                if backup.is_some() {
                    eprintln!("choose one backup operation at a time");
                    return ExitCode::from(2);
                }
                let Some(file) = args.next().filter(|file| !file.starts_with("--")) else {
                    eprintln!("{arg} requires a JSON file path");
                    return ExitCode::from(2);
                };
                backup = Some((arg, absolute(file)));
            }

            "--exe" => exe = args.next().map(absolute),
            "--dll" => dll = args.next().map(absolute),
            "--home" => home = args.next().map(absolute),
            other => {
                eprintln!("unknown argument {other}");
                return ExitCode::from(2);
            }
        }
    }
    let paths = home.clone().map(Paths::at).unwrap_or_else(|| if backup.is_some() { endcord_common::backup::discover() } else { Paths::discover() });
    if let Some((action, file)) = backup {
        if restart || plain || no_update || check_only || reset_guard || roll_back || install_menu || uninstall_menu || purge_data || dll.is_some() {
            eprintln!("backup operations may be combined only with --home and --exe");
            return ExitCode::from(2);
        }
        let discord = exe.clone().or_else(phoenix_exe);
        if action == "--import-backup" && discord.as_deref().is_some_and(|exe| !running(exe).is_empty()) {
            eprintln!("close Discord Phoenix before importing preferences");
            return ExitCode::from(1);
        }
        return backup_command(&paths, &action, &file, discord.as_deref());
    }

    if purge_data {
        if !uninstall_menu || install_menu {
            eprintln!("--purge-data requires --uninstall, not --install");
            return ExitCode::from(2);
        }
        if let Some(discord) = exe.clone().or_else(phoenix_exe)
            && !running(&discord).is_empty()
        {
            eprintln!("close Discord Phoenix before uninstalling its Endcord data");
            return ExitCode::from(1);
        }
        if let Err(error) = endcord_common::privacy_data::purge_closed(&paths, endcord_common::privacy_data::Purge::All) {
            eprintln!("couldn't erase Endcord data: {error}");
            return ExitCode::from(1);
        }
        println!("erased known Endcord user data");
    }

    if install_menu || uninstall_menu {
        return handle_desktop_install(&paths, install_menu);
    }
    if check_only {
        check_now(&paths);
        return ExitCode::SUCCESS;
    }
    if reset_guard {
        return match endcord_common::guard::turn_back_on(&paths, None) {
            Ok(true) => {
                println!("turned back on what crashes turned off; it applies the next time Discord starts");
                ExitCode::SUCCESS
            }
            Ok(false) => {
                println!("nothing was turned off after a crash");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("couldn't clear {}: {error}", paths.guard().display());
                ExitCode::from(1)
            }
        };
    }
    let mac = cfg!(target_vendor = "apple");
    if mac && !plain {
        println!("{HARDENED_RUNTIME}");
    }
    let Some(exe) = exe.or_else(phoenix_exe) else {
        eprintln!("Discord Phoenix wasn't found in the usual paths; pass --exe");
        return ExitCode::from(1);
    };
    // A second Discord would hand over to the first and quit, so Endcord would never be in it
    let others = running(&exe);
    if !others.is_empty() {
        if !restart {
            eprintln!("Discord Phoenix is already running (pid {others:?}); pass --restart to close it first");
            return ExitCode::from(1);
        }
        let left = stop(&others, Duration::from_secs(10));
        if !left.is_empty() {
            eprintln!("couldn't close {left:?}");
            return ExitCode::from(1);
        }
        endcord_common::guard::forget_crash_of(&paths, &others);
        endcord_common::boot::forget(&paths);
        std::thread::sleep(Duration::from_millis(500));
    }
    if let Err(error) = endcord_common::privacy_data::apply_pending(&paths) {
        eprintln!("couldn't complete the confirmed Endcord data deletion: {error}");
        return ExitCode::from(1);
    }
    endcord_common::privacy_data::protect_existing(&paths);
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
        Ok(true) => println!("set up {} with the built-in plugins, all off", paths.root.display()),
        Ok(false) => {}
        Err(error) => eprintln!("couldn't write the default config: {error}"),
    }
    let mut config = Config::load(&paths);
    if config.sync_builtins()
        && let Err(error) = config.save(&paths)
    {
        eprintln!("couldn't add the new built-in plugins to the config: {error}");
    }
    if dll.is_none()
        && let Some(install) = std::env::current_exe().ok().and_then(|exe| exe.parent().map(std::path::Path::to_path_buf))
        && installed_copy(&install)
    {
        let replaced_by =
            endcord_common::update::previous(&paths).and_then(|previous| previous.replaced_by).unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned());
        if roll_back {
            match endcord_common::update::roll_back(&paths, &install) {
                Ok(Some(version)) => {
                    let mut config = Config::load(&paths);
                    config.skip_version = Some(replaced_by.clone());
                    config.auto_update = false;
                    _ = config.save(&paths);
                    println!("went back to Endcord {version}; {replaced_by} won't be installed again, and automatic updates are off");
                }
                Ok(None) => println!("there's no earlier version to go back to"),
                Err(error) => {
                    eprintln!("couldn't go back: {error}");
                    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or(0);
                    let problem = format!("Couldn't go back to the previous version: {error}");
                    _ = endcord_common::update::report_problem(&paths, env!("CARGO_PKG_VERSION"), problem, now);
                }
            }
        } else if endcord_common::update::never_started(&paths) {
            let broken = replaced_by.as_str();
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or(0);
            match endcord_common::update::roll_back(&paths, &install) {
                Ok(Some(version)) => {
                    let mut config = Config::load(&paths);
                    config.skip_version = Some(broken.to_owned());
                    config.auto_update = false;
                    _ = config.save(&paths);
                    endcord_common::boot::forget(&paths);
                    let problem = format!(
                        "Discord closed early on every start with Endcord {broken}, so Endcord went back to {version}. Updates are off until you turn them on."
                    );
                    println!("{problem}");
                    _ = endcord_common::update::report_problem(&paths, &version, problem, now);
                }
                Ok(None) => {}
                Err(error) => eprintln!("couldn't go back from {broken}, which keeps closing early: {error}"),
            }
        } else {
            if !no_update {
                look_for_update(&paths);
            }
            match endcord_common::update::apply_staged(&paths, &install, env!("CARGO_PKG_VERSION")) {
                Ok(Some(version)) => println!("updated Endcord to {version}"),
                Ok(None) => {}
                Err(error) => eprintln!("couldn't apply the staged update, starting the current version: {error}"),
            }
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or(0);
            if let Some(integrity) = endcord_common::update::check_installed(&paths, &install, now)
                && let Some(file) = integrity.changed
            {
                eprintln!("{file} changed after the update to {} put it in", integrity.version);
            }
        }
    }
    let Some(library) = dll.or_else(bundled_dll) else {
        eprintln!("{LOADER_FILE} isn't next to this program; pass --dll");
        return ExitCode::from(1);
    };
    let mut child = match spawn(&Preload { exe: &exe, library: &library, home: home.as_deref(), args: &[] }) {
        Ok(child) => child,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
    };
    println!("Discord pid {}", child.id());
    let Some(status) = wait_for_status(&paths, &mut child, Duration::from_secs(30)) else {
        if mac {
            eprintln!("Endcord didn't report from Discord, so macOS most likely dropped DYLD_INSERT_LIBRARIES and Discord runs without it");
        } else {
            eprintln!("Endcord didn't report from Discord within 30 seconds; see {}", paths.log().display());
        }
        return ExitCode::from(3);
    };
    let found = status.locators.iter().filter(|locator| locator.found.is_some()).count();
    println!("state {}, {found} of {} lookups found something in {} ms", status.state, status.locators.len(), status.scan_ms);
    if let Some(problem) = status.problem {
        println!("problem: {problem}");
    }
    for hook in status.hooks {
        println!("hook {}: {}", hook.name, if hook.active { "active".to_owned() } else { hook.problem.unwrap_or_default() });
    }
    let running = status.plugins.iter().filter(|plugin| plugin.running).count();
    println!("{running} of {} plugins running", status.plugins.len());
    if matches!(status.state.as_str(), "running" | REPORT_ONLY) { ExitCode::SUCCESS } else { ExitCode::from(3) }
}

#[cfg(not(any(windows, unix)))]
fn main() -> ExitCode {
    if let Some(result) = catalog_command() {
        return result;
    }
    eprintln!("Endcord Phoenix's launcher runs on Windows, Linux and macOS");
    ExitCode::from(1)
}

/// How long a check is trusted before GitHub is asked again
#[cfg(any(windows, unix))]
const CHECK_EVERY_MS: u64 = 60 * 60 * 1000;
/// How long a check that failed is trusted
#[cfg(any(windows, unix))]
const RETRY_FAILED_MS: u64 = 10 * 60 * 1000;

/// A command-line path made absolute against the working folder, or left as it is
#[cfg(any(windows, unix))]
fn absolute(text: String) -> PathBuf {
    let path = PathBuf::from(text);
    std::path::absolute(&path).unwrap_or(path)
}

/// False for a build from source (`target/debug`, `target/release`), which a release never replaces
#[cfg(any(windows, unix))]
fn installed_copy(install: &std::path::Path) -> bool {
    let name = |path: Option<&std::path::Path>| path.and_then(|path| path.file_name()).map(|name| name.to_string_lossy().to_lowercase());
    let built = matches!(name(Some(install)).as_deref(), Some("debug" | "release")) && name(install.parent()).as_deref() == Some("target");
    !built
}

/// Checks immediately, even when automatic updates are off. Offline mode still applies.
#[cfg(any(windows, unix))]
fn check_now(paths: &endcord_common::Paths) {
    use endcord_common::update;
    use endcord_launcher::updater;

    if endcord_common::Config::load(paths).offline_mode {
        println!("update check: offline mode is on");
        return;
    }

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

/// Stages a newer release when the config allows. A failure is printed and Discord starts anyway.
#[cfg(any(windows, unix))]
fn look_for_update(paths: &endcord_common::Paths) {
    use endcord_common::Config;
    use endcord_common::update;
    use endcord_launcher::updater;

    let config = Config::load(paths);
    if !config.auto_update || config.offline_mode {
        return;
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or(0);
    // A failed check (no release yet, no network) is asked again sooner than a good one, but not on every start, since
    // Discord waits for it
    let recent = update::load_check(paths).filter(|check| {
        let wait = if check.problem.is_none() { CHECK_EVERY_MS } else { RETRY_FAILED_MS };
        check.current == env!("CARGO_PKG_VERSION") && now.saturating_sub(check.checked_at) < wait
    });
    let check = recent.unwrap_or_else(|| updater::check(paths));
    if let Some(problem) = &check.problem {
        println!("update check: {problem}");
        return;
    }
    if !check.available {
        return;
    }
    let latest = check.latest.clone().unwrap_or_default();
    if update::is_skipped(&Config::load(paths), &latest) || update::staged(paths).is_some_and(|staged| staged.version == latest.trim_start_matches('v')) {
        return;
    }
    println!("downloading Endcord {latest}");
    match updater::download(paths) {
        Ok(staged) => println!("downloaded Endcord {}", staged.version),
        Err(problem) => eprintln!("couldn't download the update, starting the current version: {problem}"),
    }
}

#[cfg(unix)]
fn handle_desktop_install(paths: &endcord_common::Paths, install: bool) -> ExitCode {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        eprintln!("HOME isn't set");
        return ExitCode::from(1);
    };
    let apps = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".local/share"))
        .join("applications");
    let autostart = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".config"))
        .join("autostart/endcord-phoenix.desktop");
    let desktop = apps.join("endcord-phoenix.desktop");
    if !install {
        match std::fs::remove_file(&desktop) {
            Ok(()) => println!("removed {}", desktop.display()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => println!("{} wasn't installed", desktop.display()),
            Err(error) => {
                eprintln!("couldn't remove {}: {error}", desktop.display());
                return ExitCode::from(1);
            }
        }
        _ = std::fs::remove_file(&autostart);
        _ = std::process::Command::new("update-desktop-database").arg(&apps).status();
        return ExitCode::SUCCESS;
    }
    let Ok(self_exe) = std::env::current_exe() else {
        eprintln!("couldn't locate endcord-launch");
        return ExitCode::from(1);
    };
    let Some(src_dir) = self_exe.parent() else {
        eprintln!("couldn't locate endcord-launch's folder");
        return ExitCode::from(1);
    };
    let bin_dir = paths.root.join("bin");
    if let Err(error) = std::fs::create_dir_all(&bin_dir) {
        eprintln!("couldn't create {}: {error}", bin_dir.display());
        return ExitCode::from(1);
    }
    let files = ["endcord-launch", endcord_common::LOADER_FILE, "endcord-check"];
    for name in files {
        let src = src_dir.join(name);
        if !src.is_file() {
            if name == "endcord-check" {
                continue;
            }
            eprintln!("missing {} next to endcord-launch", src.display());
            return ExitCode::from(1);
        }
        let dst = bin_dir.join(name);
        if src.canonicalize().ok() != dst.canonicalize().ok() {
            // Unlink before copy so a running process's mmap'd shared library isn't overwritten in place
            _ = std::fs::remove_file(&dst);
            if let Err(error) = std::fs::copy(&src, &dst) {
                eprintln!("couldn't copy {} to {}: {error}", src.display(), dst.display());
                return ExitCode::from(1);
            }
        }
    }
    let icon = [
        home.join(".local/opt/discord-canary/discord.png"),
        PathBuf::from("/usr/share/pixmaps/discord-canary.png"),
        PathBuf::from("/usr/share/pixmaps/discord.png"),
    ]
    .into_iter()
    .find(|p| p.is_file())
    .map(|p| p.display().to_string())
    .unwrap_or_else(|| "discord".to_owned());
    let escape_exec = |s: &str| -> String {
        let mut out = String::with_capacity(s.len());
        for ch in s.chars() {
            match ch {
                '"' | '`' | '$' | '\\' => {
                    out.push('\\');
                    out.push(ch);
                }
                '%' => out.push_str("%%"),
                _ => out.push(ch),
            }
        }
        out
    };
    let launcher = bin_dir.join("endcord-launch");
    let default_root = endcord_common::Paths::discover().root;
    let home_arg = if paths.root != default_root { format!(" --home \"{}\"", escape_exec(&paths.root.to_string_lossy())) } else { String::new() };
    let entry = format!(
        "[Desktop Entry]\nName=Discord Phoenix (Endcord)\nComment=Discord Phoenix with Endcord\nExec=\"{}\"{home_arg} --restart\nIcon={icon}\nType=Application\nCategories=Network;InstantMessaging;\nStartupWMClass=discord\n",
        escape_exec(&launcher.to_string_lossy())
    );
    if let Err(error) = std::fs::create_dir_all(&apps).and_then(|()| std::fs::write(&desktop, entry)) {
        eprintln!("couldn't write {}: {error}", desktop.display());
        return ExitCode::from(1);
    }
    _ = std::process::Command::new("update-desktop-database").arg(&apps).status();
    println!("installed Endcord to {} and wrote {}", bin_dir.display(), desktop.display());
    ExitCode::SUCCESS
}

#[cfg(all(test, any(windows, unix)))]
mod tests {
    use super::installed_copy;

    #[test]
    fn a_build_from_source_is_not_an_installed_copy() {
        assert!(!installed_copy(std::path::Path::new("src/EndcordNative/target/release")));
        assert!(!installed_copy(std::path::Path::new("src/EndcordNative/target/debug")));
        assert!(installed_copy(std::path::Path::new("home/me/.local/share/EndcordPhoenix")));
        assert!(installed_copy(std::path::Path::new("opt/EndcordPhoenix/release")), "a folder called release outside target is an install");
    }
}
