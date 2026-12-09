//! `endcord-check [Discord.exe] [--json]`: runs everything the loader looks for against a Discord build on disk and
//! says what works there. Exits with 1 when something doesn't.

#[cfg(windows)]
fn main() {
    use endcord_sigscan::{Image, Layout};

    let mut json = false;
    let mut path = None;
    for arg in std::env::args_os().skip(1) {
        match arg.to_str() {
            Some("--json") => json = true,
            Some("-h" | "--help") => {
                println!("endcord-check [Discord.exe] [--json]\nChecks what Endcord finds in a Discord Phoenix build. Without a path, the installed one.");
                return;
            }
            _ => path = Some(std::path::PathBuf::from(arg)),
        }
    }
    let path = path.unwrap_or_else(|| {
        let local = std::env::var_os("LOCALAPPDATA").unwrap_or_default();
        std::path::PathBuf::from(local).join("DiscordPhoenix").join("app").join("Discord.exe")
    });
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("{}: {error}", path.display());
            std::process::exit(2);
        }
    };
    let image = match Image::parse(&bytes, Layout::File) {
        Ok(image) => image,
        Err(error) => {
            eprintln!("{} isn't a Windows executable Endcord can read: {error}", path.display());
            std::process::exit(2);
        }
    };
    let fingerprint = endcord::scan::fingerprint(&bytes).unwrap_or_default();
    let checks = endcord::check::run(&image);
    let failed = checks.iter().filter(|check| !check.ok()).count();

    if json {
        let report = serde_json::json!({ "path": path.display().to_string(), "fingerprint": fingerprint, "checks": checks });
        println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
    } else {
        println!("{} (build {fingerprint})\n", path.display());
        let width = checks.iter().map(|check| check.name.len()).max().unwrap_or(0);
        for check in &checks {
            match &check.result {
                Ok(found) => println!("  ok    {:width$}  {found}", check.name),
                Err(problem) => println!("  FAIL  {:width$}  {problem}\n        {:width$}  turns off: {}", check.name, "", check.feature),
            }
        }
        println!();
        match failed {
            0 => println!("All {} checks pass. Endcord works on this build.", checks.len()),
            _ => println!("{failed} of {} checks fail. What they turn off stays off; the rest works.", checks.len()),
        }
    }
    std::process::exit(i32::from(failed > 0));
}

#[cfg(not(windows))]
fn main() {
    eprintln!("endcord-check reads Windows builds of Discord Phoenix; build it for Windows");
    std::process::exit(2);
}
