//! The plugin list with each plugin's on/off state, and the switch that changes it in the config.

use std::io;

use crate::{Config, Paths, plugin_sources, valid_plugin_id};

/// Why a built-in plugin cannot run on the current platform, if applicable.
/// Keep its saved setting intact so moving the configuration to a supported platform still works.
pub fn plugin_platform_reason(id: &str) -> Option<&'static str> {
    if cfg!(windows) {
        return None;
    }
    match id {
        "title" => Some("Window title hooks are only available on Windows."),
        "oneko" => Some("The pet overlay is only available on Windows."),
        _ => None,
    }
}

pub fn valid_network_host(host: &str) -> bool {
    if host.len() > 253 || host.parse::<std::net::IpAddr>().is_ok() {
        return false;
    }
    let Some((_, top)) = host.rsplit_once('.') else { return false };
    if !top.bytes().all(|b| b.is_ascii_lowercase()) && !top.starts_with("xn--") {
        return false;
    }
    if ["localhost", "local", "localdomain", "internal", "lan", "home", "arpa", "test", "invalid", "example", "onion"].contains(&top) {
        return false;
    }
    host.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    })
}

pub fn valid_network_hosts(hosts: &[String]) -> bool {
    hosts.len() <= 32 && hosts.iter().enumerate().all(|(index, host)| valid_network_host(host) && !hosts[..index].contains(host))
}

/// One plugin row in the tab
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginRow {
    pub id: String,
    /// Shipped with Endcord, not a user's `plugins\*.js` file
    pub builtin: bool,
    pub enabled: bool,
    /// Third-party plugins need explicit approval of the exact source shown.
    pub approval_hash: Option<String>,
}

/// Every plugin the loader knows, sorted by id, with its switch state from the config
pub fn plugin_rows(paths: &Paths) -> Vec<PluginRow> {
    plugin_rows_with_config(paths, &Config::load(paths))
}

pub(crate) fn plugin_rows_with_config(paths: &Paths, config: &Config) -> Vec<PluginRow> {
    plugin_sources(paths)
        .into_iter()
        .map(|(id, source, builtin)| {
            let enabled = config.source_enabled(&id, &source, builtin) && plugin_platform_reason(&id).is_none();
            let approval_hash = (!builtin).then(|| crate::sha256::hex(source.as_bytes()));
            PluginRow { id, builtin, enabled, approval_hash }
        })
        .collect()
}

/// Turns a plugin on or off in the config. An invalid id is refused before anything is written.
pub fn set_plugin(paths: &Paths, id: &str, enabled: bool) -> io::Result<()> {
    if !valid_plugin_id(id) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a plugin id"));
    }
    let mut config = Config::load(paths);
    if enabled && !crate::BUILTIN.iter().any(|b| b.id == id) && paths.plugins().join(format!("{id}.js")).is_file() {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "approve the plugin source before enabling"));
    }
    config.plugins.insert(id.to_owned(), enabled);
    if !enabled {
        config.plugin_approvals.remove(id);
        config.plugin_permission_approvals.remove(id);
        config.plugin_network_approvals.remove(id);
    }
    config.save(paths)
}

/// The enable action must carry the hash of the source displayed to the user. If it changed since drawing, refuse.
pub fn set_plugin_source(paths: &Paths, id: &str, hash: &str, enabled: bool) -> io::Result<()> {
    if !enabled {
        return set_plugin(paths, id, false);
    }
    let source = plugin_sources(paths)
        .into_iter()
        .find(|(source_id, _, builtin)| source_id == id && !builtin)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "third-party plugin not found"))?;
    if crate::sha256::hex(source.1.as_bytes()) != hash {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "plugin changed since it was displayed; review and try again"));
    }
    let mut config = Config::load(paths);
    if config.plugin_approvals.get(id).is_none_or(|approved| approved != hash) {
        config.plugin_permission_approvals.remove(id);
        config.plugin_network_approvals.remove(id);
    }
    config.plugin_approvals.insert(id.to_owned(), hash.to_owned());
    config.plugins.insert(id.to_owned(), true);
    config.save(paths)
}

/// Approve exactly the permissions displayed for this already-approved source. The runtime compares the actual
/// definition against the grant before it starts a plugin; dynamic declarations cannot expand this grant.
pub fn set_plugin_permissions(paths: &Paths, id: &str, hash: &str, permissions: &[String]) -> io::Result<()> {
    set_plugin_capabilities(paths, id, hash, permissions, &[])
}

