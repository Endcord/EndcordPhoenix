#![cfg(any(target_os = "linux", windows))]

use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use endcord_common::{Paths, sha256, update};

#[test]
#[ignore = "requires an unpacked release archive and OpenSSL"]
fn packaged_install_signed_update_and_rollback() {
    let packaged = PathBuf::from(std::env::var_os("ENDCORD_PACKAGE_DIR").expect("set ENDCORD_PACKAGE_DIR to the unpacked release"));
    let previous_package = std::env::var_os("ENDCORD_PREVIOUS_PACKAGE_DIR").map(PathBuf::from);
    let root = std::env::temp_dir().join(format!("endcord-package-smoke-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let _cleanup = Scratch(root.clone());
    let paths = Paths::at(root.join("home"));
    let install = root.join("install");
    fs::create_dir(&install).unwrap();

    let mut previous = Vec::new();
    let mut files = Vec::new();
    let mut sums = String::new();
    for &name in update::platform_updatable() {
        let bytes = fs::read(packaged.join(name)).unwrap();
        writeln!(sums, "{}  {name}", sha256::hex(&bytes)).unwrap();
        fs::copy(packaged.join(name), install.join(name)).unwrap();
        assert_eq!(fs::read(install.join(name)).unwrap(), bytes);
        let old = match &previous_package {
            Some(package) => fs::read(package.join(name)).unwrap(),
            None => {
                let mut fixture = bytes.clone();
                fixture.extend_from_slice(b"previous release fixture");
                fixture
            }
        };
        fs::write(install.join(name), &old).unwrap();
        previous.push((name, old));
        files.push((name.to_owned(), bytes));
    }
    writeln!(sums, "version v0.2.0").unwrap();
    fs::write(root.join("SHA256SUMS"), &sums).unwrap();

    let openssl = |args: &[&str]| {
        let output = Command::new("openssl").current_dir(&root).args(args).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        output.stdout
    };
    openssl(&["ecparam", "-name", "prime256v1", "-genkey", "-noout", "-out", "ephemeral.pem"]);
    let public = openssl(&["ec", "-in", "ephemeral.pem", "-pubout", "-outform", "DER"]);
    let public = public[public.len() - 65..].iter().fold(String::new(), |mut output, byte| {
        write!(output, "{byte:02x}").unwrap();
        output
    });
    let signature = openssl(&["dgst", "-sha256", "-sign", "ephemeral.pem", "SHA256SUMS"]);
    assert!(update::check_signature(sums.as_bytes(), None, &[&public]).is_err());
    update::check_signature(sums.as_bytes(), Some(&signature), &[&public]).unwrap();

    let sums = update::parse_sums(&sums);
    for (name, bytes) in &files {
        update::verify(name, bytes, &sums).unwrap();
    }
    update::stage(&paths, &files, "0.2.0", 0).unwrap();
    assert_eq!(update::apply_staged(&paths, &install, "0.1.0").unwrap().as_deref(), Some("0.2.0"));
    assert!(update::check_installed(&paths, &install, 0).unwrap().changed.is_none());
    assert_eq!(update::roll_back(&paths, &install).unwrap().as_deref(), Some("0.1.0"));
    for (name, bytes) in previous {
        assert_eq!(fs::read(install.join(name)).unwrap(), bytes, "{name}");
    }
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
