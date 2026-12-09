//! The plugin list with each plugin's on/off state, and the switch that changes it in the config.

use std::io;

use crate::{Config, Paths, plugin_sources, valid_plugin_id};

/// One plugin row in the tab
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginRow {
    pub id: String,
    /// Shipped with Endcord, not a user's `plugins\*.js` file
    pub builtin: bool,
    pub enabled: bool,
}

/// Every plugin the loader knows, sorted by id, with its switch state from the config
pub fn plugin_rows(paths: &Paths) -> Vec<PluginRow> {
    let config = Config::load(paths);
    plugin_sources(paths)
        .into_iter()
        .map(|(id, _source, builtin)| {
            let enabled = config.enabled(&id);
            PluginRow { id, builtin, enabled }
        })
        .collect()
}

/// Turns a plugin on or off in the config. An invalid id is refused before anything is written.
pub fn set_plugin(paths: &Paths, id: &str, enabled: bool) -> io::Result<()> {
    if !valid_plugin_id(id) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a plugin id"));
    }
    let mut config = Config::load(paths);
    config.plugins.insert(id.to_owned(), enabled);
    config.save(paths)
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

/// A plugin's id from the link to its file: the file name without `.js`, made a valid id
pub fn plugin_id_from_link(link: &str) -> Result<String, String> {
    let link = link.trim();
    let Some(rest) = link.strip_prefix("https://") else { return Err("only https links are installed".into()) };
    let path = rest.split(['?', '#']).next().unwrap_or_default();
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
    if crate::BUILTIN.iter().any(|builtin| builtin.id == id) {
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
    if replaced && !Config::load(paths).plugin_links.contains_key(&id) {
        return Err(format!("you already have a plugin named {id} that didn't come from a link"));
    }
    std::fs::create_dir_all(paths.plugins()).map_err(|error| error.to_string())?;
    crate::write_atomic(&file, source).map_err(|error| error.to_string())?;
    let mut config = Config::load(paths);
    if !replaced {
        config.plugins.insert(id.clone(), false);
    }
    config.plugin_links.insert(id.clone(), link.trim().to_owned());
    config.save(paths).map_err(|error| error.to_string())?;
    Ok((id, replaced))
}

/// Plugins installed from a link that are still in the plugins folder, with their link
pub fn linked_plugins(paths: &Paths) -> Vec<(String, String)> {
    Config::load(paths).plugin_links.into_iter().filter(|(id, _)| valid_plugin_id(id) && paths.plugins().join(format!("{id}.js")).is_file()).collect()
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
    fn a_user_file_with_a_builtin_id_replaces_it_and_is_not_builtin() {
        let paths = scratch("replace");
        fs::create_dir_all(paths.plugins()).unwrap();
        let id = BUILTIN[0].id;
        fs::write(paths.plugins().join(format!("{id}.js")), "export default definePlugin({});").unwrap();
        let row = plugin_rows(&paths).into_iter().find(|row| row.id == id).unwrap();
        assert!(!row.builtin);
        assert_eq!(plugin_rows(&paths).len(), BUILTIN.len(), "replacing adds no row");
    }

    #[test]
    fn a_user_file_with_a_bad_name_is_not_listed() {
        let paths = scratch("badname");
        fs::create_dir_all(paths.plugins()).unwrap();
        fs::write(paths.plugins().join("bad name.js"), "x").unwrap();
        assert!(!plugin_rows(&paths).iter().any(|row| row.id.contains(' ')));
    }

    #[test]
    fn a_bad_id_is_refused_and_nothing_is_written() {
        let paths = scratch("refuse");
        assert!(set_plugin(&paths, "../escape", true).is_err());
        assert!(!paths.config().exists(), "a refused switch writes no config");
    }
}
