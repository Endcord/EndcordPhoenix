//! The built-in plugins, run in the real engine against the stand-in client with the payloads Discord sends.

use std::sync::Arc;

use endcord_common::BUILTIN;
use endcord_runtime::{Area, Engine, Level, Options, Outcome, StandIn};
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

#[test]
fn the_catalog_has_eight_plugins_and_five_popular() {
    assert_eq!(BUILTIN.len(), 8);
    let mut engine = Engine::new(StandIn::new(), Options::default()).unwrap();
    let mut popular = 0;
    for builtin in BUILTIN {
        let info = engine.load(builtin.id, builtin.source).unwrap_or_else(|error| panic!("{}: {error}", builtin.id));
        assert!(!info.category.is_empty(), "{} has a category", builtin.id);
        popular += usize::from(info.tags.iter().any(|tag| tag == "popular"));
    }
    assert_eq!(popular, 5, "Endcord's popular ones that Phoenix can run");
}

/// Every built-in's options show in its settings on Discord's Plugins page: a switch for an on/off option, a button
/// per choice (exactly one picked) for a pick-one option, and a line naming its file for a number or text option. A control
/// flipped there writes a value the engine accepts.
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
        catalog.insert(builtin.id.into(), PluginMeta { name: info.name, description: info.description, tags: info.tags, settings: info.settings });
        tab::set_plugin(&paths, builtin.id, true).unwrap();
    }
    let (mut flags, mut choices, mut files) = (0, 0, 0);
    let mut actions = Vec::new();
    for (id, meta) in &catalog {
        let view = View { settings: Some(id.clone()), ..View::default() };
        let built = page::build(&paths, "plugins", &catalog, "0.0.0", &view);
        let switches = built.switches();
        let picks = built.choices();
        let lines: Vec<&str> = built.notes().collect();
        for (key, setting) in meta.settings.as_object().into_iter().flatten() {
            let mine = |action: &Action| matches!(action, Action::Flag { plugin, key: k } | Action::Choice { plugin, key: k, .. } if plugin == id && k == key);
            let rows: Vec<_> = switches.iter().filter(|(action, ..)| mine(action)).collect();
            let buttons: Vec<_> = picks.iter().filter(|(action, ..)| mine(action)).collect();
            match setting["type"].as_str() {
                Some("boolean") => {
                    assert_eq!((rows.len(), buttons.len()), (1, 0), "{id}.{key} has one switch");
                    flags += 1;
                }
                Some("select") => {
                    assert!(rows.is_empty() && buttons.len() >= 2, "{id}.{key} has a button per choice");
                    assert_eq!(buttons.iter().filter(|(.., picked)| *picked).count(), 1, "{id}.{key} has one choice picked");
                    choices += buttons.len();
                }
                _ => {
                    assert!(rows.is_empty() && buttons.is_empty(), "{id}.{key} is not a switch");
                    let file = format!(r"settings\{id}.json");
                    assert!(lines.iter().any(|line| line.contains(&file)), "{id}.{key} names its file");
                    files += 1;
                }
            }
        }
        actions.extend(switches.iter().map(|(action, ..)| (*action).clone()).filter(|action| matches!(action, Action::Flag { .. })));
        actions.extend(picks.iter().map(|(action, ..)| (*action).clone()));
    }
    let kinds =
        |kind: &str| catalog.values().flat_map(|meta| meta.settings.as_object().into_iter().flatten()).filter(|(_, setting)| setting["type"] == kind).count();
    assert_eq!(flags, kinds("boolean"), "every on/off option of the built-ins");
    assert!(choices >= 2 * kinds("select"), "pick-one options with two choices or more: {choices}");
    assert_eq!(files, kinds("number") + kinds("string"), "every number and text option");
    assert!(flags > 0 && choices > 0);

    // Flip every switch the way Discord would, then hand the files to the engine as the loader does.
    let mut view = View::default();
    for action in &actions {
        page::act(&paths, action, true, &mut view).unwrap();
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
    assert_eq!(kept["content"], "hello there\n-# (deleted)");
    assert_eq!(kept["author"]["id"], "2", "the whole message goes back, not just the text");

    let log: Value = serde_json::from_str(&host.stored("message-logger", Area::Data).unwrap()).unwrap();
    assert_eq!(log["deleted"][0]["content"], "hello there");
    assert_eq!(log["deleted"][0]["author"]["username"], "user2");

    set(&mut engine, "message-logger", "deleteStyle", json!("strike"));
    gateway(&mut engine, "MESSAGE_CREATE", message("11", "2", "two\n\nlines"));
    let (_, crossed) = json_of(gateway(&mut engine, "MESSAGE_DELETE", json!({ "id": "11", "channel_id": "100" })));
    assert_eq!(crossed["content"], "~~two~~\n\n~~lines~~\n-# (deleted)");
    gateway(&mut engine, "MESSAGE_CREATE", message("12", "2", "```\ncode\n```"));
    let (_, code) = json_of(gateway(&mut engine, "MESSAGE_DELETE", json!({ "id": "12", "channel_id": "100" })));
    assert_eq!(code["content"], "```\ncode\n```\n-# (deleted)", "a code block isn't crossed out");
}

#[test]
fn message_logger_leaves_what_it_is_told_to_alone() {
    let (mut engine, host) = engine_with("message-logger");
    host.sign_in(r#"{"id":"1","username":"me"}"#);
    let delete = |id: &str| json!({ "id": id, "channel_id": "100" });
    assert_eq!(gateway(&mut engine, "MESSAGE_DELETE", delete("never-seen")), Outcome::Pass);

    gateway(&mut engine, "MESSAGE_CREATE", message("11", "1", "mine"));
    assert!(matches!(gateway(&mut engine, "MESSAGE_DELETE", delete("11")), Outcome::Retype { .. }), "your own are kept unless ignored");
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

    gateway(&mut engine, "MESSAGE_CREATE", message("21", "1", "my typo"));
    assert_eq!(gateway(&mut engine, "MESSAGE_UPDATE", message("21", "1", "my fix")), Outcome::Pass, "your own edits are never marked");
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
