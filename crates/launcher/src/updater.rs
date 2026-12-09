//! The network half of the updater: asks GitHub for the newest release and downloads its Windows archive. The logic
//! (versions, which file is ours, staging) is `endcord_common::update`; this file only moves bytes.
//!
//! It uses the `curl.exe` and `tar.exe` that ship with Windows 10 and later, so the launcher needs no TLS stack of its
//! own. Requests carry a generic user agent and nothing about the user.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use endcord_common::update::{self, Check, Release, Staged, repository};
use endcord_common::{Config, Paths};

const USER_AGENT: &str = "EndcordPhoenix-updater";
/// Seconds a request may take before it is abandoned
const TIMEOUT: &str = "30";
/// The largest archive downloaded; a release is a few MB
const ARCHIVE_LIMIT: u64 = 200 << 20;

fn now_millis() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or(0)
}

fn curl() -> Command {
    #[cfg(windows)]
    {
        // The system copy, by full path, so a curl.exe dropped into the working folder isn't the one run.
        let system = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        let mut command = Command::new(system.join("System32").join("curl.exe"));
        hide_window(&mut command);
        command
    }
    #[cfg(not(windows))]
    {
        Command::new("curl")
    }
}

#[cfg(windows)]
fn hide_window(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

/// GETs `url` and returns the body. Only https.
fn get(url: &str) -> Result<Vec<u8>, String> {
    if !url.starts_with("https://") {
        return Err("only https addresses are fetched".into());
    }
    let output = curl()
        .args(["--fail", "--silent", "--show-error", "--location", "--max-time", TIMEOUT, "--proto", "=https", "--user-agent", USER_AGENT])
        .args(["--header", "Accept: application/vnd.github+json"])
        .arg(url)
        .output()
        .map_err(|error| format!("couldn't run curl: {error}"))?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if message.is_empty() { format!("the request to {url} failed") } else { message });
    }
    Ok(output.stdout)
}

/// Asks GitHub for the newest release and compares it with this build. The answer is saved for Discord's Updater page.
pub fn check(paths: &Paths) -> Check {
    let config = Config::load(paths);
    let repository = repository(&config);
    let current = env!("CARGO_PKG_VERSION");
    let result = if config.prerelease_updates {
        get(&format!("https://api.github.com/repos/{repository}/releases?per_page=30")).and_then(|body| {
            let releases: Vec<Release> = serde_json::from_slice(&body).map_err(|error| format!("GitHub's answer didn't parse: {error}"))?;
            update::newest(&releases, true).cloned().ok_or_else(|| format!("{repository} has no releases yet"))
        })
    } else {
        get(&format!("https://api.github.com/repos/{repository}/releases/latest"))
            .and_then(|body| serde_json::from_slice::<Release>(&body).map_err(|error| format!("GitHub's answer didn't parse: {error}")))
    };
    let check = match result {
        Ok(release) => update::compare(current, &release, now_millis()),
        Err(problem) => Check {
            current: current.to_owned(),
            latest: None,
            available: false,
            notes: None,
            page: None,
            archive: None,
            checked_at: now_millis(),
            problem: Some(if problem.contains("404") { format!("{repository} has no published release yet") } else { problem }),
        },
    };
    _ = update::save_check(paths, &check);
    check
}

/// Downloads the archive the last check found, unpacks it and stages it; [`update::apply_staged`] puts it in place.
pub fn download(paths: &Paths) -> Result<Staged, String> {
    let check = update::load_check(paths).ok_or("check for updates first")?;
    if !check.available {
        return Err("this build is already the newest".into());
    }
    let archive = check.archive.clone().ok_or_else(|| check.problem.clone().unwrap_or_else(|| "the release has no Windows archive".into()))?;
    if archive.size > ARCHIVE_LIMIT {
        return Err(format!("the archive is {} MB, which is more than an Endcord release should be", archive.size >> 20));
    }
    let version = check.latest.clone().unwrap_or_default();
    // A folder of this process's own: a second check (or a relaunch) during a download must not delete this one's
    let work = paths.updates().join(format!("download-{}", std::process::id()));
    _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|error| error.to_string())?;
    let zip = work.join("release.zip");
    let output = curl()
        .args(["--fail", "--silent", "--show-error", "--location", "--max-time", "300", "--proto", "=https", "--user-agent", USER_AGENT])
        .arg("--max-filesize")
        .arg(ARCHIVE_LIMIT.to_string())
        .arg("--output")
        .arg(&zip)
        .arg(&archive.url)
        .output()
        .map_err(|error| format!("couldn't run curl: {error}"))?;
    if !output.status.success() {
        return Err(format!("the download failed: {}", String::from_utf8_lossy(&output.stderr).trim()));
    }
    let unpacked = work.join("unpacked");
    std::fs::create_dir_all(&unpacked).map_err(|error| error.to_string())?;
    unzip(&zip, &unpacked)?;
    let staged = update::stage(paths, &unpacked, version.trim_start_matches('v'), now_millis()).map_err(|error| error.to_string())?;
    _ = std::fs::remove_dir_all(&work);
    Ok(staged)
}

fn unzip(zip: &Path, into: &Path) -> Result<(), String> {
    #[cfg(windows)]
    let mut command = {
        let system = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        let mut command = Command::new(system.join("System32").join("tar.exe"));
        hide_window(&mut command);
        command.arg("-xf").arg(zip).arg("-C").arg(into);
        command
    };
    #[cfg(not(windows))]
    let mut command = {
        let mut command = Command::new("unzip");
        command.arg("-q").arg(zip).arg("-d").arg(into);
        command
    };
    let output = command.output().map_err(|error| format!("couldn't unpack the archive: {error}"))?;
    if output.status.success() { Ok(()) } else { Err(format!("couldn't unpack the archive: {}", String::from_utf8_lossy(&output.stderr).trim())) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_http_is_refused() {
        assert!(get("http://example.invalid/").is_err());
        assert!(get("file:///C:/Windows/win.ini").is_err());
    }
}