pub fn set_plugin_capabilities(paths: &Paths, id: &str, hash: &str, permissions: &[String], hosts: &[String]) -> io::Result<()> {
    if !valid_network_hosts(hosts) || (!hosts.is_empty() && !permissions.iter().any(|permission| permission == "net")) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "networkHosts needs exact HTTPS host names and the net permission"));
    }
    let source = plugin_sources(paths)
        .into_iter()
        .find(|(source_id, _, builtin)| source_id == id && !builtin)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "third-party plugin not found"))?;
    let mut config = Config::load(paths);
    if !config.source_enabled(id, &source.1, false) || crate::sha256::hex(source.1.as_bytes()) != hash {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "plugin changed since it was displayed; review and try again"));
    }
    config.plugin_permission_approvals.insert(id.to_owned(), permissions.to_vec());
    config.plugin_network_approvals.insert(id.to_owned(), hosts.to_vec());
    config.save(paths)
}

pub fn approved_network_host(paths: &Paths, id: &str, hash: &str, permissions: &[String], hosts: &[String], host: &str) -> bool {
    if !valid_plugin_id(id)
        || crate::BUILTIN.iter().any(|builtin| builtin.id == id)
        || crate::RENAMED.iter().any(|(old, _)| *old == id)
        || !valid_network_host(host)
        || !hosts.iter().any(|allowed| allowed == host)
        || !permissions.iter().any(|permission| permission == "net")
    {
        return false;
    }
    let config = Config::load(paths);
    if config.offline_mode
        || !config.enabled(id)
        || config.plugin_approvals.get(id).is_none_or(|approved| approved != hash)
        || !config.permissions_approved(id, permissions)
        || !config.network_hosts_approved(id, hosts)
    {
        return false;
    }
    use std::io::Read;
    let Ok(file) = std::fs::File::open(paths.plugins().join(format!("{id}.js"))) else { return false };
    let mut bytes = Vec::new();
    file.take(MAX_PLUGIN_FILE as u64 + 1).read_to_end(&mut bytes).is_ok() && bytes.len() <= MAX_PLUGIN_FILE && crate::sha256::hex(&bytes) == hash
}

/// The file itself for a GitHub page address (`github.com/<owner>/<repo>/blob/<branch>/<path>`), which people copy
/// from the address bar; any other link as it is
pub fn raw_link(link: &str) -> String {
    let link = link.trim();
    if let Some(rest) = link.strip_prefix("https://github.com/")
        && let Some((repo, path)) = rest.split_once("/blob/")
    {
        return format!("https://raw.githubusercontent.com/{repo}/{path}");
    }
    link.to_owned()
}

/// A link for logs: without its query, which can hold a token
pub fn shown_link(link: &str) -> &str {
    link.split(['?', '#']).next().unwrap_or_default()
}

/// Only a plain HTTPS URL is saved for later update checks. Query/fragment links are one-time installs.
pub fn persistable_link(link: &str) -> bool {
    !link.contains(['?', '#']) && plugin_id_from_link(link).is_ok()
}

/// Remove previously saved credential-bearing URLs from an existing, readable config without rewriting other values.
pub fn scrub_saved_links(paths: &Paths) -> io::Result<()> {
    let Ok(bytes) = std::fs::read(paths.config()) else { return Ok(()) };
    let Ok(mut config) = serde_json::from_slice::<serde_json::Value>(crate::without_bom(&bytes)) else { return Ok(()) };
    let Some(links) = config.get_mut("plugin_links").and_then(serde_json::Value::as_object_mut) else { return Ok(()) };
    let count = links.len();
    links.retain(|_, link| link.as_str().is_some_and(persistable_link));
    if links.len() != count {
        crate::write_atomic(&paths.config(), &serde_json::to_vec_pretty(&config).map_err(io::Error::other)?)?;
    }
    Ok(())
}

/// A plugin's id from the link to its file: the file name without `.js`, made a valid id.
pub fn plugin_id_from_link(link: &str) -> Result<String, String> {
    let link = link.trim();
    let Some(rest) = link.strip_prefix("https://") else { return Err("only https links are installed".into()) };
    let path = rest.split(['?', '#']).next().unwrap_or_default();
    let (authority, _) = path.split_once('/').ok_or("the link needs a host and file path")?;
    if authority.is_empty() || authority.contains(['@', '%']) || link.contains(char::from(92)) || link.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("the link has an invalid or credential-bearing host".into());
    }
    let file = path.rsplit('/').next().unwrap_or_default();
    let Some(stem) = file.strip_suffix(".js") else { return Err("the link isn't to a .js file".into()) };
    let mut id = String::new();
    for c in stem.chars() {
        match c.to_ascii_lowercase() {
            c @ ('a'..='z' | '0'..='9') => id.push(c),
            _ if !id.is_empty() && !id.ends_with('-') => id.push('-'),
            _ => {}
        }
    }
    let id = id.trim_end_matches('-').chars().take(64).collect::<String>().trim_end_matches('-').to_owned();
    if !valid_plugin_id(&id) {
        return Err("the file's name doesn't make a plugin id".into());
    }
    Ok(id)
}

