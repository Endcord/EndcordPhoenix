use endcord_common::BUILTIN;
use endcord_common::{Config, i18n::Language};
use endcord_runtime::{Engine, Options, StandIn};
#[test]
fn builtin_settings_render_in_every_language() {
    use endcord_common::page::{self, Block, Card, Catalog, Item, PluginMeta, View};
    use endcord_common::{Paths, tab};

    let root = std::env::temp_dir().join(format!("endcord-lang-audit-{}", std::process::id()));
    _ = std::fs::remove_dir_all(&root);
    let paths = Paths::at(&root);
    let mut engine = Engine::new(StandIn::new(), Options::default()).unwrap();
    let mut catalog = Catalog::new();
    for builtin in BUILTIN {
        let info = engine.load(builtin.id, builtin.source).unwrap();
        catalog.insert(
            builtin.id.into(),
            PluginMeta {
                name: info.name,
                description: info.description,
                tags: info.tags,
                settings: info.settings,
                actions: info.actions,
                ui: info.ui,
                restart: info.restart_needed,
                permissions: info.permissions.iter().map(|permission| permission.name().to_owned()).collect(),
                network_hosts: info.network_hosts,
                source_hash: None,
                conflicts: info.conflicts,
                warning: info.warning,
            },
        );
        tab::set_plugin(&paths, builtin.id, true).unwrap();
    }

    let mut missing = std::collections::BTreeSet::new();
    for lang in Language::ALL {
        let mut config = Config::load(&paths);
        config.language = lang;
        config.save(&paths).unwrap();
        let mut seen = 0;
        for (id, meta) in &catalog {
            if lang != Language::En {
                assert_ne!(lang.text(&meta.description), meta.description, "{id} {lang:?}");
                for token in meta.description.split_whitespace().filter(|s| s.starts_with('/') || s.contains("{{") || s.starts_with('<')) {
                    let token = token.trim_end_matches([',', '.', '!', ';']);
                    assert!(lang.text(&meta.description).contains(token), "{id} {lang:?} {token}");
                }
            }
            let view = View { settings: Some(id.clone()), ..View::default() };
            let panel = page::build(&paths, "plugins", &catalog, "0.1.0", &view);
            let grid = panel.blocks.iter().find_map(|block| if let Block::Grid(g) = block { Some(g) } else { None }).unwrap();
            let popup = grid.popup.as_ref().unwrap();
            let Card::Plugin { description, .. } = &grid.cards[popup.card] else { panic!() };
            if tab::plugin_platform_reason(id).is_some() {
                continue;
            }
            assert!(description.contains(lang.text(&meta.description)), "{id} {lang:?}: {description}");
            if let Some(warning) = &meta.warning {
                assert_eq!(popup.warning.as_deref(), Some(lang.text(warning)), "{id} {lang:?}");
            }
            let mut screens = std::collections::BTreeMap::new();
            screens.insert(String::new(), (popup.items.clone(), Vec::<String>::new()));
            for field in meta.settings.as_object().into_iter().flatten().map(|(_, f)| f).chain(meta.actions.as_object().into_iter().flatten().map(|(_, f)| f)) {
                let route = if field["opens"].is_string() { "" } else { field["page"].as_str().unwrap_or_default() };
                let screen = screens.entry(route.to_string()).or_insert_with(|| {
                    let profile = id == page::PROFILE_PLUGIN && route == "profile";
                    let state = View { plugin_page: (!profile).then(|| (id.clone(), route.into())), ..View::default() };
                    let page = page::build(&paths, if profile { "profile" } else { "plugins" }, &catalog, "0.1.0", &state);
                    let buttons = page.header.buttons.into_iter().map(|button| button.label).collect();
                    let items = page
                        .blocks
                        .into_iter()
                        .filter_map(|block| match block {
                            Block::Section(section) => Some(section.items),
                            _ => None,
                        })
                        .flatten()
                        .collect();
                    (items, buttons)
                });
                let key = if field["type"].is_string() { "description" } else { "label" };
                if let Some(label) = field[key].as_str() {
                    let localized = lang.text(label);
                    if lang != Language::En
                        && localized == label
                        && !matches!(
                            label,
                            "Color"
                                | "Bio"
                                | "Banner"
                                | "Last Meadow Online"
                                | "HypeSquad Balance"
                                | "HypeSquad Bravery"
                                | "HypeSquad Brilliance"
                                | "Nitro"
                                | "Streaming"
                                | "Profile"
                                | "Badge"
                                | "Normal"
                                | "HypeSquad Events"
                        )
                    {
                        missing.insert(format!("untranslated {id} {lang:?} {label}"));
                    }
                    let (items, header_buttons) = screen;
                    let present = if key == "description" {
                        items.iter().any(|item| match item {
                            Item::Switch { label, description, .. } | Item::Choices { label, description, .. } | Item::Dropdown { label, description, .. } => {
                                label == localized && field["note"].as_str().is_none_or(|note| description == lang.text(note))
                            }
                            Item::Text { label, description, text, placeholder, .. } | Item::Color { label, description, text, placeholder, .. } => {
                                label == localized
                                    && field["note"].as_str().is_none_or(|note| description == lang.text(note))
                                    && (!*placeholder || field["placeholder"].as_str().is_none_or(|source| text == lang.text(source)))
                            }
                            _ => false,
                        })
                    } else {
                        header_buttons.iter().any(|label| label == localized)
                            || items.iter().any(|item| match item {
                                Item::Button { button, .. } => button.label == localized,
                                Item::Choices { choices, .. } => choices.iter().any(|button| button.label == localized),
                                _ => false,
                            })
                    };
                    if !present {
                        missing.insert(format!("{id} {lang:?} {label}"));
                    }
                }
            }
            seen += 1;
        }
        assert_eq!(seen, BUILTIN.iter().filter(|b| tab::plugin_platform_reason(b.id).is_none()).count());
    }
    std::fs::remove_dir_all(root).unwrap();
    assert!(missing.is_empty(), "{missing:#?}");
}
