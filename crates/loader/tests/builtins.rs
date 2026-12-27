//! The built-in plugins, run in the real engine against the stand-in client with the payloads Discord sends.

use std::sync::Arc;

use endcord_common::BUILTIN;
use endcord_runtime::{Area, Engine, Level, Options, Outcome, Permission, StandIn};
use serde_json::{Value, json};

fn engine_with(id: &str) -> (Engine, Arc<StandIn>) {
    let host = StandIn::new();
    let mut engine = Engine::new(host.clone(), Options::default()).unwrap();
    let source = BUILTIN.iter().find(|builtin| builtin.id == id).unwrap().source;
    engine.load(id, source).unwrap();
    engine.start(id).unwrap();
    (engine, host)
}

fn set(engine: &mut Engine, id: &str, key: &str, value: Value) {
    engine.set_setting(id, key, &value.to_string()).unwrap();
}

fn message(id: &str, author: &str, content: &str) -> Value {
    json!({
        "id": id, "channel_id": "100", "guild_id": "200", "content": content, "timestamp": "2026-12-03T10:00:00.000000+00:00",
        "author": { "id": author, "username": format!("user{author}") }, "attachments": [], "embeds": []
    })
}

fn gateway(engine: &mut Engine, event: &str, payload: Value) -> Outcome {
    engine.gateway(event, &payload.to_string())
}

fn json_of(outcome: Outcome) -> (String, Value) {
    match outcome {
        Outcome::Replace(json) => (String::new(), serde_json::from_str(&json).unwrap()),
        Outcome::Retype { event, payload } => (event, serde_json::from_str(&payload).unwrap()),
        other => panic!("expected a change, got {other:?}"),
    }
}