/// The largest plugin file installed from a link
pub const MAX_PLUGIN_FILE: usize = 1 << 20;

/// Writes a downloaded plugin into the plugins folder, turned off. Returns its id and whether it replaced one.
pub fn install_plugin(paths: &Paths, link: &str, source: &[u8]) -> Result<(String, bool), String> {
    let id = plugin_id_from_link(link)?;
    if crate::BUILTIN.iter().any(|builtin| builtin.id == id) || crate::RENAMED.iter().any(|(old, _)| *old == id) {
        return Err(format!("{id} is a built-in plugin's name"));
    }
    if source.len() > MAX_PLUGIN_FILE {
        return Err("the file is larger than a plugin should be".into());
    }
    let text = std::str::from_utf8(source).map_err(|_| "the file isn't text".to_owned())?;
    if text.trim_start().starts_with('<') {
        return Err("that's a web page, not the plugin's file. Copy the link to the raw file".into());
    }
    if !text.contains("definePlugin") {
        return Err("the file isn't an Endcord plugin (no definePlugin)".into());
    }
    let file = paths.plugins().join(format!("{id}.js"));
    let replaced = file.exists();
    let mut config = Config::load(paths);
    if replaced {
        let existing = config.plugin_links.get(&id).ok_or_else(|| format!("you already have a plugin named {id} that didn't come from a saved link"))?;
        if existing != shown_link(link.trim()) {
            return Err(format!("{id} is pinned to a different source link"));
        }
    }
    // Revoke prior approval before replacing bytes. Next approval must use the new source hash.
    config.plugins.insert(id.clone(), false);
    config.plugin_approvals.remove(&id);
    config.plugin_permission_approvals.remove(&id);
    config.plugin_network_approvals.remove(&id);
    if persistable_link(link.trim()) {
        config.plugin_links.insert(id.clone(), link.trim().to_owned());
    } else {
        config.plugin_links.remove(&id);
    }
    config.save(paths).map_err(|error| error.to_string())?;
    std::fs::create_dir_all(paths.plugins()).map_err(|error| error.to_string())?;
    crate::write_atomic(&file, source).map_err(|error| error.to_string())?;
    Ok((id, replaced))
}

/// Plugins installed from a link that are still in the plugins folder, with their link
pub fn linked_plugins(paths: &Paths) -> Vec<(String, String)> {
    Config::load(paths)
        .plugin_links
        .into_iter()
        .filter(|(id, link)| valid_plugin_id(id) && persistable_link(link) && paths.plugins().join(format!("{id}.js")).is_file())
        .collect()
}

