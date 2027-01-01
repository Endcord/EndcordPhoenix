#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(all(target_arch = "x86_64", any(windows, target_os = "linux")))]
mod setup {
    use endcord_common::update::{self, Release, Version};
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    const API: &str = "https://api.github.com/repos/Endcord/EndcordPhoenix/releases/latest";
    const RELEASES: &str = "https://github.com/Endcord/EndcordPhoenix/releases/download";
    const LIMIT: usize = 64 << 20;

    struct Payload {
        tag: String,
        files: Vec<(String, Vec<u8>)>,
    }

    fn release_tag(release: &Release) -> Result<&str, String> {
        let version = release.version().ok_or("invalid release version")?;
        let exact = format!("v{}.{}.{}", version.major, version.minor, version.patch);
        if release.draft || release.prerelease || release.tag_name != exact || !version.pre.is_empty() {
            return Err("expected a stable release".into());
        }
        if Version::parse(env!("CARGO_PKG_VERSION")).is_some_and(|current| version < current) {
            return Err("the release is older than this installer".into());
        }
        Ok(&release.tag_name)
    }

    fn download(get: impl Fn(&str, usize) -> Result<Vec<u8>, String>) -> Result<Payload, String> {
        let release: Release = serde_json::from_slice(&get(API, 4 << 20)?).map_err(|error| format!("invalid release: {error}"))?;
        let tag = release_tag(&release)?;
        let file = |name: &str, limit: usize| -> Result<Vec<u8>, String> {
            let mut assets = release.assets.iter().filter(|asset| asset.name == name);
            let asset = assets.next().ok_or_else(|| format!("release is missing {name}"))?;
            let url = format!("{RELEASES}/{tag}/{name}");
            if assets.next().is_some() || asset.url != url || asset.size == 0 || asset.size > limit as u64 {
                return Err(format!("invalid release asset: {name}"));
            }
            let bytes = get(&url, limit)?;
            if bytes.len() as u64 != asset.size {
                return Err(format!("{name} has the wrong size"));
            }
            Ok(bytes)
        };

        let sums = file(update::SUMS, 64 << 10)?;
        let signature = file(update::SIGNATURE, 1024)?;
        if update::SIGNING_KEYS.is_empty() {
            return Err("no release signing keys".into());
        }
        update::check_signature(&sums, Some(&signature), update::SIGNING_KEYS)?;
        let text = std::str::from_utf8(&sums).map_err(|_| "invalid checksum file")?;
        if update::sums_version(text) != Some(tag) {
            return Err("signed checksums name a different release".into());
        }
        let sums = update::parse_sums(text);
        let mut files = Vec::new();
        for &name in update::platform_updatable() {
            let bytes = file(name, LIMIT)?;
            update::verify(name, &bytes, &sums)?;
            files.push((name.to_owned(), bytes));
        }
        Ok(Payload { tag: tag.to_owned(), files })
    }

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Result<Self, String> {
            let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|error| error.to_string())?.as_nanos();
            let path = std::env::temp_dir().join(format!("endcord-setup-{}-{stamp}", std::process::id()));
            let builder = fs::DirBuilder::new();
            #[cfg(unix)]
            let mut builder = builder;
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.create(&path).map_err(|error| format!("couldn't create temporary folder: {error}"))?;
            Ok(Self(path))
        }

        fn write(&self, payload: &Payload) -> Result<(), String> {
            for (name, bytes) in &payload.files {
                let mut options = OpenOptions::new();
                options.write(true).create_new(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.mode(0o700);
                }
                options.open(self.0.join(name)).and_then(|mut file| file.write_all(bytes)).map_err(|error| format!("couldn't write {name}: {error}"))?;
            }
            Ok(())
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            _ = fs::remove_dir_all(&self.0);
        }
    }

    fn installation_home() -> Result<PathBuf, String> {
        let folder = endcord_common::data_folder(std::env::consts::OS, |name| std::env::var_os(name).map(PathBuf::from));
        if !folder.is_absolute() {
            return Err("couldn't find your user data folder".into());
        }
        let home = std::env::var_os(endcord_common::HOME_VARIABLE).map(PathBuf::from).unwrap_or_else(|| folder.join("EndcordPhoenix"));
        if !home.is_absolute() {
            return Err("Endcord's home must be an absolute path".into());
        }
        Ok(home)
    }

    fn install(payload: &Payload, home: &Path) -> Result<(), String> {
        let scratch = Scratch::new()?;
        scratch.write(payload)?;
        let launcher = if cfg!(windows) { "endcord-launch.exe" } else { "endcord-launch" };
        // Check again after downloading.
        if installation_home()? != home {
            return Err("the install folder changed".into());
        }
        let status = std::process::Command::new(scratch.0.join(launcher))
            .current_dir(&scratch.0)
            .arg("--home")
            .arg(home)
            .arg("--install")
            .status()
            .map_err(|error| format!("couldn't run the verified launcher: {error}"))?;
        if status.success() { Ok(()) } else { Err(format!("installation failed ({status})")) }
    }

    #[cfg(windows)]
    pub(super) fn dialog(text: &str, flags: u32) -> i32 {
        use windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW;
        let text: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
        let title: Vec<u16> = "Endcord Phoenix Setup".encode_utf16().chain(Some(0)).collect();
        // SAFETY: both strings are NUL-terminated and live through the call.
        unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), flags) }
    }

    #[cfg(windows)]
    fn confirm() -> bool {
        use windows_sys::Win32::UI::WindowsAndMessaging::{IDYES, MB_DEFBUTTON2, MB_ICONQUESTION, MB_YESNO};
        dialog(
            "Install Endcord Phoenix for this user? Close Discord Phoenix first. The latest signed release will be downloaded from GitHub.",
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
        ) == IDYES
    }

    #[cfg(target_os = "linux")]
    fn dialog(program: &str, args: &[&str]) -> Option<bool> {
        match std::process::Command::new(program).args(args).status() {
            Ok(status) => Some(status.success()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => Some(false),
        }
    }

    #[cfg(target_os = "linux")]
    fn confirm() -> bool {
        use std::io::{IsTerminal, Write};
        let prompt = "Install or update Endcord Phoenix for this user? Close Discord Phoenix first. The latest signed release will be downloaded from GitHub.";
        if std::io::stdin().is_terminal() {
            print!("{prompt} [y/N] ");
            _ = std::io::stdout().flush();
            let mut line = String::new();
            return std::io::stdin().read_line(&mut line).is_ok() && matches!(line.trim(), "y" | "Y" | "yes" | "Yes");
        }
        dialog("kdialog", &["--title", "Endcord Phoenix Setup", "--yesno", prompt])
            .or_else(|| dialog("zenity", &["--question", "--title", "Endcord Phoenix Setup", "--text", prompt]))
            .unwrap_or(false)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn show_message(text: &str, error: bool) {
        use std::io::IsTerminal;
        if std::io::stdin().is_terminal() {
            if error {
                eprintln!("{text}");
            } else {
                println!("{text}");
            }
            return;
        }
        let kind = if error { "--error" } else { "--msgbox" };
        if dialog("kdialog", &["--title", "Endcord Phoenix Setup", kind, text]).is_none() {
            let kind = if error { "--error" } else { "--info" };
            _ = dialog("zenity", &["--title", "Endcord Phoenix Setup", kind, "--text", text]);
        }
    }

    pub fn run() -> Result<(), String> {
        let verify = match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
            [] => false,
            [flag] if flag == "--verify" => true,
            _ => return Err("usage: endcord-setup [--verify]".into()),
        };
        let home = if verify {
            None
        } else {
            if !confirm() {
                return Ok(());
            }
            Some(installation_home()?)
        };
        if !verify {
            println!("Downloading signed release...");
        }
        let payload = download(|url, limit| endcord_launcher::http::get(url, None, limit, Duration::from_secs(120)))?;
        if let Some(home) = home {
            install(&payload, &home)?;
            let done = format!("Endcord Phoenix {} installed. Open it from your application menu.", payload.tag);
            #[cfg(windows)]
            dialog(&done, windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONINFORMATION);
            #[cfg(target_os = "linux")]
            show_message(&done, false);
        } else {
            println!("Verified {} ({} files)", payload.tag, payload.files.len());
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn rejects_non_stable_and_malformed_tags_before_fetching_assets() {
            for tag in ["v0.1.0/../x", "v0.1.0-beta", "v0.1", "v0.0.1"] {
                let json = format!(r#"{{"tag_name":"{tag}","assets":[]}}"#);
                assert!(
                    download(|url, _| {
                        assert_eq!(url, API);
                        Ok(json.as_bytes().to_vec())
                    })
                    .is_err()
                );
            }
        }

        #[test]
        fn refuses_a_release_without_checksums() {
            let result = download(|url, _| {
                assert_eq!(url, API);
                Ok(br#"{"tag_name":"v99.0.0","assets":[]}"#.to_vec())
            });
            assert_eq!(result.err().as_deref(), Some("release is missing SHA256SUMS"));
        }

        #[test]
        fn rejects_a_bad_signature_before_downloading_binaries() {
            let tag = "v99.0.0";
            let assets = [update::SUMS, update::SIGNATURE].map(|name| {
                serde_json::json!({
                    "name": name, "browser_download_url": format!("{RELEASES}/{tag}/{name}"), "size": 1
                })
            });
            let json = serde_json::json!({"tag_name": tag, "assets": assets});
            let result = download(|url, _| {
                if url == API {
                    Ok(json.to_string().into_bytes())
                } else {
                    assert!(url.ends_with(update::SUMS) || url.ends_with(update::SIGNATURE));
                    Ok(vec![0])
                }
            });
            assert!(result.err().unwrap().contains("isn't signed"));
        }

        #[test]
        fn fresh_temp_files_are_not_overwritten() {
            let scratch = Scratch::new().unwrap();
            let payload = Payload { tag: "v0.1.0".into(), files: vec![("fixture".into(), b"hello".to_vec())] };
            scratch.write(&payload).unwrap();
            assert!(scratch.write(&payload).is_err());
            assert_eq!(fs::read(scratch.0.join("fixture")).unwrap(), b"hello");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(fs::metadata(&scratch.0).unwrap().permissions().mode() & 0o777, 0o700);
                assert_eq!(fs::metadata(scratch.0.join("fixture")).unwrap().permissions().mode() & 0o777, 0o700);
            }
        }
    }
}

#[cfg(all(target_arch = "x86_64", any(windows, target_os = "linux")))]
fn main() -> std::process::ExitCode {
    match setup::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            #[cfg(windows)]
            {
                setup::dialog(&error, windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONERROR);
            }
            #[cfg(target_os = "linux")]
            setup::show_message(&error, true);
            #[cfg(not(any(windows, target_os = "linux")))]
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(all(target_arch = "x86_64", any(windows, target_os = "linux"))))]
fn main() {
    eprintln!("Endcord Phoenix Setup supports Windows and Linux x86-64.");
}
