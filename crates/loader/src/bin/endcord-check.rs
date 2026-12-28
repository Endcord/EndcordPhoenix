//! `endcord-check [executable] [--json]`: runs everything the loader looks for against a Discord build on disk and
//! says what works there. Exits with 1 when something doesn't.

use std::path::PathBuf;

use endcord_sigscan::{Arch, Format, Image, Layout};

/// The installed Phoenix, preferring the current versioned Windows install
fn installed() -> Option<PathBuf> {
    if cfg!(windows) {
        let local = std::env::var_os("LOCALAPPDATA")?;
        endcord_common::windows_phoenix_exe(std::path::Path::new(&local))
    } else {
        None
    }
}

fn main() {
    let mut json = false;
    let mut path = None;
    let mut full = false;
    for arg in std::env::args_os().skip(1) {
        match arg.to_str() {
            Some("--full") => full = true,
            Some("--json") => json = true,
            Some("-h" | "--help") => {
                println!(
                    "endcord-check [executable] [--json] [--full]\nChecks what Endcord finds in a Discord Phoenix build. Without a path, the installed one on Windows."
                );
                return;
            }
            _ => path = Some(PathBuf::from(arg)),
        }
    }
    let Some(path) = path.or_else(installed) else {
        eprintln!("endcord-check needs the path of Discord Phoenix's executable here");
        std::process::exit(2);
    };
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
            eprintln!("{} isn't an executable Endcord can read: {error}", path.display());
            std::process::exit(2);
        }
    };
    let supported_build = image.format() == Format::Pe || (image.format() == Format::Elf && image.arch() == Arch::X86_64);
    let kind = match (image.format(), image.arch()) {
        (Format::Pe, _) => "Windows",
        (Format::Elf, Arch::X86_64) => "Linux x86-64",
        (Format::Elf, Arch::Aarch64) => "Linux or Android ARM64",
        (Format::MachO, Arch::X86_64) => "macOS Intel",
        (Format::MachO, Arch::Aarch64) => "macOS or iOS ARM64",
    };
    let fingerprint = endcord::scan::file_fingerprint(&bytes);
    let mut checks = endcord::check::run(&image);
    if full {
        checks.extend(endcord::check::extra(&image));
    }
    let failed = checks.iter().filter(|check| !check.ok()).count();

    if json {
        let report = serde_json::json!({ "path": path.display().to_string(), "kind": kind, "fingerprint": fingerprint, "checks": checks });
        println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
    } else {
        println!("{} ({kind}, build {fingerprint})\n", path.display());
        let width = checks.iter().map(|check| check.name.len()).max().unwrap_or(0);
        for check in &checks {
            match &check.result {
                Ok(found) => println!("  ok    {:width$}  {found}", check.name),
                Err(problem) => println!("  FAIL  {:width$}  {problem}\n        {:width$}  turns off: {}", check.name, "", check.feature),
            }
        }
        println!();
        let total = checks.len();
        match (failed, supported_build) {
            (0, true) => println!("All {total} checks pass. Endcord works on this build."),
            (_, true) => println!("{failed} of {total} checks fail. What they turn off stays off; the rest works."),
            (0, false) => println!("All {total} checks pass. Endcord only reports on this platform."),
            (_, false) => println!("{failed} of {total} checks fail. Endcord only reports on this platform."),
        }
    }
    std::process::exit(i32::from(failed > 0));
}
