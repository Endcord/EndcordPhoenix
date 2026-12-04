//! What the Endcord tab in Discord's settings lists: the plugins, each with its switch. This is data only. The tab draws
//! these rows, and a switch writes back through the same config file the control panel uses, so the two can't disagree.
//!
//! There is no theme support in the native client yet, so the tab has no theme rows. Nothing here invents them.

use std::io;

use crate::{Config, Paths, plugin_sources, valid_plugin_id};

/// One plugin row in the tab
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginRow {
    pub id: String,
    /// Shipped inside Endcord, rather than a `plugins\*.js` file the user put there
    pub builtin: bool,
    /// The switch: on when the config says so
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

/// Turns one plugin on or off, and writes the config the loader reads. An id that isn't a valid plugin id is refused
/// before anything is written.
pub fn set_plugin(paths: &Paths, id: &str, enabled: bool) -> io::Result<()> {
    if !valid_plugin_id(id) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a plugin id"));
    }
    let mut config = Config::load(paths);
    config.plugins.insert(id.to_owned(), enabled);
    config.save(paths)
}

#[cfg(test)]
mod tests {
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
