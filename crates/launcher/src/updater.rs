//! The updater's network half. The logic is in `endcord_common::update`. Every file comes over WinHTTP and is checked
//! against the release's SHA256SUMS and for being a whole x86-64 binary before anything is staged.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use endcord_common::update::{self, Check, Release, Staged, repository};
use endcord_common::{Config, Paths};

use crate::http;

const GITHUB_JSON: &str = "application/vnd.github+json";
/// A release's files are a few MB each
const FILE_LIMIT: usize = 64 << 20;
const API_LIMIT: usize = 4 << 20;
const SUMS_LIMIT: usize = 64 << 10;
/// A DER ECDSA signature is at most 72 bytes
const SIGNATURE_LIMIT: usize = 1 << 10;
const API_TIMEOUT: Duration = Duration::from_secs(20);
const FILE_TIMEOUT: Duration = Duration::from_secs(120);

fn now_millis() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or(0)
}

fn get_json(url: &str) -> Result<Vec<u8>, String> {
    http::get(url, Some(GITHUB_JSON), API_LIMIT, API_TIMEOUT)
}

/// Asks GitHub for the newest release and compares it with this build. The answer is saved for Discord's Updater page.
pub fn check(paths: &Paths) -> Check {
    let config = Config::load(paths);
    let repository = repository(&config);
    let current = env!("CARGO_PKG_VERSION");
    let result = if config.prerelease_updates {
        get_json(&format!("https://api.github.com/repos/{repository}/releases?per_page=30")).and_then(|body| {
            let releases: Vec<Release> = serde_json::from_slice(&body).map_err(|error| format!("GitHub's answer didn't parse: {error}"))?;
            update::newest(&releases, true).cloned().ok_or_else(|| format!("{repository} has no releases yet"))
        })
    } else {
        get_json(&format!("https://api.github.com/repos/{repository}/releases/latest"))
            .and_then(|body| serde_json::from_slice::<Release>(&body).map_err(|error| format!("GitHub's answer didn't parse: {error}")))
    };
    let check = match result {
        Ok(release) => {
            let mut check = update::compare(current, &release, now_millis());
            let latest = check.latest.as_deref().map(|tag| tag.trim_start_matches('v'));
            if check.available && latest.is_some_and(|latest| update::is_skipped(&config, latest)) {
                check.available = false;
                check.problem = None;
                check.skipped = check.latest.clone();
            }
            check
        }
        Err(problem) => Check {
            current: current.to_owned(),
            latest: None,
            available: false,
            notes: None,
            page: None,
            archive: None,
            files: Vec::new(),
            sums: None,
            signature: None,
            skipped: None,
            checked_at: now_millis(),
            problem: Some(if problem.contains("404") { format!("{repository} has no published release yet") } else { problem }),
        },
    };
    _ = update::save_check(paths, &check);
    check
}

/// Downloads the files the last check found, checks each one, and stages them. [`update::apply_staged`] puts them in
/// place. Nothing is staged unless every file checks out.
pub fn download(paths: &Paths) -> Result<Staged, String> {
    let check = update::load_check(paths).ok_or("check for updates first")?;
    if !check.available {
        return Err("this build is already the newest".into());
    }
    if let Some(problem) = &check.problem {
        return Err(problem.clone());
    }
    if check.latest.as_deref().is_some_and(|latest| update::is_skipped(&Config::load(paths), latest)) {
        return Err("that's the version you went back from".into());
    }
    let sums_asset = check.sums.as_ref().ok_or("the release has no SHA256SUMS")?;
    let sums = http::get(&sums_asset.url, None, SUMS_LIMIT, API_TIMEOUT)?;
    if !update::SIGNING_KEYS.is_empty() {
        let signature = match &check.signature {
            Some(asset) => Some(http::get(&asset.url, None, SIGNATURE_LIMIT, API_TIMEOUT)?),
            None => None,
        };
        update::check_signature(&sums, signature.as_deref(), update::SIGNING_KEYS)?;
        // The version is signed along with the hashes, so an old signed release can't come back under a newer tag
        let latest = check.latest.as_deref().unwrap_or_default().trim_start_matches('v');
        if update::sums_version(&String::from_utf8_lossy(&sums)).map(|version| version.trim_start_matches('v')) != Some(latest) {
            return Err(format!("{} doesn't say it's for {latest}, so nothing was installed", update::SUMS));
        }
    }
    let sums = update::parse_sums(&String::from_utf8_lossy(&sums));
    let mut files = Vec::new();
    for asset in &check.files {
        if asset.size > FILE_LIMIT as u64 {
            return Err(format!("{} is {} MB, more than an Endcord file should be", asset.name, asset.size >> 20));
        }
        let bytes = http::get(&asset.url, None, FILE_LIMIT, FILE_TIMEOUT).map_err(|problem| format!("{}: {problem}", asset.name))?;
        update::verify(&asset.name, &bytes, &sums)?;
        files.push((asset.name.clone(), bytes));
    }
    let version = check.latest.clone().unwrap_or_default();
    update::stage(paths, &files, version.trim_start_matches('v'), now_millis()).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_with_a_problem_downloads_nothing() {
        let root = std::env::temp_dir().join(format!("endcord-updater-{}", std::process::id()));
        let paths = Paths::at(root.clone());
        let release = Release {
            tag_name: "v99.0.0".into(),
            name: None,
            html_url: String::new(),
            body: None,
            draft: false,
            prerelease: false,
            published_at: None,
            assets: Vec::new(),
        };
        update::save_check(&paths, &update::compare("0.1.0", &release, 1)).unwrap();
        assert_eq!(download(&paths).unwrap_err(), format!("v99.0.0 has no {} to install", endcord_common::LOADER_FILE));
        _ = std::fs::remove_dir_all(root);
    }
}