/// The permissions in `new` that `old` didn't have. An update asking for any is refused until it is installed again.
pub fn more_permissions(old: &[String], new: &[String]) -> Vec<String> {
    new.iter().filter(|permission| !old.contains(permission)).cloned().collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_link_names_the_plugin_and_only_a_plugin_is_installed() {
        assert_eq!(plugin_id_from_link("https://raw.githubusercontent.com/a/b/main/Better_Folders.js?token=x").unwrap(), "better-folders");
        assert!(plugin_id_from_link("http://example.com/x.js").is_err());
        assert!(plugin_id_from_link("https://example.com/x.ts").is_err());
        assert!(plugin_id_from_link("https://example.com/__.js").is_err());
        let root = std::env::temp_dir().join(format!("endcord-install-{}", std::process::id()));
        let paths = Paths::at(root.clone());
        let source = br#"export default definePlugin({ name: "X", description: "x", authors: [], start() {} });"#;
        assert_eq!(install_plugin(&paths, "https://example.com/my-plugin.js", source).unwrap(), ("my-plugin".into(), false));
        assert!(!crate::Config::load(&paths).enabled("my-plugin"), "it arrives turned off");
        assert!(install_plugin(&paths, "https://example.com/my-plugin.js", source).unwrap().1, "again, it replaces");
        assert!(install_plugin(&paths, "https://example.com/page.js", b"<html>sign in</html>").is_err());
        assert!(install_plugin(&paths, "https://example.com/page.js", b"<!doctype html><script>definePlugin</script>").is_err(), "a page that shows the code");
        fs::create_dir_all(paths.plugins()).unwrap();
        fs::write(paths.plugins().join("mine.js"), b"my own").unwrap();
        assert!(install_plugin(&paths, "https://example.com/mine.js", source).is_err(), "your own file stays");
        assert_eq!(fs::read(paths.plugins().join("mine.js")).unwrap(), b"my own");
        assert_eq!(raw_link("https://github.com/u/r/blob/main/src/x.js"), "https://raw.githubusercontent.com/u/r/main/src/x.js");
        assert_eq!(shown_link("https://example.com/x.js?token=secret"), "https://example.com/x.js");
        assert!(install_plugin(&paths, "https://example.com/translate.js", source).is_err(), "a built-in's name");
        assert_eq!(linked_plugins(&paths), [("my-plugin".to_owned(), "https://example.com/my-plugin.js".to_owned())]);
        let names = |list: &[&str]| list.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
        assert_eq!(more_permissions(&names(&["gateway"]), &names(&["gateway", "net"])), ["net"]);
        assert!(more_permissions(&names(&["gateway", "net"]), &names(&["net"])).is_empty());
        _ = std::fs::remove_dir_all(root);
    }

    use std::fs;

    use super::*;
    use crate::BUILTIN;

    fn scratch(name: &str) -> Paths {
        let root = std::env::temp_dir().join(format!("endcord-tab-{name}-{}", std::process::id()));
        _ = fs::remove_dir_all(&root);
        Paths::at(root)
    }

    #[test]
    fn platform_gated_plugins_are_off_without_losing_their_preferences() {
        let paths = scratch("platform");
        let mut config = Config::load(&paths);
        for id in ["title", "oneko"] {
            config.plugins.insert(id.to_owned(), true);
        }
        config.save(&paths).unwrap();
        for id in ["title", "oneko"] {
            let row = plugin_rows(&paths).into_iter().find(|row| row.id == id).unwrap();
            assert_eq!(row.enabled, cfg!(windows));
            assert_eq!(plugin_platform_reason(id).is_none(), cfg!(windows));
            assert!(Config::load(&paths).enabled(id));
        }
        assert!(plugin_platform_reason("silent-typing").is_none());
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn every_builtin_is_listed_and_starts_off() {
        let paths = scratch("off");
        let rows = plugin_rows(&paths);
        assert_eq!(rows.len(), BUILTIN.len());
        assert!(rows.iter().all(|row| row.builtin && !row.enabled));
        assert!(rows.windows(2).all(|pair| pair[0].id < pair[1].id), "sorted by id");
    }

    #[test]
    fn a_switch_writes_the_config_and_the_row_follows() {
        let paths = scratch("switch");
        let id = BUILTIN[0].id;
        set_plugin(&paths, id, true).unwrap();
        let row = plugin_rows(&paths).into_iter().find(|row| row.id == id).unwrap();
        assert!(row.enabled);
        assert!(Config::load(&paths).enabled(id));

        set_plugin(&paths, id, false).unwrap();
        let row = plugin_rows(&paths).into_iter().find(|row| row.id == id).unwrap();
        assert!(!row.enabled);
    }

    #[test]
    fn a_user_file_with_a_builtin_id_cannot_replace_it() {
        let paths = scratch("replace");
        fs::create_dir_all(paths.plugins()).unwrap();
        let id = BUILTIN[0].id;
        fs::write(paths.plugins().join(format!("{id}.js")), "export default definePlugin({});").unwrap();
        let row = plugin_rows(&paths).into_iter().find(|row| row.id == id).unwrap();
        assert!(row.builtin);
        assert_eq!(plugin_rows(&paths).len(), BUILTIN.len(), "a shadowing file adds no row");
    }

    #[test]
    fn a_user_file_with_a_bad_name_is_not_listed() {
        let paths = scratch("badname");
        fs::create_dir_all(paths.plugins()).unwrap();
        fs::write(paths.plugins().join("bad name.js"), "x").unwrap();
        assert!(!plugin_rows(&paths).iter().any(|row| row.id.contains(' ')));
    }

    #[test]
    fn third_party_source_approval_is_exact_and_replacement_revokes_it() {
        let paths = scratch("approval");
        let source = b"export default definePlugin({ name: 'first' });";
        let newer = b"export default definePlugin({ name: 'second', permissions: ['net'] });";
        let link = "https://example.com/third-party.js";
        let (id, _) = install_plugin(&paths, link, source).unwrap();
        let original = crate::sha256::hex(source);
        assert!(set_plugin(&paths, &id, true).is_err());
        set_plugin_source(&paths, &id, &original, true).unwrap();
        assert!(plugin_rows(&paths).into_iter().find(|row| row.id == id).unwrap().enabled);
        fs::write(paths.plugins().join(format!("{id}.js")), newer).unwrap();
        assert!(!plugin_rows(&paths).into_iter().find(|row| row.id == id).unwrap().enabled);
        assert!(set_plugin_source(&paths, &id, &original, true).is_err());
        let hash = crate::sha256::hex(newer);
        set_plugin_source(&paths, &id, &hash, true).unwrap();
        let permissions = vec!["net".to_owned()];
        assert!(!Config::load(&paths).permissions_approved(&id, &permissions));
        set_plugin_permissions(&paths, &id, &hash, &permissions).unwrap();
        assert!(Config::load(&paths).permissions_approved(&id, &permissions));
        assert!(!Config::load(&paths).permissions_approved(&id, &["net".into(), "gateway".into()]));
        assert!(install_plugin(&paths, "https://other.example/third-party.js", source).is_err());
        install_plugin(&paths, link, source).unwrap();
        let config = Config::load(&paths);
        assert!(!config.enabled(&id) && !config.plugin_approvals.contains_key(&id) && !config.plugin_permission_approvals.contains_key(&id));
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn exact_hosts_and_current_source_are_required() {
        for host in ["api.example.com", "api-v2.example.net", "xn--bcher-kva.example.com"] {
            assert!(valid_network_host(host), "{host}");
        }
        for host in [
            "*.example.com",
            "https://example.com",
            "user@example.com",
            "example.com:443",
            "example.com/a",
            "example.com.",
            "example.COM",
            "127.0.0.1",
            "0x7f.0x0.0x0.0x1",
            "::1",
            "localhost",
            "foo.localhost",
            "foo.local",
            "foo.internal",
            "foo..com",
        ] {
            assert!(!valid_network_host(host), "{host}");
        }
        let paths = scratch("network-hosts");
        let source = b"export default definePlugin({ name: 'local' });";
        let (id, _) = install_plugin(&paths, "https://example.com/network.js", source).unwrap();
        let hash = crate::sha256::hex(source);
        let permissions = vec!["net".into()];
        let hosts = vec!["api.example.com".into()];
        set_plugin_source(&paths, &id, &hash, true).unwrap();
        assert!(!approved_network_host(&paths, &id, &hash, &permissions, &hosts, "api.example.com"));
        assert!(set_plugin_capabilities(&paths, &id, &hash, &[], &hosts).is_err());
        assert!(set_plugin_capabilities(&paths, &id, &hash, &permissions, &["*.example.com".into()]).is_err());
        set_plugin_capabilities(&paths, &id, &hash, &permissions, &hosts).unwrap();
        assert!(approved_network_host(&paths, &id, &hash, &permissions, &hosts, "api.example.com"));
        assert!(!approved_network_host(&paths, &id, &hash, &permissions, &hosts, "sub.api.example.com"));
        assert!(!approved_network_host(&paths, &id, &hash, &permissions, &["api.example.com".into(), "new.example.com".into()], "api.example.com"));
        fs::write(paths.plugins().join("network.js"), b"new file").unwrap();
        assert!(!approved_network_host(&paths, &id, &hash, &permissions, &hosts, "api.example.com"));
        assert!(set_plugin_capabilities(&paths, &id, &hash, &permissions, &hosts).is_err());
        let new_hash = crate::sha256::hex(b"new file");
        set_plugin_source(&paths, &id, &new_hash, true).unwrap();
        assert!(!approved_network_host(&paths, &id, &new_hash, &permissions, &hosts, "api.example.com"));
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn secret_source_link_is_not_stored() {
        let paths = scratch("secret-link");
        let source = b"export default definePlugin({});";
        install_plugin(&paths, "https://example.com/signed.js?token=secret", source).unwrap();
        assert!(linked_plugins(&paths).is_empty());
        assert!(!fs::read_to_string(paths.config()).unwrap().contains("secret"));
        assert!(plugin_id_from_link("https://user:password@example.com/x.js").is_err());
        fs::write(
            paths.config(),
            r#"{"plugin_links":{"signed":"https://example.com/signed.js?token=secret","public":"https://example.com/public.js"},"other":true}"#,
        )
        .unwrap();
        scrub_saved_links(&paths).unwrap();
        let scrubbed = fs::read_to_string(paths.config()).unwrap();
        assert!(!scrubbed.contains("secret"));
        assert!(scrubbed.contains("public.js") && scrubbed.contains("other"));
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn a_bad_id_is_refused_and_nothing_is_written() {
        let paths = scratch("refuse");
        assert!(set_plugin(&paths, "../escape", true).is_err());
        assert!(!paths.config().exists(), "a refused switch writes no config");
    }
}
