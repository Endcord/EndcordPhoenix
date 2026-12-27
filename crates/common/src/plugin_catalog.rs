//! Offline preview and installation of release-key-signed plugin sources.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read};
use std::path::Path;

use serde::Deserialize;

mod lifecycle;
pub use lifecycle::{Plan, plan_install, plan_rollback};

use crate::{Paths, tab::valid_network_hosts, update, valid_plugin_id};

const MAX_INDEX: usize = 1 << 20;
const MAX_ENTRIES: usize = 512;
const MAX_CONFIG: usize = 4 << 20;
const MAX_SIGNATURE: usize = 72;
const DOMAIN: &[u8] = b"EndcordPhoenix plugin catalog v1\0";
const PERMISSIONS: &[&str] = &["gateway", "gateway-read", "gateway-write", "ui-actions", "state", "requests", "net", "users", "clipboard", "open"];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    schema: u8,
    plugins: Vec<Entry>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Entry {
    id: String,
    version: String,
    sha256: String,
    permissions: Vec<String>,
    network_hosts: Vec<String>,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn read_bounded(path: &Path, max: usize) -> io::Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > max as u64 {
        return Err(invalid("expected a regular, bounded file"));
    }
    let file = fs::File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(invalid("expected a regular file"));
    }
    let mut bytes = Vec::new();
    file.take(max as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > max {
        return Err(invalid("file is too large"));
    }
    Ok(bytes)
}

fn version_ok(version: &str) -> bool {
    if version.len() > 64 {
        return false;
    }
    let (main, pre) = version.split_once('-').map_or((version, None), |(main, pre)| (main, Some(pre)));
    let number =
        |part: &str| !part.is_empty() && (part.len() == 1 || !part.starts_with('0')) && part.bytes().all(|b| b.is_ascii_digit()) && part.parse::<u64>().is_ok();
    main.split('.').count() == 3
        && main.split('.').all(number)
        && pre.is_none_or(|pre| {
            pre.split('.').all(|part| {
                !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') && (!part.bytes().all(|b| b.is_ascii_digit()) || number(part))
            })
        })
}