#[test]
fn every_builtin_survives_a_busy_session() {
    let host = StandIn::new();
    host.sign_in(r#"{"id":"1","username":"me","global_name":"Me"}"#);
    let mut engine = Engine::new(host.clone(), Options::default()).unwrap();
    for builtin in BUILTIN {
        engine.load(builtin.id, builtin.source).unwrap_or_else(|error| panic!("{}: {error}", builtin.id));
        engine.start(builtin.id).unwrap_or_else(|error| panic!("{}: {error}", builtin.id));
    }

    let friend = json!({ "id": "2", "username": "friend", "global_name": "Friend", "discriminator": "0", "bot": false });
    let channel = json!({ "id": "100", "guild_id": "200", "name": "general", "type": 0, "position": 0, "permission_overwrites": [] });
    let role = json!({ "id": "300", "name": "Member", "color": 0, "position": 1, "permissions": "0", "managed": false, "mentionable": false });
    let guild = json!({
        "id": "200", "name": "Guild", "owner_id": "1", "icon": null,
        "channels": [channel.clone()],
        "roles": [role.clone()],
        "members": [{ "user": friend.clone(), "roles": ["300"], "joined_at": "2026-01-01T00:00:00.000000+00:00" }],
        "emojis": [{ "id": "600", "name": "party", "animated": false, "roles": [] }],
        "presences": [{ "user": friend.clone(), "status": "online", "activities": [] }],
        "voice_states": [], "member_count": 2
    });
    let message = |id: &str, content: &str| {
        json!({
            "id": id, "channel_id": "100", "guild_id": "200", "content": content,
            "timestamp": "2026-12-03T10:00:00.000000+00:00",
            "author": friend.clone(),
            "member": { "user": friend.clone(), "roles": ["300"], "joined_at": "2026-01-01T00:00:00.000000+00:00" },
            "mentions": [friend.clone()], "mention_everyone": false, "mentions_roles": [],
            "attachments": [{
                "id": "700", "filename": "cat.png", "content_type": "image/png", "size": 10,
                "url": "https://cdn.example/cat.png", "proxy_url": "https://cdn.example/cat.png"
            }],
            "embeds": [{ "type": "link", "url": "https://example.com/p?utm_source=x", "title": "Example" }],
            "reactions": [{ "emoji": { "id": null, "name": "👍" }, "count": 1, "me": false }],
            "pinned": false, "tts": false, "type": 0
        })
    };

    let events: Vec<(&str, Value)> = vec![
        (
            "READY",
            json!({
                "user": { "id": "1", "username": "me", "global_name": "Me" },
                "guilds": [{ "id": "200", "unavailable": true }],
                "private_channels": [{ "id": "400", "type": 1, "recipients": [friend.clone()] }],
                "relationships": [{ "id": "2", "type": 1, "user": friend.clone(), "nickname": null }],
                "presences": [], "session_id": "session", "resume_gateway_url": "wss://example"
            }),
        ),
        ("GUILD_CREATE", guild.clone()),
        (
            "GUILD_UPDATE",
            json!({
                "id": "200", "name": "Guild renamed", "owner_id": "1",
                "channels": [channel.clone()], "roles": [role.clone()], "members": [], "emojis": [], "presences": []
            }),
        ),
        ("MESSAGE_CREATE", message("10", "hello <@1>")),
        ("MESSAGE_UPDATE", message("10", "hello again <@1>")),
        (
            "MESSAGE_REACTION_ADD",
            json!({
                "user_id": "2", "channel_id": "100", "message_id": "10", "guild_id": "200",
                "member": { "user": friend.clone(), "roles": ["300"] },
                "emoji": { "id": null, "name": "👍" }
            }),
        ),
        (
            "MESSAGE_REACTION_REMOVE",
            json!({ "user_id": "2", "channel_id": "100", "message_id": "10", "guild_id": "200", "emoji": { "id": null, "name": "👍" } }),
        ),
        ("TYPING_START", json!({ "channel_id": "100", "guild_id": "200", "user_id": "2", "timestamp": 1 })),
        ("PRESENCE_UPDATE", json!({ "user": friend.clone(), "guild_id": "200", "status": "idle", "activities": [] })),
        ("CHANNEL_CREATE", json!({ "id": "102", "guild_id": "200", "name": "new-channel", "type": 0, "position": 2 })),
        ("CHANNEL_UPDATE", json!({ "id": "102", "guild_id": "200", "name": "renamed-channel", "type": 0, "position": 2 })),
        ("CHANNEL_PINS_UPDATE", json!({ "channel_id": "100", "guild_id": "200", "last_pin_timestamp": "2026-12-03T10:01:00.000000+00:00" })),
        ("THREAD_CREATE", json!({ "id": "103", "guild_id": "200", "parent_id": "100", "name": "a thread", "type": 11, "owner_id": "2" })),
        ("THREAD_DELETE", json!({ "id": "103", "guild_id": "200", "parent_id": "100", "type": 11 })),
        (
            "GUILD_MEMBER_ADD",
            json!({
                "guild_id": "200", "user": friend.clone(), "roles": ["300"],
                "joined_at": "2026-01-01T00:00:00.000000+00:00", "member_count": 3
            }),
        ),
        ("GUILD_MEMBER_UPDATE", json!({ "guild_id": "200", "user": friend.clone(), "roles": ["300"], "nick": "Friendy" })),
        ("GUILD_ROLE_CREATE", json!({ "guild_id": "200", "role": role.clone() })),
        ("GUILD_ROLE_UPDATE", json!({ "guild_id": "200", "role": { "id": "300", "name": "Member+", "color": 1, "position": 2 } })),
        ("GUILD_ROLE_DELETE", json!({ "guild_id": "200", "role_id": "300" })),
        ("GUILD_BAN_ADD", json!({ "guild_id": "200", "user": friend.clone() })),
        ("GUILD_BAN_REMOVE", json!({ "guild_id": "200", "user": friend.clone() })),
        (
            "INVITE_CREATE",
            json!({
                "guild_id": "200", "code": "abc", "channel_id": "100",
                "inviter": { "id": "2", "username": "friend" }, "uses": 0, "max_uses": 0
            }),
        ),
        ("INVITE_DELETE", json!({ "guild_id": "200", "channel_id": "100", "code": "abc" })),
        (
            "VOICE_STATE_UPDATE",
            json!({
                "guild_id": "200", "channel_id": "101", "user_id": "2", "session_id": "voice",
                "self_stream": true, "self_video": false, "member": { "user": friend.clone(), "roles": ["300"] }
            }),
        ),
        ("RELATIONSHIP_ADD", json!({ "id": "2", "type": 1, "user": friend.clone(), "nickname": null, "since": null })),
        ("RELATIONSHIP_REMOVE", json!({ "id": "2", "type": 1, "user": friend.clone() })),
        ("USER_UPDATE", json!({ "id": "2", "username": "friend2", "global_name": "Friend Two", "avatar": "abc", "discriminator": "0" })),
        ("CALL_CREATE", json!({ "channel_id": "400", "message_id": "500", "ringing": ["2"], "region": "eu-central", "voice_states": [] })),
        ("CALL_UPDATE", json!({ "channel_id": "400", "message_id": "500", "region": "eu-west", "ringing": [] })),
        ("CALL_DELETE", json!({ "channel_id": "400" })),
        ("GUILD_MEMBER_REMOVE", json!({ "guild_id": "200", "user": friend.clone() })),
        ("MESSAGE_CREATE", message("11", "to be bulk deleted")),
        ("MESSAGE_DELETE_BULK", json!({ "ids": ["11"], "channel_id": "100", "guild_id": "200" })),
        ("MESSAGE_DELETE", json!({ "id": "10", "channel_id": "100", "guild_id": "200" })),
        ("RESUMED", json!({})),
        ("CHANNEL_DELETE", json!({ "id": "102", "guild_id": "200", "name": "renamed-channel", "type": 0 })),
        ("GUILD_DELETE", json!({ "id": "200" })),
    ];

    for (event, payload) in events {
        let _ = engine.gateway(event, &payload.to_string());
    }

    let errors: Vec<_> = host.logs().into_iter().filter(|line| matches!(line.level, Level::Error)).collect();
    assert!(errors.is_empty(), "a plugin failed during a normal session: {errors:#?}");
}

#[test]
fn every_builtin_loads_with_a_name_and_settings() {
    for builtin in BUILTIN {
        let host = StandIn::new();
        let mut engine = Engine::new(host, Options::default()).unwrap();
        let info = engine.load(builtin.id, builtin.source).unwrap_or_else(|error| panic!("{}: {error}", builtin.id));
        assert!(!info.name.is_empty() && !info.description.is_empty(), "{}", builtin.id);
        engine.start(builtin.id).unwrap_or_else(|error| panic!("{}: {error}", builtin.id));
    }
}

/// A permission a built-in only uses on a path the busy session doesn't take would fail in Discord, not here. So each one
/// declares exactly the permissions whose calls appear in its code.
#[test]
fn every_builtin_declares_the_permissions_it_uses() {
    let calls = |permission: Permission| -> &[&str] {
        match permission {
            Permission::Gateway => &[],
            Permission::GatewayRead => &["ctx.gateway.on("],
            Permission::GatewayWrite => &["ctx.gateway.intercept(", "ctx.gateway.onSend("],
            Permission::UiActions => &[
                "ctx.ui.toast(",
                "ctx.ui.setTitle(",
                "ctx.ui.blockKey(",
                "ctx.ui.pet(",
                "ctx.ui.messageMenu(",
                "ctx.ui.contextMenu(",
                "ctx.ui.onAction(",
                "ctx.ui.playSound(",
                "ctx.commands.register(",
            ],
            Permission::State => &["ctx.state.get(", "ctx.state.list(", "ctx.state.info("],
            Permission::Requests => &["ctx.http.onRequest(", "ctx.http.onResponse("],
            Permission::DiscordApi => &["ctx.discord.request("],
            Permission::Net => &["ctx.net.fetch(", "ctx.net.fetchSync(", "ctx.ui.playSound("],
            Permission::Users => &["ctx.ui.overrideUser(", "ctx.ui.image("],
            Permission::Clipboard => &["ctx.ui.copy("],
            Permission::Open => &["ctx.ui.open("],
        }
    };
    let mut engine = Engine::new(StandIn::new(), Options::default()).unwrap();
    for builtin in BUILTIN {
        let info = engine.load(builtin.id, builtin.source).unwrap();
        assert_eq!(info.api_version, 2, "{}", builtin.id);
        let declared = info.permissions;
        // Calls split over lines, like `ctx.net\n.fetch(`, read as one
        let code: String = builtin.source.chars().filter(|c| !c.is_whitespace()).collect();
        let used: Vec<Permission> = Permission::ALL.into_iter().filter(|&permission| calls(permission).iter().any(|call| code.contains(call))).collect();
        let mut sorted = declared.clone();
        sorted.sort_by_key(|permission| Permission::ALL.iter().position(|each| each == permission));
        assert_eq!(sorted, used, "{}", builtin.id);
    }
}

#[test]
fn the_catalog_has_its_plugins_and_endcords_popular_ones() {
    let shipped = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugins"))
        .unwrap()
        .filter(|entry| entry.as_ref().unwrap().path().extension().is_some_and(|ext| ext == "js"))
        .count();
    assert_eq!(BUILTIN.len(), shipped, "every plugin file is built in");
    let mut engine = Engine::new(StandIn::new(), Options::default()).unwrap();
    let mut popular = 0;
    for builtin in BUILTIN {
        let info = engine.load(builtin.id, builtin.source).unwrap_or_else(|error| panic!("{}: {error}", builtin.id));
        assert!(!info.category.is_empty(), "{} has a category", builtin.id);
        popular += usize::from(info.tags.iter().any(|tag| tag == "popular"));
    }
    assert_eq!(popular, 8, "Endcord's popular ones that Phoenix can run");
}

/// Every built-in's options show in its settings on Discord's Plugins page: a switch for an on/off option, a button
/// per choice (exactly one picked) for a pick-one option, and a line naming its file for a number or text option. A control
/// flipped there writes a value the engine accepts. Its permissions are listed there too.
#[test]
fn every_builtins_options_show_in_its_settings() {
    use endcord_common::page::{self, Action, Catalog, PluginMeta, View};
    use endcord_common::{Paths, tab};

    let root = std::env::temp_dir().join(format!("endcord-builtin-page-{}", std::process::id()));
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
    let (mut flags, mut choices, mut files, mut colors) = (0, 0, 0, 0);
    let mut actions = Vec::new();
    // Dedicated pages hold changes until Save; controls in the popup write at once.
    let mut draft_owners = std::collections::BTreeSet::new();
    let inner = |action: &Action| -> Action {
        match action {
            Action::Draft(inside) => (**inside).clone(),
            other => other.clone(),
        }
    };
    for (id, meta) in &catalog {
        let view = View { settings: Some(id.clone()), ..View::default() };
        let panel = page::build(&paths, "plugins", &catalog, "0.0.0", &view);
        let listed = panel.notes().filter(|note| note.starts_with("Can ")).count();
        assert_eq!(listed, meta.permissions.len(), "{id} lists its permissions in its settings");
        for (key, setting) in meta.settings.as_object().into_iter().flatten() {
            let name = setting.get("page").and_then(Value::as_str).filter(|name| !name.is_empty());
            let on_page = name.is_some();
            let route = if id == page::PROFILE_PLUGIN && name == Some("profile") { "profile" } else { "plugins" };
            let setting_view =
                View { settings: Some(id.clone()), plugin_page: name.filter(|_| route == "plugins").map(|name| (id.clone(), name.into())), ..View::default() };
            let dedicated = on_page.then(|| page::build(&paths, route, &catalog, "0.0.0", &setting_view));
            let built = dedicated.as_ref().unwrap_or(&panel);
            let switches = built.switches();
            // A pick-one setting's choices: buttons, or the choices of its drop-down
            let mut picks: Vec<(Action, bool)> = built.choices().into_iter().map(|(action, _, picked)| (action.clone(), picked)).collect();
            for dropdown in built.dropdowns() {
                picks.extend(dropdown.options.iter().map(|option| (option.action.clone(), option.primary)));
            }
            for dropdown in built.dropdowns().into_iter().filter(|dropdown| dropdown.searchable) {
                let open_view = View { dropdown: Some(dropdown.id), ..setting_view.clone() };
                let open = page::build(&paths, route, &catalog, "0.0.0", &open_view);
                let listed = open.dropdown(dropdown.id).expect("it is still there");
                assert!(listed.open && listed.search.is_some() && listed.options.len() <= page::MAX_FOUND);
                picks.extend(listed.options.iter().map(|option| (option.action.clone(), option.primary)));
            }
            let controls: Vec<Action> = built.controls().iter().map(|control| control.action()).collect();
            let mine = |action: &Action| matches!(inner(action), Action::Flag { plugin, key: k } | Action::Choice { plugin, key: k, .. } if plugin == *id && k == *key);
            let rows: Vec<_> = switches.iter().filter(|(action, ..)| mine(action)).collect();
            let buttons: Vec<_> = picks.iter().filter(|(action, ..)| mine(action)).collect();
            let field = controls.iter().any(|action| matches!(inner(action), Action::Edit { plugin, key: k, .. } if plugin == *id && k == *key));
            let typed = |action: &Action| matches!(inner(action), Action::Edit { plugin, key: k, .. } if plugin == *id && k == *key);
            let theirs: Vec<&Action> =
                switches.iter().map(|(action, ..)| *action).chain(controls.iter()).filter(|action| mine(action) || typed(action)).collect();
            assert!(
                theirs.iter().all(|action| matches!(action, Action::Draft(_)) == on_page),
                "{id}.{key}: the page's changes wait for Save, the panel's are written at once"
            );
            if on_page {
                draft_owners.insert(id.clone());
                actions.extend(rows.iter().map(|(action, ..)| (*action).clone()));
                actions.extend(buttons.iter().map(|(action, _)| action.clone()));
            }
            match setting["type"].as_str() {
                Some("boolean") => {
                    assert_eq!((rows.len(), buttons.len()), (1, 0), "{id}.{key} has one switch");
                    flags += 1;
                }
                Some("select") => {
                    assert!(rows.is_empty() && buttons.len() >= 2, "{id}.{key} has a button per choice");
                    assert_eq!(buttons.iter().filter(|(_, picked)| *picked).count(), 1, "{id}.{key} has one choice picked");
                    choices += buttons.len();
                }
                Some("color") => {
                    let opens = controls.iter().find(|action| matches!(inner(action), Action::Picker { plugin, key: k } if plugin == *id && k == *key));
                    let opens = opens.unwrap_or_else(|| panic!("{id}.{key} has a field that opens its picker")).clone();
                    // Opened, its picker has the square, the hue bar, the numbers and colours to pick
                    let mut view = setting_view.clone();
                    page::act_in(&paths, &catalog, &opens, true, &mut view).unwrap();
                    let open = page::build(&paths, route, &catalog, "0.0.0", &view);
                    let picks = open
                        .controls()
                        .iter()
                        .map(|control| inner(&control.action()))
                        .filter(|action| matches!(action, Action::Pick { plugin, key: k, .. } | Action::Hue { plugin, key: k, .. } | Action::Choice { plugin, key: k, .. } if plugin == id && k == key))
                        .count();
                    assert!(
                        picks >= page::PICKER_COLUMNS * page::PICKER_ROWS + page::PICKER_HUES + page::PALETTE.len(),
                        "{id}.{key} has colours to pick from: {picks}"
                    );
                    colors += 1;
                }
                _ => {
                    assert!(rows.is_empty() && buttons.is_empty(), "{id}.{key} is not a switch");
                    assert!(field, "{id}.{key} is a text field");
                    files += 1;
                }
            }
        }
        let switches = panel.switches();
        actions.extend(switches.iter().map(|(action, ..)| (*action).clone()).filter(|action| matches!(action, Action::Flag { .. })));
        actions.extend(panel.choices().iter().map(|(action, ..)| (*action).clone()));
    }
    let kinds =
        |kind: &str| catalog.values().flat_map(|meta| meta.settings.as_object().into_iter().flatten()).filter(|(_, setting)| setting["type"] == kind).count();
    assert_eq!(flags, kinds("boolean"), "every on/off option of the built-ins");
    assert!(choices >= 2 * kinds("select"), "pick-one options with two choices or more: {choices}");
    assert_eq!(files, kinds("number") + kinds("string"), "every number and text option is a field");
    assert_eq!(colors, kinds("color"), "every colour option has its colours");
    assert!(flags > 0 && choices > 0);

    // Flip every switch the way Discord would (saving the page's), then hand the files to the engine as the loader does.
    let mut view = View::default();
    for action in &actions {
        page::act(&paths, action, true, &mut view).unwrap();
    }
    assert!(view.has_unsaved(page::PROFILE_PLUGIN), "the profile page held its changes");
    for id in draft_owners {
        page::act(&paths, &Action::Save(id.clone()), true, &mut view).unwrap();
        assert!(!view.has_unsaved(&id));
    }
    for id in catalog.keys() {
        let Ok(text) = std::fs::read_to_string(paths.settings(id)) else { continue };
        let values: serde_json::Map<String, Value> = serde_json::from_str(&text).unwrap();
        for (key, value) in values {
            engine.set_setting(id, &key, &value.to_string()).unwrap_or_else(|error| panic!("{id}.{key} = {value}: {error}"));
        }
    }
    _ = std::fs::remove_dir_all(&root);
}

#[test]
fn message_logger_keeps_deleted_messages_marked() {
    let (mut engine, host) = engine_with("message-logger");
    host.sign_in(r#"{"id":"1","username":"me"}"#);
    gateway(&mut engine, "MESSAGE_CREATE", message("10", "2", "hello there"));
    let (event, kept) = json_of(gateway(&mut engine, "MESSAGE_DELETE", json!({ "id": "10", "channel_id": "100", "guild_id": "200" })));
    assert_eq!(event, "MESSAGE_UPDATE");
    assert_eq!(kept["content"], "hello there\n-# (deleted)", "the fake client falls back to a label");
    assert_eq!(kept["author"]["id"], "2", "the whole message goes back, not just the text");

    let log: Value = serde_json::from_str(&host.stored("message-logger", Area::Data).unwrap()).unwrap();
    assert_eq!(log["deleted"][0]["content"], "hello there");
    assert_eq!(log["deleted"][0]["author"]["username"], "user2");

    gateway(&mut engine, "MESSAGE_CREATE", message("16", "2", "a ```fence``` inside\nline two"));
    let (_, fenced) = json_of(gateway(&mut engine, "MESSAGE_DELETE", json!({ "id": "16", "channel_id": "100" })));
    assert_eq!(fenced["content"], "a ```fence``` inside\nline two\n-# (deleted)", "fallback preserves the original markdown");

    set(&mut engine, "message-logger", "deleteStyle", json!("label"));
    gateway(&mut engine, "MESSAGE_CREATE", message("17", "2", "plain"));
    let (_, marked) = json_of(gateway(&mut engine, "MESSAGE_DELETE", json!({ "id": "17", "channel_id": "100" })));
    assert_eq!(marked["content"], "plain\n-# (deleted)");

    set(&mut engine, "message-logger", "deleteStyle", json!("strike"));
    gateway(&mut engine, "MESSAGE_CREATE", message("11", "2", "two\n\nlines"));
    let (_, crossed) = json_of(gateway(&mut engine, "MESSAGE_DELETE", json!({ "id": "11", "channel_id": "100" })));
    assert_eq!(crossed["content"], "~~two~~\n\n~~lines~~\n-# (deleted)");
    gateway(&mut engine, "MESSAGE_CREATE", message("12", "2", "```\ncode\n```"));
    let (_, code) = json_of(gateway(&mut engine, "MESSAGE_DELETE", json!({ "id": "12", "channel_id": "100" })));
    assert_eq!(code["content"], "```\ncode\n```\n-# (deleted)", "a code block isn't crossed out");
}

#[test]
fn message_logger_can_clear_its_saved_history() {
    let host = StandIn::new();
    let seed = json!({"deleted": [{"id":"1", "content":"private", "deletedAt":"2026-12-27T00:00:00Z"}]});
    endcord_runtime::Host::write(host.as_ref(), "message-logger", Area::Data, &seed.to_string());
    let mut engine = Engine::new(host.clone(), Options::default()).unwrap();
    engine.load("message-logger", BUILTIN.iter().find(|p| p.id == "message-logger").unwrap().source).unwrap();
    engine.start("message-logger").unwrap();
    engine.action("message-logger", "clearSaved");
    let stored: Value = serde_json::from_str(&host.stored("message-logger", Area::Data).unwrap()).unwrap();
    assert!(stored.get("deleted").is_none(), "{stored}");
    assert!(host.toasts().iter().any(|(_, text)| text.contains("Saved message history cleared")));
}

#[test]
fn message_logger_retention_is_opt_in_and_removes_expired_records() {
    let host = StandIn::new();
    let seed = json!({"deleted": [
        {"id":"1", "deletedAt":"2000-01-01T00:00:00Z"},
        {"id":"2", "deletedAt":"2999-01-01T00:00:00Z"}
    ]});
    endcord_runtime::Host::write(host.as_ref(), "message-logger", Area::Data, &seed.to_string());
    let mut engine = Engine::new(host.clone(), Options::default()).unwrap();
    engine.load("message-logger", BUILTIN.iter().find(|p| p.id == "message-logger").unwrap().source).unwrap();
    engine.start("message-logger").unwrap();
    let stored = || serde_json::from_str::<Value>(&host.stored("message-logger", Area::Data).unwrap()).unwrap();
    assert_eq!(stored()["deleted"].as_array().unwrap().len(), 2);
    set(&mut engine, "message-logger", "retentionDays", json!(30));
    assert_eq!(stored()["deleted"].as_array().unwrap().len(), 1);
    assert_eq!(stored()["deleted"][0]["id"], "2");
}

#[test]
fn message_logger_marks_native_rows_without_rewriting_their_markdown() {
    let (mut engine, host) = engine_with("message-logger");
    host.enable_deleted_marks();
    let original = "**bold** and [a link](https://example.com)";
    gateway(&mut engine, "MESSAGE_CREATE", message("40", "2", original));
    let (_, kept) = json_of(gateway(&mut engine, "MESSAGE_DELETE", json!({ "id": "40", "channel_id": "100" })));
    assert_eq!(kept["content"], original);

    gateway(&mut engine, "MESSAGE_CREATE", message("41", "2", "one"));
    gateway(&mut engine, "MESSAGE_CREATE", message("42", "2", "two"));
    let event = gateway(&mut engine, "MESSAGE_DELETE_BULK", json!({ "ids": ["41", "99", "42"], "channel_id": "100" }));
    let (_, rest) = json_of(event);
    assert_eq!(rest["ids"], json!(["99"]));
    assert_eq!(host.deleted_marks(), ["40", "41", "42"]);
}

#[test]
fn message_history_actions_change_only_the_selected_message() {
    let (mut engine, host) = engine_with("message-logger");
    host.enable_deleted_marks();
    let action = |engine: &mut Engine, action: &str, id: &str, channel_id: &str| {
        let target = json!({ "action": action, "id": id, "channelId": channel_id }).to_string();
        engine.action_data("message-logger", "messageHistory", &target)
    };

    for id in ["50", "51"] {
        gateway(&mut engine, "MESSAGE_CREATE", message(id, "2", "**kept**"));
        gateway(&mut engine, "MESSAGE_DELETE", json!({ "id": id, "channel_id": "100" }));
    }
    assert_eq!(action(&mut engine, "menu", "50", "999"), None);
    assert_eq!(action(&mut engine, "menu", "50", "100").as_deref(), Some(r#"{"gone":true,"edited":false}"#));
    action(&mut engine, "toggle", "50", "100");
    assert_eq!(host.deleted_marks(), ["51"]);
    action(&mut engine, "toggle", "50", "100");
    assert_eq!(host.deleted_marks(), ["51", "50"]);

    action(&mut engine, "remove", "50", "100");
    assert_eq!(action(&mut engine, "menu", "50", "100"), None);
    let logged: Value = serde_json::from_str(&host.stored("message-logger", Area::Data).unwrap()).unwrap();
    assert_eq!(logged["deleted"].as_array().unwrap().len(), 1);
    assert_eq!(logged["deleted"][0]["id"], "51");

    gateway(&mut engine, "MESSAGE_CREATE", message("60", "2", "before"));
    gateway(&mut engine, "MESSAGE_UPDATE", message("60", "2", "now"));
    assert_eq!(action(&mut engine, "menu", "60", "100").as_deref(), Some(r#"{"gone":false,"edited":true}"#));
    action(&mut engine, "remove", "60", "100");
    assert_eq!(action(&mut engine, "menu", "60", "100").as_deref(), Some(r#"{"gone":false,"edited":false}"#));
    let changes: Vec<(bool, Value)> = host.local_message_changes().into_iter().map(|(delete, json)| (delete, serde_json::from_str(&json).unwrap())).collect();
    assert_eq!(
        changes,
        [
            (false, json!({ "id": "50", "channel_id": "100", "content": "**kept**" })),
            (false, json!({ "id": "50", "channel_id": "100", "content": "**kept**" })),
            (true, json!({ "id": "50", "channel_id": "100" })),
            (false, json!({ "id": "60", "channel_id": "100", "content": "now" })),
        ]
    );
}

#[test]
fn message_logger_leaves_what_it_is_told_to_alone() {
    let (mut engine, host) = engine_with("message-logger");
    host.sign_in(r#"{"id":"1","username":"me"}"#);
    let delete = |id: &str| json!({ "id": id, "channel_id": "100" });
    assert_eq!(gateway(&mut engine, "MESSAGE_DELETE", delete("never-seen")), Outcome::Pass);

    gateway(&mut engine, "MESSAGE_CREATE", message("11", "1", "mine"));
    let (event, mine) = json_of(gateway(&mut engine, "MESSAGE_DELETE", delete("11")));
    assert_eq!(event, "MESSAGE_CREATE", "your own come back as a message: Phoenix took it off the screen already");
    assert_eq!(mine["content"], "mine\n-# (deleted)");
    assert!(mine.get("nonce").is_none(), "without the nonce that would tie it to a message being sent");
    set(&mut engine, "message-logger", "ignoreSelf", json!(true));
    gateway(&mut engine, "MESSAGE_CREATE", message("14", "1", "mine too"));
    assert_eq!(gateway(&mut engine, "MESSAGE_DELETE", delete("14")), Outcome::Pass);

    let mut bot = message("12", "3", "beep");
    bot["author"]["bot"] = json!(true);
    set(&mut engine, "message-logger", "ignoreBots", json!(true));
    gateway(&mut engine, "MESSAGE_CREATE", bot);
    assert_eq!(gateway(&mut engine, "MESSAGE_DELETE", delete("12")), Outcome::Pass);

    let mut ephemeral = message("15", "2", "only you can see this");
    ephemeral["flags"] = json!(64);
    gateway(&mut engine, "MESSAGE_CREATE", ephemeral);
    assert_eq!(gateway(&mut engine, "MESSAGE_DELETE", delete("15")), Outcome::Pass, "Discord removes those itself");

    set(&mut engine, "message-logger", "logDeletes", json!(false));
    gateway(&mut engine, "MESSAGE_CREATE", message("13", "2", "x"));
    assert_eq!(gateway(&mut engine, "MESSAGE_DELETE", delete("13")), Outcome::Pass);
}

#[test]
fn message_logger_shows_earlier_versions_of_edits() {
    let (mut engine, host) = engine_with("message-logger");
    host.sign_in(r#"{"id":"1","username":"me"}"#);
    gateway(&mut engine, "MESSAGE_CREATE", message("20", "2", "first"));
    let (_, edited) = json_of(gateway(&mut engine, "MESSAGE_UPDATE", message("20", "2", "second")));
    assert_eq!(edited["content"], "-# first (edited)\nsecond");
    let (_, again) = json_of(gateway(&mut engine, "MESSAGE_UPDATE", message("20", "2", "third")));
    assert_eq!(again["content"], "-# first (edited)\n-# second (edited)\nthird", "the cache holds the real text, not our marks");
    let (_, embed) = json_of(gateway(&mut engine, "MESSAGE_UPDATE", message("20", "2", "third")));
    assert_eq!(embed["content"], again["content"], "an update carrying the same text keeps the earlier versions showing");
    assert_eq!(gateway(&mut engine, "MESSAGE_UPDATE", json!({ "id": "20", "channel_id": "100", "embeds": [] })), Outcome::Pass);
    let (_, deleted) = json_of(gateway(&mut engine, "MESSAGE_DELETE", json!({ "id": "20", "channel_id": "100" })));
    assert_eq!(deleted["content"], "-# first (edited)\n-# second (edited)\nthird\n-# (deleted)");

    // Your own: the text stays as you wrote it (Discord puts it in the edit box), what it said before goes in a card
    gateway(&mut engine, "MESSAGE_CREATE", message("21", "1", "my typo"));
    let (_, own) = json_of(gateway(&mut engine, "MESSAGE_UPDATE", message("21", "1", "my fix")));
    assert_eq!(own["content"], "my fix", "your own text isn't marked");
    assert_eq!(own["embeds"].as_array().map(Vec::len), Some(1));
    assert_eq!(own["embeds"][0]["description"], "my typo (edited)");
    assert_eq!(own["embeds"][0]["footer"]["text"], "Message Logger");
    let (_, twice) = json_of(gateway(&mut engine, "MESSAGE_UPDATE", message("21", "1", "my final")));
    assert_eq!(twice["embeds"].as_array().map(Vec::len), Some(1), "one card, not one per edit");
    assert_eq!(twice["embeds"][0]["description"], "my typo (edited)\nmy fix (edited)");
    let (event, gone) = json_of(gateway(&mut engine, "MESSAGE_DELETE", json!({ "id": "21", "channel_id": "100" })));
    assert_eq!(event, "MESSAGE_CREATE");
    assert_eq!(gone["content"], "-# my typo (edited)\n-# my fix (edited)\nmy final\n-# (deleted)");
    assert_eq!(gone["embeds"], json!([]), "the card goes: the text has it all");
    set(&mut engine, "message-logger", "logEdits", json!(false));
    gateway(&mut engine, "MESSAGE_CREATE", message("22", "2", "a"));
    assert_eq!(gateway(&mut engine, "MESSAGE_UPDATE", message("22", "2", "b")), Outcome::Pass);
}

#[test]
fn message_logger_keeps_what_it_knows_from_a_bulk_delete() {
    let (mut engine, _) = engine_with("message-logger");
    gateway(&mut engine, "MESSAGE_CREATE", message("30", "2", "a"));
    let (_, rest) = json_of(gateway(&mut engine, "MESSAGE_DELETE_BULK", json!({ "ids": ["30", "31"], "channel_id": "100" })));
    assert_eq!(rest["ids"], json!(["31"]));
    gateway(&mut engine, "MESSAGE_CREATE", message("32", "2", "b"));
    let (event, lone) = json_of(gateway(&mut engine, "MESSAGE_DELETE_BULK", json!({ "ids": ["32"], "channel_id": "100" })));
    assert_eq!((event.as_str(), lone["content"].as_str()), ("MESSAGE_UPDATE", Some("b\n-# (deleted)")), "a lone message is marked");
    gateway(&mut engine, "MESSAGE_CREATE", message("33", "2", "c"));
    gateway(&mut engine, "MESSAGE_CREATE", message("34", "2", "d"));
    assert_eq!(gateway(&mut engine, "MESSAGE_DELETE_BULK", json!({ "ids": ["33", "34"], "channel_id": "100" })), Outcome::Drop);
}

#[test]
fn silent_typing_stops_your_typing_from_being_sent_while_it_is_enabled() {
    let (mut engine, _) = engine_with("silent-typing");
    assert!(engine.wants().requests(), "it listens to requests");
    let typing = json!({ "method": "POST", "path": "/channels/123/typing", "query": {}, "body": null });
    assert_eq!(engine.request(&typing.to_string()), Outcome::Drop);
    let send = json!({ "method": "POST", "path": "/channels/123/messages", "query": {}, "body": { "content": "hi" } });
    assert_eq!(engine.request(&send.to_string()), Outcome::Pass, "messages still go");
    set(&mut engine, "silent-typing", "isEnabled", json!(false));
    assert_eq!(engine.request(&typing.to_string()), Outcome::Pass, "toggled off, typing shows again");
    let others = json!({ "channel_id": "1", "guild_id": "2", "user_id": "3", "timestamp": 1 });
    assert_eq!(gateway(&mut engine, "TYPING_START", others), Outcome::Pass, "others typing always shows, as in Endcord");
}

fn ready(guilds: Value, groups: Value, relationships: Value) -> Value {
    json!({
        "user": { "id": "1", "username": "me" },
        "users": [{ "id": "2", "username": "friend", "discriminator": "0" }, { "id": "3", "username": "asker", "discriminator": "0" }],
        "guilds": guilds, "private_channels": groups, "relationships": relationships
    })
}

#[test]
fn relationship_notifier_tells_what_others_did_and_not_what_you_did() {
    let (mut engine, host) = engine_with("relationship-notifier");
    let guilds = json!([{ "id": "200", "properties": { "name": "Guild" } }, { "id": "201", "name": "Other" }]);
    let groups = json!([{ "id": "400", "type": 3, "name": "", "recipient_ids": ["2", "3"] }, { "id": "401", "type": 1, "recipient_ids": ["2"] }]);
    let relationships = json!([{ "id": "2", "type": 1, "user_id": "2" }, { "id": "3", "type": 3, "user_id": "3" }]);
    gateway(&mut engine, "READY", ready(guilds, groups, relationships));
    assert!(host.toasts().is_empty(), "a first start has nothing to compare with");

    gateway(&mut engine, "RELATIONSHIP_REMOVE", json!({ "id": "2", "type": 1 }));
    gateway(&mut engine, "RELATIONSHIP_REMOVE", json!({ "id": "3", "type": 3 }));
    gateway(&mut engine, "CHANNEL_DELETE", json!({ "id": "400", "type": 3 }));
    let toasts: Vec<String> = host.toasts().into_iter().map(|(_, text)| text).collect();
    assert_eq!(toasts, ["friend removed you as a friend.", "A friend request from asker has been removed.", "You were removed from the group friend, asker."]);

    // What you do yourself: the loader says so first
    let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
    gateway(&mut engine, "RELATIONSHIP_ADD", json!({ "id": "2", "type": 1, "user": { "id": "2", "username": "friend", "discriminator": "0" } }));
    gateway(&mut engine, "ENDCORD_USER_ACTION", json!({ "kind": "relationships", "at": now() }));
    gateway(&mut engine, "RELATIONSHIP_REMOVE", json!({ "id": "2", "type": 1 }));
    gateway(&mut engine, "CHANNEL_CREATE", json!({ "id": "402", "type": 3, "name": "Pals", "recipients": [] }));
    gateway(&mut engine, "ENDCORD_USER_ACTION", json!({ "kind": "group_dms", "at": now() }));
    gateway(&mut engine, "CHANNEL_DELETE", json!({ "id": "402", "type": 3 }));
    assert_eq!(host.toasts().len(), 3, "nothing new: you removed them");

    // A server waits a moment for "You have left the server"
    gateway(&mut engine, "GUILD_DELETE", json!({ "id": "201", "unavailable": true }));
    gateway(&mut engine, "GUILD_DELETE", json!({ "id": "200" }));
    gateway(&mut engine, "GUILD_DELETE", json!({ "id": "201" }));
    std::thread::sleep(std::time::Duration::from_millis(3100));
    engine.run_timers();
    let toasts: Vec<String> = host.toasts().into_iter().map(|(_, text)| text).collect();
    assert_eq!(toasts[3..], ["You were removed from the server Guild."], "a server that is down isn't left");
    assert!(host.logs().iter().all(|line| line.level != Level::Error), "{:?}", host.logs());
}

#[test]
fn relationship_notifier_tells_what_was_lost_while_discord_was_closed() {
    let host = StandIn::new();
    let source = BUILTIN.iter().find(|builtin| builtin.id == "relationship-notifier").unwrap().source;
    {
        let mut engine = Engine::new(host.clone(), Options::default()).unwrap();
        engine.load("relationship-notifier", source).unwrap();
        engine.start("relationship-notifier").unwrap();
        let groups = json!([{ "id": "400", "type": 3, "name": "Team", "recipient_ids": ["2"] }]);
        let relationships = json!([{ "id": "2", "type": 1, "user_id": "2" }, { "id": "3", "type": 3, "user_id": "3" }]);
        gateway(&mut engine, "READY", ready(json!([{ "id": "200", "name": "Guild" }, { "id": "201", "name": "Down" }]), groups, relationships));
    }
    // The next start: Discord closed, the friend and the request gone, the group and a server too; one server is down
    let mut engine = Engine::new(host.clone(), Options::default()).unwrap();
    engine.load("relationship-notifier", source).unwrap();
    engine.start("relationship-notifier").unwrap();
    let next = json!({
        "user": { "id": "1", "username": "me" }, "users": [],
        "guilds": [{ "id": "201", "unavailable": true }], "private_channels": [], "relationships": []
    });
    gateway(&mut engine, "READY", next);
    let mut toasts: Vec<String> = host.toasts().into_iter().map(|(_, text)| text).collect();
    toasts.sort();
    assert_eq!(
        toasts,
        [
            "Friend request from asker has been revoked.",
            "You are no longer friends with friend.",
            "You are no longer in the group Team.",
            "You are no longer in the server Guild."
        ],
        "names kept from the last session"
    );
}

#[test]
fn oneko_shows_the_panda_and_the_others_when_asked() {
    let (mut engine, host) = engine_with("oneko");
    let ids = |host: &StandIn| -> Vec<String> {
        host.pets()
            .iter()
            .map(|(_, spec)| {
                let spec: Value = serde_json::from_str(spec).unwrap();
                spec["id"].as_str().map_or_else(|| spec["kind"].as_str().unwrap().to_owned(), str::to_owned)
            })
            .collect()
    };
    assert_eq!(ids(&host), ["ec-oneko-panda"], "only the panda by default");
    let (_, panda) = &host.pets()[0];
    let panda: Value = serde_json::from_str(panda).unwrap();
    assert_eq!(panda["frames"]["sit"].as_array().unwrap().len(), 16, "drawn on a 16-pixel grid");
    assert_eq!((panda["follows"].clone(), panda["speed"].clone(), panda["sleepAfter"].clone()), (json!(["ec-oneko-puppy", "oneko"]), json!(9), json!(50)));
    set(&mut engine, "oneko", "cat", json!(true));
    set(&mut engine, "oneko", "puppy", json!(true));
    assert_eq!(ids(&host), ["ec-oneko-panda", "oneko", "ec-oneko-puppy"]);
    set(&mut engine, "oneko", "panda", json!(false));
    assert_eq!(ids(&host), ["oneko", "ec-oneko-puppy"]);
    engine.stop("oneko").unwrap();
    assert!(host.pets().is_empty(), "stopping takes every pet away");
}

#[test]
fn hide_endcord_is_a_plugin_to_turn_on() {
    let (_, host) = engine_with("hide-endcord");
    assert!(host.logs().iter().all(|line| line.level != Level::Error));
}

#[test]
fn clear_urls_strips_tracking_params_in_messages_and_embeds() {
    let (mut engine, _host) = engine_with("clear-urls");
    let mut payload = message("1", "2", "see https://example.com/p?id=7&utm_source=x&fbclid=abc#frag and https://ok.test/a");
    payload["embeds"] = json!([{ "url": "https://example.com/p?id=7&utm_source=x", "title": "an example" }]);
    let (_, out) = json_of(gateway(&mut engine, "MESSAGE_CREATE", payload));
    assert_eq!(out["content"], "see https://example.com/p?id=7#frag and https://ok.test/a");
    assert_eq!(out["embeds"][0]["url"], "https://example.com/p?id=7", "link previews are cleaned too");
    // a link with nothing to strip passes through untouched
    assert_eq!(gateway(&mut engine, "MESSAGE_CREATE", message("2", "2", "https://example.com/p?id=7")), Outcome::Pass);
}

fn signed_in(id: &str) -> (Engine, Arc<StandIn>) {
    let host = StandIn::new();
    host.sign_in(&format!(r#"{{"id":"{id}","username":"me","premium_type":0}}"#));
    (Engine::new(host.clone(), Options::default()).unwrap(), host)
}

fn start(engine: &mut Engine, id: &str) {
    let source = BUILTIN.iter().find(|builtin| builtin.id == id).unwrap().source;
    engine.load(id, source).unwrap();
    engine.start(id).unwrap();
}

fn send(engine: &mut Engine, channel: &str, content: &str) -> Option<String> {
    let request = json!({ "method": "POST", "path": format!("/channels/{channel}/messages"), "query": {}, "body": { "content": content } });
    match engine.request(&request.to_string()) {
        Outcome::Replace(json) => serde_json::from_str::<Value>(&json).unwrap()["body"]["content"].as_str().map(str::to_owned),
        _ => None,
    }
}

#[test]
fn fake_nitro_claims_nitro_and_sends_emojis_you_cant_use_as_links() {
    let (mut engine, host) = signed_in("1");
    start(&mut engine, "fake-nitro");
    assert_eq!(host.overrides(), vec![("@me".to_owned(), r#"{"premium_type":2}"#.to_owned())], "Discord is told you have Nitro");
    let guild = json!({
        "id": "10", "owner_id": "2", "channels": [
            { "id": "100", "permission_overwrites": [] },
            { "id": "101", "permission_overwrites": [{ "id": "10", "type": 0, "allow": "0", "deny": "16384" }] }
        ],
        "roles": [{ "id": "10", "name": "@everyone", "permissions": "0" }],
        "members": [{ "user": { "id": "1", "username": "me" }, "roles": [] }],
        "emojis": [{ "id": "500", "name": "here", "animated": false }, { "id": "501", "name": "moving", "animated": true }],
        "stickers": [
            { "id": "800", "name": "party", "format_type": 1, "available": true, "guild_id": "10" },
            { "id": "801", "name": "other", "format_type": 4, "available": true, "guild_id": "20" },
            { "id": "802", "name": "gone", "format_type": 1, "available": false, "guild_id": "10" }
        ]
    });
    gateway(&mut engine, "GUILD_CREATE", guild);
    assert_eq!(send(&mut engine, "100", "hi <:here:500>"), None, "a still emoji of this server is yours to use");
    assert_eq!(
        send(&mut engine, "100", "hi <a:moving:501> there"),
        Some("hi [moving](https://cdn.discordapp.com/emojis/501.gif?size=48&name=moving&lossless=true) there".to_owned()),
        "an animated one becomes a link"
    );
    assert_eq!(
        send(&mut engine, "999", "<:far:777>"),
        Some("[far](https://cdn.discordapp.com/emojis/777.webp?size=48&name=far&lossless=true)".to_owned()),
        "an emoji from elsewhere too"
    );
    assert_eq!(send(&mut engine, "100", r"\<:far:777>"), None, "an escaped one stays text");

    let sticker_request = |channel: &str, content: &str, ids: &[&str]| {
        json!({
            "method": "POST", "path": format!("/channels/{channel}/messages"), "query": {},
            "body": { "content": content, "sticker_ids": ids }
        })
    };
    assert_eq!(engine.request(&sticker_request("100", "", &["800"]).to_string()), Outcome::Pass, "an available sticker from your own server stays a sticker");
    let Outcome::Replace(json) = engine.request(&sticker_request("100", "", &["801"]).to_string()) else {
        panic!("a sticker from another server becomes a link");
    };
    let changed: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(
        changed["body"],
        json!({
            "content": "[other](https://media.discordapp.net/stickers/801.gif?size=160&name=other&lossless=true)",
            "sticker_ids": []
        })
    );
    let Outcome::Replace(json) = engine.request(&sticker_request("100", "look", &["802"]).to_string()) else {
        panic!("an unavailable sticker becomes a link");
    };
    let changed: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(changed["body"]["content"], "look [gone](https://media.discordapp.net/stickers/802.png?size=160&name=gone&lossless=true)");

    assert!(send(&mut engine, "101", "<:far:777>").is_some());
    assert!(host.toasts().iter().any(|(_, text)| text.contains("can't embed links")), "a channel without Embed Links gets one notice");
    set(&mut engine, "fake-nitro", "disableEmbedPermissionCheck", json!(true));
    let before = host.toasts().len();
    send(&mut engine, "101", "<:far:777>");
    assert_eq!(host.toasts().len(), before, "the setting turns the notice off");

    set(&mut engine, "fake-nitro", "useHyperLinks", json!(false));
    assert_eq!(send(&mut engine, "999", "<:far:777>"), Some("https://cdn.discordapp.com/emojis/777.webp?size=48&name=far&lossless=true".to_owned()));

    // Received: the link becomes the emoji again, and its preview goes
    let mut fake = message("1", "2", "[far](https://cdn.discordapp.com/emojis/777.webp?size=48&name=far&lossless=true)");
    fake["embeds"] = json!([{ "type": "image", "url": "https://cdn.discordapp.com/emojis/777.webp?size=48&name=far&lossless=true" }]);
    let (_, out) = json_of(gateway(&mut engine, "MESSAGE_CREATE", fake));
    assert_eq!((out["content"].as_str(), out["embeds"].as_array().unwrap().len()), (Some("<:far:777>"), 0));
    let (_, sticker) = json_of(gateway(
        &mut engine,
        "MESSAGE_CREATE",
        message("3", "2", "[other](https://media.discordapp.net/stickers/801.gif?size=160&name=other&lossless=true)"),
    ));
    assert_eq!(sticker["sticker_items"][0]["format_type"], 4, "a GIF sticker keeps its format");
    assert_eq!(gateway(&mut engine, "MESSAGE_CREATE", message("2", "2", "look https://cdn.discordapp.com/emojis/7.png")), Outcome::Pass, "not in a sentence");
    set(&mut engine, "fake-nitro", "enableEmojiBypass", json!(false));
    set(&mut engine, "fake-nitro", "enableStickerBypass", json!(false));
    set(&mut engine, "fake-nitro", "enableStreamQualityBypass", json!(false));
    assert!(host.overrides().is_empty(), "with every bypass off, Discord sees your real Nitro");
}

#[test]
fn fake_mute_says_muted_only_while_on_and_keeps_discord_unmuted() {
    let (mut engine, host) = signed_in("1");
    start(&mut engine, "fake-mute");
    let state = json!({ "self_mute": false, "self_deaf": false, "self_video": false }).to_string();
    assert_eq!(engine.gateway("@send:VOICE_STATE_UPDATE", &state), Outcome::Pass, "off: as it is");
    set(&mut engine, "fake-mute", "active", json!(true));
    assert!(host.toasts().iter().any(|(_, text)| text.contains("Fake Mute is on")));
    let (_, sent) = json_of(engine.gateway("@send:VOICE_STATE_UPDATE", &state));
    assert_eq!(sent, json!({ "self_mute": true, "self_deaf": false, "self_video": false }));
    let (_, back) = json_of(gateway(&mut engine, "VOICE_STATE_UPDATE", json!({ "user_id": "1", "self_mute": true, "self_deaf": false })));
    assert_eq!(back["self_mute"], false, "Discord keeps its microphone on");
    assert_eq!(gateway(&mut engine, "VOICE_STATE_UPDATE", json!({ "user_id": "2", "self_mute": true })), Outcome::Pass, "others are as they are");
}

#[test]
fn custom_profile_shows_yours_and_the_ones_shared_on_endcords_server() {
    let (mut engine, host) = signed_in("1");
    start(&mut engine, "custom-profile");
    assert!(host.overrides().is_empty(), "nothing set, nothing laid over");
    set(&mut engine, "custom-profile", "globalName", json!("Panda"));
    set(&mut engine, "custom-profile", "accentColor", json!("#9ccbff"));
    set(&mut engine, "custom-profile", "staff", json!(true));
    set(&mut engine, "custom-profile", "nitroLevel", json!(3));
    set(&mut engine, "custom-profile", "bio", json!("hello"));
    assert!(engine.set_setting("custom-profile", "email", r#""panda@example.com""#).is_err());
    let overrides = host.overrides();
    let (_, mine) = overrides.iter().find(|(user, _)| user == "@me").unwrap();
    let mine: Value = serde_json::from_str(mine).unwrap();
    assert_eq!((mine["global_name"].clone(), mine["accent_color"].clone(), mine["public_flags"].clone()), (json!("Panda"), json!(0x9ccbff), json!(1)));
    assert!(mine.get("email").is_none(), "account fields cannot be overridden");

    // Your real badges go while custom ones are set, as in Endcord; a badge another plugin added stays after them
    let response = json!({ "status": 200, "body": {
        "user": { "id": "1", "username": "me" }, "user_profile": { "bio": "real" },
        "badges": [{ "id": "hypesquad_house_2", "icon": "011940fd013da3f7fb926e4a1cd2e618" }, { "id": "global_badges_badge_0", "icon": "ecec6869" }]
    }, "request": { "method": "GET", "path": "/users/1/profile" } });
    let Outcome::Replace(json) = engine.response(&response.to_string()) else { panic!("the profile changes") };
    let profile: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(profile["body"]["user_profile"]["bio"], "hello");
    let ids: Vec<&str> = profile["body"]["badges"].as_array().unwrap().iter().map(|badge| badge["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["staff", "premium", "global_badges_badge_0"], "in Discord's order, the real ones gone");
    assert_eq!(profile["body"]["badges"][1]["icon"], "2895086c18d5531d499862e41d1155a6", "Gold");
    assert_eq!(profile["body"]["premium_type"], 2, "a Nitro badge looks like Nitro");
    assert_eq!(profile["body"]["user_profile"]["theme_colors"], json!([0x9ccbff, 0x9ccbff]), "one colour is both ends");
    set(&mut engine, "custom-profile", "accentColor2", json!("#eb459e"));
    let Outcome::Replace(json) = engine.response(&response.to_string()) else { panic!() };
    assert_eq!(serde_json::from_str::<Value>(&json).unwrap()["body"]["user_profile"]["theme_colors"], json!([0x9ccbff, 0xeb459e]));

    // Badges of every kind, in Endcord's order: flags, Nitro, boost, the special ones, then the tiered ones
    set(&mut engine, "custom-profile", "boostLevel", json!(2));
    set(&mut engine, "custom-profile", "oldName", json!("panda#0001"));
    set(&mut engine, "custom-profile", "gift", json!("gift_hero"));
    set(&mut engine, "custom-profile", "tier_account_age", json!(4));
    let Outcome::Replace(json) = engine.response(&response.to_string()) else { panic!() };
    let profile: Value = serde_json::from_str(&json).unwrap();
    let badges = profile["body"]["badges"].as_array().unwrap();
    let ids: Vec<&str> = badges.iter().map(|badge| badge["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["staff", "premium", "guild_booster_lvl3", "legacy_username", "gift_hero", "tier_account_age", "global_badges_badge_0"]);
    assert_eq!(badges[3]["description"], "Originally known as panda#0001");
    assert!(badges[4]["icon"].as_str().unwrap().starts_with("ecec"), "a picture off badge-icons loads through its stand-in");
    assert_eq!(badges[5]["description"], "Account Age - Blossom");
    assert_eq!(profile["body"]["legacy_username"], "panda#0001");
    assert!(profile["body"]["premium_guild_since"].is_string());

    // From Discord's shop, by name: the decoration's own picture, the nameplate's folder and palette, a name style
    set(&mut engine, "custom-profile", "decorationAsset", json!("1574550629324431561"));
    set(&mut engine, "custom-profile", "nameplate", json!("1574557542804095046"));
    set(&mut engine, "custom-profile", "nameFont", json!(4));
    let overrides = host.overrides();
    let (_, mine) = overrides.iter().find(|(user, _)| user == "@me").unwrap();
    let mine: Value = serde_json::from_str(mine).unwrap();
    assert_eq!(mine["avatar_decoration_data"]["asset"], "a_ea9ca1dc8bb069ccea6e62cb7970ec91", "Snow Flurries, drawn from its own picture");
    assert_eq!(mine["avatar_decoration_data"]["sku_id"], "1574550629324431561");
    assert_eq!(mine["collectibles"]["nameplate"]["asset"], "nameplates/snow_day/1574557542804095046/");
    assert_eq!(mine["collectibles"]["nameplate"]["palette"], "cobalt");
    assert_eq!(mine["display_name_styles"], json!({ "font_id": 4, "effect_id": 1, "colors": [0x9ccbff] }), "Chicle, solid, Endcord's first colour");

    // Not in the Endcord server: sharing says that only you see it, as Endcord does
    gateway(&mut engine, "READY", json!({ "user": { "id": "1", "username": "me" }, "guilds": [{ "id": "5" }] }));
    engine.action("custom-profile", "share");
    let copied = host.copied();
    // Written as Endcord's Electron version writes it, so it reads it
    let shared: Value = serde_json::from_str(copied[0].strip_prefix("ecp1 ").unwrap_or_else(|| panic!("ecp1 and JSON: {copied:?}"))).unwrap();
    assert!(!copied[0].contains('\n') && !copied[0].contains("panda@example.com"), "one line; email and phone never leave this computer");
    assert_eq!(shared["nitroLevel"], 3, "the Nitro badge is shared without claiming Nitro, as in Endcord");
    assert_eq!(shared["globalName"], "Panda");
    assert_eq!((shared["decorationAsset"].as_str(), shared["nameplate"]["skuId"].as_str()), (Some("1574550629324431561"), Some("1574557542804095046")));
    assert_eq!(shared["displayNameStyles"]["fontId"], 4);
    assert!(host.toasts().iter().any(|(_, text)| text.contains("Only you can see this profile")), "{:?}", host.toasts());
    gateway(&mut engine, "GUILD_CREATE", json!({ "id": "1543323763695820942" }));
    engine.action("custom-profile", "share");
    assert!(host.toasts().last().unwrap().1.contains("Paste it in #profiles"));
    // The page's Save: the profile shows now, and it says how to share it
    engine.action("custom-profile", "saved");
    assert!(host.toasts().last().unwrap().1.starts_with("Saved. To show it to other Endcord users"), "{:?}", host.toasts().last());
    let typed = engine.command_text("/shareprofile", r#"{"channel_id":"1575191153672986694"}"#).expect("the command writes the message");
    assert_eq!(typed, host.copied().last().unwrap().as_str(), "the same message as Share copies");
    engine.action("custom-profile", "join");
    assert_eq!(host.opened().last().map(String::as_str), Some("https://discord.gg/endcord"));

    // Your share arriving in the channel is what was shared: saving the same again says so
    let mut posted = message("49", "1", &typed);
    posted["channel_id"] = json!("1575191153672986694");
    gateway(&mut engine, "MESSAGE_CREATE", posted);
    assert!(host.stored("custom-profile", Area::Data).unwrap().contains("\"published\""));
    engine.action("custom-profile", "saved");
    assert_eq!(host.toasts().last().unwrap().1, "Saved. Other Endcord users see it as you last shared it.");

    set(&mut engine, "custom-profile", "showOthers", json!(true));
    // A message written by Endcord's Electron version reads the same
    let electron = r#"ecp1 {"username":"44444","globalName":"44444","nitro":true,"accentColor":5330928,"accentColor2":4545005,"decorationAsset":"1513660143726760126","tieredBadges":{"game_variety":5,"game_time":5,"streaming":5,"account_age":9},"boostMonths":8,"customBadgeIds":["gift_patron"],"nitroLevel":4,"badgeFlags":0,"bio":"?","pronouns":"he/him","createdAt":"2015-11-12","profileEffectId":"1574557822639804446","profileFrameId":"1526698360080306276","nameplate":{"skuId":"1574557542804095046","asset":"nameplates/snow_day/1574557542804095046/","label":"Glittering streams of blue snow swirl and sparkle across a deep cobalt background.","palette":"cobalt"}}"#;
    let mut post = message("48", "8", electron);
    post["channel_id"] = json!("1575191153672986694");
    gateway(&mut engine, "MESSAGE_CREATE", post);
    let overrides = host.overrides();
    let (_, theirs) = overrides.iter().find(|(user, _)| user == "8").expect("an Electron user's profile shows");
    let theirs: Value = serde_json::from_str(theirs).unwrap();
    assert_eq!(theirs["username"], "44444");
    assert_eq!(theirs["collectibles"]["nameplate"]["palette"], "cobalt");
    assert_eq!(theirs["avatar_decoration_data"]["asset"], "a_89159445e0bf6cc419df521830282e05", "Andy's Room Clouds, by its shop id");
    let unknown = electron.replace("1513660143726760126", "1999999999999999999");
    let mut post = message("47", "6", &unknown);
    post["channel_id"] = json!("1575191153672986694");
    gateway(&mut engine, "MESSAGE_CREATE", post);
    let overrides = host.overrides();
    let (_, theirs) = overrides.iter().find(|(user, _)| user == "6").unwrap();
    let theirs: Value = serde_json::from_str(theirs).unwrap();
    assert!(theirs["avatar_decoration_data"]["asset"].as_str().unwrap().starts_with("ecec"), "a decoration the list doesn't have: the shop's picture");

    // Someone else's, in Endcord's format: their username shows, their display name stays theirs (as in Endcord)
    let content = format!(
        "**Other**\n-# ||ecp2 {}||",
        r#"{"username":"other_one","globalName":"Other","bio":"hi","badgeFlags":64,"avatar":"https://evil.example/x.png"}"#
    );
    let mut post = message("50", "7", &content);
    post["channel_id"] = json!("1575191153672986694");
    gateway(&mut engine, "MESSAGE_CREATE", post);
    let overrides = host.overrides();
    let (_, other) = overrides.iter().find(|(user, _)| user == "7").expect("the author's profile is laid over them");
    let other: Value = serde_json::from_str(other).unwrap();
    assert_eq!((other["username"].as_str(), other.get("global_name")), (Some("other_one"), None));
    assert!(other.get("email").is_none());
    let response = json!({ "status": 200, "body": { "user": { "id": "7", "username": "o" }, "badges": [{ "id": "early_supporter", "icon": "7060786766c9c840eb3019e725d2b358" }] }, "request": { "method": "GET", "path": "/users/7/profile" } });
    let Outcome::Replace(json) = engine.response(&response.to_string()) else { panic!() };
    let profile: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(profile["body"]["user_profile"]["bio"].as_str(), Some("hi"));
    let ids: Vec<&str> = profile["body"]["badges"].as_array().unwrap().iter().map(|badge| badge["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["hypesquad_house_1"], "their custom badges replace their real ones too");
    assert!(host.stored("custom-profile", Area::Data).unwrap().contains("Other"), "kept for the next start");
    assert!(!host.stored("custom-profile", Area::Data).unwrap().contains("evil"), "pictures from elsewhere are dropped");
    set(&mut engine, "custom-profile", "showOthers", json!(false));
    assert!(host.overrides().iter().all(|(user, _)| user != "7"), "others' profiles hide with the setting");
    set(&mut engine, "custom-profile", "showOthers", json!(true));
    gateway(&mut engine, "MESSAGE_DELETE", json!({ "id": "50", "channel_id": "1575191153672986694" }));
    assert!(host.overrides().iter().all(|(user, _)| user != "7"), "a profile taken down goes");

    // The mirror: every profile in the channel, not only the ones Discord sent. One it no longer lists was deleted.
    set(&mut engine, "custom-profile", "mirror", json!("https://example.com/profiles.json"));
    let fetches = host.fetches();
    let (plugin, request, asked) = fetches.last().expect("a new address is read at once").clone();
    assert!(asked.contains("https://example.com/profiles.json"));
    // Made before message 48 came in: 48 is newer than the copy, so it stays
    let mirror = json!({
        "version": 1, "channel": "1575191153672986694", "newest": "45",
        "profiles": [
            { "author": "9", "message": "44", "content": r#"ecp1 {"username":"mirrored","avatar":"att:a.png"}"#, "attachments": [{ "filename": "a.png", "url": "https://cdn.discordapp.com/attachments/1/2/a.png" }] },
            { "author": "8", "message": "40", "content": r#"ecp1 {"username":"older"}"# }
        ]
    });
    engine.fetched(&plugin, request, 200, &mirror.to_string(), "");
    let overrides = host.overrides();
    let (_, mirrored) = overrides.iter().find(|(user, _)| user == "9").expect("a profile only the mirror had shows");
    let mirrored: Value = serde_json::from_str(mirrored).unwrap();
    assert_eq!(mirrored["username"], "mirrored");
    assert!(mirrored["avatar"].as_str().unwrap().starts_with("ecec"), "its uploaded picture, through its stand-in");
    let (_, kept) = overrides.iter().find(|(user, _)| user == "8").unwrap();
    assert!(kept.contains("44444"), "a newer message than the mirror's stays");
    let mirror =
        json!({ "version": 1, "channel": "1575191153672986694", "newest": "60", "profiles": [{ "author": "8", "message": "48", "content": electron }] });
    set(&mut engine, "custom-profile", "mirror", json!("https://example.com/again.json"));
    let (plugin, request, _) = host.fetches().last().unwrap().clone();
    engine.fetched(&plugin, request, 200, &mirror.to_string(), "");
    assert!(host.overrides().iter().all(|(user, _)| user != "9"), "gone from the mirror, deleted");
    let (plugin, request, _) = {
        set(&mut engine, "custom-profile", "mirror", json!("https://example.com/broken.json"));
        host.fetches().last().unwrap().clone()
    };
    engine.fetched(&plugin, request, 404, "nope", "");
    assert!(host.overrides().iter().any(|(user, _)| user == "8"), "a mirror that can't be read changes nothing");

    // Reset: nothing left of yours
    for key in [
        "globalName",
        "accentColor",
        "accentColor2",
        "staff",
        "nitroLevel",
        "bio",
        "boostLevel",
        "oldName",
        "gift",
        "tier_account_age",
        "decorationAsset",
        "nameplate",
        "nameFont",
    ] {
        let value = if key == "staff" {
            json!(false)
        } else if ["nitroLevel", "boostLevel", "tier_account_age", "nameFont"].contains(&key) {
            json!(-1)
        } else {
            json!("")
        };
        set(&mut engine, "custom-profile", key, value);
    }
    assert!(host.overrides().iter().all(|(user, _)| user != "@me"), "{:?}", host.overrides());
    assert!(host.logs().iter().all(|line| line.level != Level::Error), "{:?}", host.logs());
}

#[test]
fn message_history_waits_for_the_matching_delivery_before_committing() {
    let (mut engine, host) = engine_with("message-logger");
    host.enable_deleted_marks();
    host.defer_local_messages();
    let action = |engine: &mut Engine, action: &str| {
        engine.action_data("message-logger", "messageHistory", &json!({"action":action,"id":"90","channelId":"100"}).to_string())
    };
    let acknowledge =
        |engine: &mut Engine, ticket: &str| engine.action_data("message-logger", "messageHistory", &json!({"action":"delivered","ticket":ticket}).to_string());
    gateway(&mut engine, "MESSAGE_CREATE", message("90", "2", "retained"));
    gateway(&mut engine, "MESSAGE_DELETE", json!({"id":"90","channel_id":"100"}));
    let before = host.stored("message-logger", Area::Data).unwrap();
    action(&mut engine, "toggle");
    assert_eq!(host.deleted_marks(), ["90"]);
    acknowledge(&mut engine, "1");
    assert!(host.deleted_marks().is_empty());
    action(&mut engine, "remove");
    action(&mut engine, "remove");
    assert_eq!(host.local_message_changes().len(), 2);
    acknowledge(&mut engine, "1");
    acknowledge(&mut engine, "unknown");
    assert_eq!(host.stored("message-logger", Area::Data).unwrap(), before);
    assert!(action(&mut engine, "menu").is_some());
    acknowledge(&mut engine, "2");
    assert!(action(&mut engine, "menu").is_none());
    let saved: Value = serde_json::from_str(&host.stored("message-logger", Area::Data).unwrap()).unwrap();
    assert_eq!(saved["deleted"], json!([]));
    acknowledge(&mut engine, "2");
    assert_eq!(host.local_message_changes().len(), 2);
}

#[test]
fn a_late_history_acknowledgement_cannot_erase_a_newer_message() {
    let (mut engine, host) = engine_with("message-logger");
    host.defer_local_messages();
    gateway(&mut engine, "MESSAGE_CREATE", message("91", "2", "old"));
    gateway(&mut engine, "MESSAGE_DELETE", json!({"id":"91","channel_id":"100"}));
    engine.action_data("message-logger", "messageHistory", r#"{"action":"remove","id":"91","channelId":"100"}"#);
    gateway(&mut engine, "MESSAGE_CREATE", message("91", "2", "new"));
    let before = host.stored("message-logger", Area::Data).unwrap();
    engine.action_data("message-logger", "messageHistory", r#"{"action":"delivered","ticket":"1"}"#);
    assert_eq!(host.stored("message-logger", Area::Data).unwrap(), before);
}

#[test]
fn failed_history_removal_can_be_retried_after_disk_recovery() {
    let (mut engine, host) = engine_with("message-logger");
    host.enable_deleted_marks();
    gateway(&mut engine, "MESSAGE_CREATE", message("92", "2", "test"));
    gateway(&mut engine, "MESSAGE_DELETE", json!({"id":"92","channel_id":"100"}));
    let before = host.stored("message-logger", Area::Data).unwrap();
    let action = r#"{"action":"remove","id":"92","channelId":"100"}"#;
    host.fail_writes(true);
    engine.action_data("message-logger", "messageHistory", action);
    assert_eq!(host.stored("message-logger", Area::Data).unwrap(), before);
    assert_eq!(host.deleted_marks(), ["92"]);
    assert!(host.toasts().iter().any(|(_, text)| text.contains("could not be erased")));
    host.fail_writes(false);
    engine.action_data("message-logger", "messageHistory", action);
    assert!(host.deleted_marks().is_empty());
    assert_eq!(host.stored("message-logger", Area::Data).as_deref(), Some(r#"{"deleted":[]}"#));
}
