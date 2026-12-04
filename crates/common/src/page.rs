//! What Endcord's pages inside Discord's settings show, as plain data: a title, some lines of text, and rows that each
//! have a switch. The loader draws this with Discord's own components; keeping the content here means it is tested
//! without Discord, and the page and the control panel read and write the very same files.

use std::collections::BTreeMap;
use std::io;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{Config, Paths, tab, theme, update};

/// What flipping a row's switch does
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Turn a plugin on or off
    Plugin(String),
    /// Use a theme (None: Discord's own colours)
    Theme(Option<String>),
    /// Bring the control panel forward on a page; the switch flips back
    OpenPanel(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub action: Action,
    pub label: String,
    pub description: String,
    pub on: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    pub title: String,
    pub lines: Vec<String>,
    pub rows: Vec<Row>,
}

/// A plugin's display name and description, by id, as the engine read them. Plugins missing from it get a name made
/// from their id.
pub type Names = BTreeMap<String, (String, String)>;

fn prettify(id: &str) -> String {
    id.split('-')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            chars.next().map(|first| first.to_uppercase().chain(chars).collect::<String>()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn ago(millis: u64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or(0);
    let minutes = now.saturating_sub(millis) / 60_000;
    match minutes {
        0 => "just now".into(),
        1..=59 => format!("{minutes} min ago"),
        60..=1439 => format!("{} h ago", minutes / 60),
        _ => format!("{} days ago", minutes / 1440),
    }
}

fn panel_row(page: &'static str, label: &str, description: &str) -> Row {
    Row { action: Action::OpenPanel(page), label: label.into(), description: description.into(), on: false }
}

/// The page for `page` (a control-panel page name: `overview`, `plugins`, `themes`, `updates`)
pub fn build(paths: &Paths, page: &str, names: &Names, version: &str) -> Page {
    let config = Config::load(paths);
    let plugins = tab::plugin_rows(paths);
    let on = plugins.iter().filter(|row| row.enabled).count();
    let active_theme = theme::active(paths);
    match page {
        "plugins" => {
            let mut rows: Vec<Row> = plugins
                .iter()
                .map(|row| {
                    let (name, description) = names.get(&row.id).cloned().unwrap_or_else(|| (prettify(&row.id), String::new()));
                    let description = if row.builtin {
                        description
                    } else if description.is_empty() {
                        "Your plugin".into()
                    } else {
                        format!("{description} (your plugin)")
                    };
                    Row { action: Action::Plugin(row.id.clone()), label: name, description, on: row.enabled }
                })
                .collect();
            rows.sort_by_key(|row| row.label.to_lowercase());
            rows.insert(
                0,
                panel_row("plugins", "Plugin settings and import", "Opens the control panel on Plugins: each plugin's options, packs, and adding your own."),
            );
            Page { title: "Plugins".into(), lines: vec![format!("{on} of {} on. A switch takes effect within a second.", plugins.len())], rows }
        }
        "themes" => {
            let all = theme::themes(paths);
            let mut rows = vec![Row {
                action: Action::Theme(None),
                label: "Discord's own colours".into(),
                description: "No theme: Discord as it ships.".into(),
                on: active_theme.is_none(),
            }];
            rows.extend(all.into_iter().map(|entry| {
                let description = if entry.theme.description.is_empty() { format!("By {}", entry.theme.author) } else { entry.theme.description.clone() };
                Row { on: config.theme.as_deref() == Some(entry.id.as_str()), action: Action::Theme(Some(entry.id)), label: entry.theme.name, description }
            }));
            rows.push(panel_row("themes", "Preview and import themes", "Opens the control panel on Themes, with a preview of each and an import button."));
            Page {
                title: "Themes".into(),
                lines: vec![
                    format!("In use: {}.", active_theme.map(|entry| entry.theme.name).unwrap_or_else(|| "Discord's own colours".into())),
                    "Endcord paints Discord's colours as it starts, so a new choice shows after Discord restarts.".into(),
                ],
                rows,
            }
        }
        "updates" => {
            let mut lines = vec![format!("Endcord Native {version}.")];
            match update::load_check(paths) {
                Some(check) if check.available => lines.push(format!("{} is available (checked {}).", check.latest.unwrap_or_default(), ago(check.checked_at))),
                Some(check) if check.problem.is_some() => {
                    lines.push(format!("The last check didn't finish: {} ({}).", check.problem.unwrap_or_default(), ago(check.checked_at)))
                }
                Some(check) => lines.push(format!("Up to date (checked {}).", ago(check.checked_at))),
                None => lines.push("Not checked yet.".into()),
            }
            if let Some(staged) = update::staged(paths) {
                lines.push(format!("Version {} is downloaded and goes in the next time Endcord starts Discord.", staged.version));
            }
            Page {
                title: "Updater".into(),
                lines,
                rows: vec![panel_row(
                    "updates",
                    "Check for updates",
                    "Opens the control panel on Updates, which asks GitHub and installs an update when Discord next starts.",
                )],
            }
        }
        _ => Page {
            title: "Endcord".into(),
            lines: vec![
                format!("Endcord Native {version}. {on} of {} plugins on.", plugins.len()),
                format!("Theme: {}.", active_theme.map(|entry| entry.theme.name).unwrap_or_else(|| "Discord's own colours".into())),
                "Ctrl+Shift+E brings the control panel forward from anywhere.".into(),
            ],
            rows: vec![panel_row("overview", "Open the control panel", "Plugin settings, packs, profiles, notifications and the log.")],
        },
    }
}

/// Carries out a row's switch. Returns the control-panel page to open, for rows that open one.
pub fn act(paths: &Paths, action: &Action, on: bool) -> io::Result<Option<&'static str>> {
    match action {
        Action::Plugin(id) => tab::set_plugin(paths, id, on).map(|()| None),
        Action::Theme(Some(id)) if on => theme::select(paths, Some(id)).map(|()| None),
        Action::Theme(Some(id)) => {
            if Config::load(paths).theme.as_deref() == Some(id.as_str()) {
                theme::select(paths, None)?;
            }
            Ok(None)
        }
        Action::Theme(None) if on => theme::select(paths, None).map(|()| None),
        Action::Theme(None) => Ok(None),
        Action::OpenPanel(page) => Ok(on.then_some(*page)),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::BUILTIN;

    fn scratch(name: &str) -> Paths {
        let root = std::env::temp_dir().join(format!("endcord-page-{name}-{}", std::process::id()));
        _ = fs::remove_dir_all(&root);
        Paths::at(root)
    }

    #[test]
    fn the_plugins_page_lists_every_plugin_with_its_switch() {
        let paths = scratch("plugins");
        let mut names = Names::new();
        names.insert("hide-typing".into(), ("Hide Typing".into(), "Nobody shows as typing".into()));
        let page = build(&paths, "plugins", &names, "0.1.0");
        assert_eq!(page.rows.len(), BUILTIN.len() + 1);
        assert!(matches!(page.rows[0].action, Action::OpenPanel("plugins")));
        let hide = page.rows.iter().find(|row| row.action == Action::Plugin("hide-typing".into())).unwrap();
        assert_eq!((hide.label.as_str(), hide.description.as_str(), hide.on), ("Hide Typing", "Nobody shows as typing", false));
        assert!(page.rows.iter().any(|row| row.label == "Message Logger"), "unnamed plugins get a name from their id");

        assert_eq!(act(&paths, &hide.action, true).unwrap(), None);
        let page = build(&paths, "plugins", &names, "0.1.0");
        assert!(page.rows.iter().find(|row| row.action == Action::Plugin("hide-typing".into())).unwrap().on);
        assert!(page.lines[0].starts_with("1 of"));
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn the_themes_page_is_a_choice_of_one() {
        let paths = scratch("themes");
        let page = build(&paths, "themes", &Names::new(), "0.1.0");
        assert!(page.rows[0].on, "Discord's own colours when nothing is chosen");
        assert_eq!(page.rows.iter().filter(|row| row.on).count(), 1);

        act(&paths, &Action::Theme(Some("nord".into())), true).unwrap();
        let page = build(&paths, "themes", &Names::new(), "0.1.0");
        let on: Vec<&Row> = page.rows.iter().filter(|row| row.on).collect();
        assert_eq!(on.len(), 1);
        assert_eq!(on[0].action, Action::Theme(Some("nord".into())));

        act(&paths, &Action::Theme(Some("paper".into())), false).unwrap();
        assert_eq!(theme::active(&paths).unwrap().id, "nord", "turning off a theme that isn't active changes nothing");
        act(&paths, &Action::Theme(Some("nord".into())), false).unwrap();
        assert!(theme::active(&paths).is_none(), "turning off the active one goes back to Discord's colours");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn panel_rows_open_a_page_and_change_nothing() {
        let paths = scratch("panel");
        for page in ["overview", "updates"] {
            let built = build(&paths, page, &Names::new(), "0.1.0");
            assert!(!built.title.is_empty() && !built.lines.is_empty());
            let row = built.rows.iter().find(|row| matches!(row.action, Action::OpenPanel(_))).unwrap();
            assert!(!row.on);
            assert!(
                crate::request::page_named(match row.action {
                    Action::OpenPanel(page) => page,
                    _ => unreachable!(),
                })
                .is_some()
            );
        }
        assert_eq!(act(&paths, &Action::OpenPanel("updates"), true).unwrap(), Some("updates"));
        assert_eq!(act(&paths, &Action::OpenPanel("updates"), false).unwrap(), None);
        assert!(!paths.config().exists(), "opening the panel writes nothing");
        _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn ids_prettify() {
        assert_eq!(prettify("message-logger"), "Message Logger");
        assert_eq!(prettify("x"), "X");
    }
}