fn hash_ok(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn permissions_ok(permissions: &[String]) -> bool {
    permissions.len() <= PERMISSIONS.len()
        && permissions.iter().enumerate().all(|(index, permission)| PERMISSIONS.contains(&permission.as_str()) && !permissions[..index].contains(permission))
}

fn catalog_id(id: &str) -> bool {
    valid_plugin_id(id)
        && !matches!(id, "con" | "prn" | "aux" | "nul")
        && !(id.len() == 4 && (id.starts_with("com") || id.starts_with("lpt")) && id.as_bytes()[3].is_ascii_digit())
        && !crate::BUILTIN.iter().any(|b| b.id == id)
        && !crate::RENAMED.iter().any(|(old, _)| *old == id)
}

fn validate(catalog: &Catalog) -> io::Result<()> {
    if catalog.schema != 1 || catalog.plugins.len() > MAX_ENTRIES {
        return Err(invalid("unsupported catalog schema or entry count"));
    }
    let mut ids = BTreeSet::new();
    for entry in &catalog.plugins {
        if !catalog_id(&entry.id) || !ids.insert(&entry.id) {
            return Err(invalid("invalid, duplicate or reserved catalog plugin id"));
        }
        if !version_ok(&entry.version)
            || !hash_ok(&entry.sha256)
            || !permissions_ok(&entry.permissions)
            || !valid_network_hosts(&entry.network_hosts)
            || (!entry.network_hosts.is_empty() && !entry.permissions.iter().any(|p| p == "net"))
        {
            return Err(invalid("invalid catalog version, source hash, permissions or network hosts"));
        }
    }
    Ok(())
}

fn verify(index: &[u8], signature: &[u8], keys: &[&str]) -> io::Result<Catalog> {
    if index.len() > MAX_INDEX || !(8..=MAX_SIGNATURE).contains(&signature.len()) || keys.is_empty() {
        return Err(invalid("catalog, signature or trust anchors missing or out of bounds"));
    }
    let mut message = Vec::with_capacity(DOMAIN.len() + index.len());
    message.extend_from_slice(DOMAIN);
    message.extend_from_slice(index);
    update::check_signature(&message, Some(signature), keys).map_err(|_| invalid("catalog signature is not trusted"))?;
    let catalog: Catalog = serde_json::from_slice(index).map_err(|_| invalid("invalid catalog JSON"))?;
    validate(&catalog)?;
    Ok(catalog)
}

pub fn read(index: &Path, signature: &Path) -> io::Result<Catalog> {
    verify(&read_bounded(index, MAX_INDEX)?, &read_bounded(signature, MAX_SIGNATURE)?, update::SIGNING_KEYS)
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Approvals {
    plugin_approvals: BTreeMap<String, String>,
    plugin_permission_approvals: BTreeMap<String, Vec<String>>,
    plugin_network_approvals: BTreeMap<String, Vec<String>>,
}

fn difference(new: &[String], old: &[String]) -> Vec<String> {
    new.iter().filter(|value| !old.contains(value)).cloned().collect()
}

fn lines(catalog: &Catalog, approvals: &Approvals) -> io::Result<Vec<String>> {
    let mut output = Vec::new();
    for entry in &catalog.plugins {
        let old_hash = approvals.plugin_approvals.get(&entry.id);
        let old_permissions = approvals.plugin_permission_approvals.get(&entry.id).map(Vec::as_slice).unwrap_or_default();
        let old_hosts = approvals.plugin_network_approvals.get(&entry.id).map(Vec::as_slice).unwrap_or_default();
        // Never print malformed approval fields, which are not valid capabilities and could contain arbitrary private text.
        if old_hash.is_some_and(|hash| !hash_ok(hash)) || !permissions_ok(old_permissions) || !valid_network_hosts(old_hosts) {
            return Err(invalid("recorded catalog plugin approvals are unreadable; review locally"));
        }
        let source = match old_hash {
            Some(hash) if *hash == entry.sha256 => "matches recorded source hash",
            Some(_) => "changed source hash; fresh approval required",
            None => "no recorded source approval",
        };
        output.push(format!("{} {} ({}): {}", entry.id, entry.version, entry.sha256, source));
        let show = |values: &[String]| if values.is_empty() { "none".into() } else { values.join(", ") };
        output.push(format!(
            "  permissions: {} (+{}; -{})",
            show(&entry.permissions),
            show(&difference(&entry.permissions, old_permissions)),
            show(&difference(old_permissions, &entry.permissions))
        ));
        output.push(format!(
            "  network hosts: {} (+{}; -{})",
            show(&entry.network_hosts),
            show(&difference(&entry.network_hosts, old_hosts)),
            show(&difference(old_hosts, &entry.network_hosts))
        ));
    }
    Ok(output)
}

pub fn list(catalog: &Catalog) -> Vec<String> {
    catalog.plugins.iter().map(|entry| format!("{} {} ({})", entry.id, entry.version, entry.sha256)).collect()
}

pub fn preview(catalog: &Catalog, paths: &Paths) -> io::Result<Vec<String>> {
    let approvals = match read_bounded(&paths.config(), MAX_CONFIG) {
        Ok(bytes) => serde_json::from_slice::<Approvals>(crate::without_bom(&bytes)).map_err(|_| invalid("recorded plugin approvals are unreadable"))?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Approvals::default(),
        Err(error) => return Err(error),
    };
    lines(catalog, &approvals)
}

#[cfg(test)]
mod tests {
    use super::*;

    const INDEX: &[u8] = br#"{"schema":1,"plugins":[{"id":"catalog-fixture","version":"1.0.0","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","permissions":["net","clipboard"],"networkHosts":["api.example.com"]}]}"#;
    // Throwaway public point and OpenSSL signature over DOMAIN || INDEX.
    const KEY: &str = "049cf90e86dcf88dc594eda3734e6482226444abbf31b9da8c835fb78afb3949a1aa6ea734d656a6856803fcf1657e4d6e9ad7bf2f36bfcbf494cca2bce3a8a6ad";
    const SIGNATURE: &str =
        "304402201e5f2f017c9eb2852dbea62a80af53492cb01921cabea58dd9d522e594ef9d1602204fad45743167fc5530bcaafc91b268e8b2ea53a8b4940e2ef8c3ee7517ca2177";

    #[test]
    fn signature_is_domain_separated_and_fail_closed() {
        let signature: Vec<_> = (0..SIGNATURE.len()).step_by(2).map(|i| u8::from_str_radix(&SIGNATURE[i..i + 2], 16).unwrap()).collect();
        assert_eq!(verify(INDEX, &signature, &[KEY]).unwrap().plugins.len(), 1);
        assert!(verify(INDEX, &signature, &[]).is_err());
        assert!(verify(INDEX, &signature, update::SIGNING_KEYS).is_err());
        assert!(update::check_signature(INDEX, Some(&signature), &[KEY]).is_err());
        assert!(verify(b"{}", &signature, &[KEY]).is_err());
        assert!(verify(INDEX, &signature[..8], &[KEY]).is_err());
        assert!(verify(&vec![0; MAX_INDEX + 1], &signature, &[KEY]).is_err());
    }

    #[test]
    fn rejects_bad_fields_and_reserved_capabilities() {
        let valid = std::str::from_utf8(INDEX).unwrap();
        for (old, new) in [
            ("catalog-fixture", "../bad"),
            ("catalog-fixture", "title"),
            ("1.0.0", "1.0"),
            ("1.0.0", "01.0.0"),
            ("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "AAAA"),
            ("clipboard", "discord-api"),
            ("clipboard", "net"),
            ("api.example.com", "*.example.com"),
            ("api.example.com", "127.0.0.1"),
            ("\"net\"", "\"state\""),
        ] {
            let catalog: Catalog = serde_json::from_str(&valid.replace(old, new)).unwrap();
            assert!(validate(&catalog).is_err(), "{old} -> {new}");
        }
        assert!(serde_json::from_str::<Catalog>(&valid.replace("\"schema\":1", "\"schema\":1,\"schema\":1")).is_err());
        assert!(serde_json::from_str::<Catalog>(&valid.replace("\"schema\":1", "\"schema\":1,\"unknown\":0")).is_err());
        let mut catalog: Catalog = serde_json::from_slice(INDEX).unwrap();
        catalog.plugins.push(serde_json::from_slice::<Catalog>(INDEX).unwrap().plugins.remove(0));
        assert!(validate(&catalog).is_err());
    }

    #[test]
    fn preview_shows_changed_grants_without_writing_config() {
        let root = std::env::temp_dir().join(format!("endcord-catalog-preview-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let paths = Paths::at(&root);
        let bytes = br#"{"plugin_approvals":{"catalog-fixture":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"},"plugin_permission_approvals":{"catalog-fixture":["net","state"]},"plugin_network_approvals":{"catalog-fixture":["old.example.com"]},"plugin_links":{"catalog-fixture":"https://example.com?token=PRIVATE"}}"#;
        fs::write(paths.config(), bytes).unwrap();
        let catalog: Catalog = serde_json::from_slice(INDEX).unwrap();
        let result = preview(&catalog, &paths).unwrap().join("\n");
        assert!(result.contains("changed source hash; fresh approval required"));
        assert!(result.contains("+clipboard; -state"));
        assert!(result.contains("+api.example.com; -old.example.com"));
        assert!(!result.contains("PRIVATE"));
        assert_eq!(fs::read(paths.config()).unwrap(), bytes);
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(&root).unwrap();
    }
}
