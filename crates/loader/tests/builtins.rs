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
fn the_catalog_has_fifty_plugins_and_fourteen_popular() {
    assert_eq!(BUILTIN.len(), 50);
    let mut engine = Engine::new(StandIn::new(), Options::default()).unwrap();
    let mut popular = 0;
    for builtin in BUILTIN {
        let info = engine.load(builtin.id, builtin.source).unwrap_or_else(|error| panic!("{}: {error}", builtin.id));
        assert!(!info.category.is_empty(), "{} has a category", builtin.id);
        popular += usize::from(info.tags.iter().any(|tag| tag == "popular"));
    }
    assert_eq!(popular, 14);
}

/// Every built-in's options show in its settings on Discord's Plugins page: a switch for an on/off option, one switch
/// per choice (exactly one on) for a pick-one option, and a line naming its file for a number or text option. A switch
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
        let lines: Vec<&str> = built.notes().collect();
        for (key, setting) in meta.settings.as_object().into_iter().flatten() {
            let mine = |action: &Action| matches!(action, Action::Flag { plugin, key: k } | Action::Choice { plugin, key: k, .. } if plugin == id && k == key);
            let rows: Vec<_> = switches.iter().filter(|(action, ..)| mine(action)).collect();
            match setting["type"].as_str() {
                Some("boolean") => {
                    assert_eq!(rows.len(), 1, "{id}.{key} has one switch");
                    flags += 1;
                }
                Some("select") => {
                    assert!(rows.len() >= 2, "{id}.{key} has a switch per choice");
                    assert_eq!(rows.iter().filter(|(.., on)| *on).count(), 1, "{id}.{key} has one choice picked");
                    choices += rows.len();
                }
                _ => {
                    assert!(rows.is_empty(), "{id}.{key} is not a switch");
                    let file = format!(r"settings\{id}.json");
                    assert!(lines.iter().any(|line| line.contains(&file)), "{id}.{key} names its file");
                    files += 1;
                }
            }
        }
        actions.extend(switches.iter().map(|(action, ..)| (*action).clone()).filter(|action| matches!(action, Action::Flag { .. } | Action::Choice { .. })));
    }
    assert_eq!(flags, 99, "every on/off option of the built-ins");
    assert!(choices >= 18, "nine pick-one options with two choices or more: {choices}");
    assert_eq!(files, 50, "43 number and 7 text options");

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
    assert_eq!(kept["content"], "hello there\n-# 🗑️ deleted");
    assert_eq!(kept["author"]["id"], "2", "the whole message goes back, not just the text");

    let log: Value = serde_json::from_str(&host.stored("message-logger", Area::Data).unwrap()).unwrap();
    assert_eq!(log["deleted"][0]["content"], "hello there");
    assert_eq!(log["deleted"][0]["author"]["username"], "user2");
}

#[test]
fn message_logger_leaves_unknown_own_and_bot_messages_alone() {
    let (mut engine, host) = engine_with("message-logger");
    host.sign_in(r#"{"id":"1","username":"me"}"#);
    let delete = |id: &str| json!({ "id": id, "channel_id": "100" });
    assert_eq!(gateway(&mut engine, "MESSAGE_DELETE", delete("never-seen")), Outcome::Pass);
    gateway(&mut engine, "MESSAGE_CREATE", message("11", "1", "mine"));
    assert_eq!(gateway(&mut engine, "MESSAGE_DELETE", delete("11")), Outcome::Pass);
    let mut bot = message("12", "3", "beep");
    bot["author"]["bot"] = json!(true);
    gateway(&mut engine, "MESSAGE_CREATE", bot);
    assert_eq!(gateway(&mut engine, "MESSAGE_DELETE", delete("12")), Outcome::Pass);
    set(&mut engine, "message-logger", "keepDeleted", json!(false));
    gateway(&mut engine, "MESSAGE_CREATE", message("13", "2", "x"));
    assert_eq!(gateway(&mut engine, "MESSAGE_DELETE", delete("13")), Outcome::Pass);
}

#[test]
fn message_logger_shows_earlier_versions_of_edits() {
    let (mut engine, _) = engine_with("message-logger");
    gateway(&mut engine, "MESSAGE_CREATE", message("20", "2", "first"));
    let (_, edited) = json_of(gateway(&mut engine, "MESSAGE_UPDATE", message("20", "2", "second")));
    assert_eq!(edited["content"], "second\n-# ✏️ was: first");
    let (_, again) = json_of(gateway(&mut engine, "MESSAGE_UPDATE", message("20", "2", "third")));
    assert_eq!(again["content"], "third\n-# ✏️ was: first\n-# ✏️ was: second", "the cache holds the real text, not our notes");
    assert_eq!(gateway(&mut engine, "MESSAGE_UPDATE", message("20", "2", "third")), Outcome::Pass, "an embed-only update changes nothing");
    let (_, deleted) = json_of(gateway(&mut engine, "MESSAGE_DELETE", json!({ "id": "20", "channel_id": "100" })));
    assert_eq!(deleted["content"], "third\n-# ✏️ was: first\n-# ✏️ was: second\n-# 🗑️ deleted");
}

#[test]
fn message_logger_keeps_what_it_knows_from_a_bulk_delete() {
    let (mut engine, _) = engine_with("message-logger");
    gateway(&mut engine, "MESSAGE_CREATE", message("30", "2", "a"));
    let (_, rest) = json_of(gateway(&mut engine, "MESSAGE_DELETE_BULK", json!({ "ids": ["30", "31"], "channel_id": "100" })));
    assert_eq!(rest["ids"], json!(["31"]));
    gateway(&mut engine, "MESSAGE_CREATE", message("32", "2", "b"));
    assert_eq!(gateway(&mut engine, "MESSAGE_DELETE_BULK", json!({ "ids": ["32"], "channel_id": "100" })), Outcome::Drop);
}

#[test]
fn hide_typing_hides_where_asked() {
    let (mut engine, _) = engine_with("hide-typing");
    let in_server = json!({ "channel_id": "1", "guild_id": "2", "user_id": "3", "timestamp": 1 });
    let in_dm = json!({ "channel_id": "1", "user_id": "3", "timestamp": 1 });
    assert_eq!(gateway(&mut engine, "TYPING_START", in_server.clone()), Outcome::Drop);
    assert_eq!(gateway(&mut engine, "TYPING_START", in_dm.clone()), Outcome::Drop);
    set(&mut engine, "hide-typing", "where", json!("servers"));
    assert_eq!(gateway(&mut engine, "TYPING_START", in_server.clone()), Outcome::Drop);
    assert_eq!(gateway(&mut engine, "TYPING_START", in_dm.clone()), Outcome::Pass);
    set(&mut engine, "hide-typing", "where", json!("dms"));
    assert_eq!(gateway(&mut engine, "TYPING_START", in_server), Outcome::Pass);
    assert_eq!(gateway(&mut engine, "TYPING_START", in_dm), Outcome::Drop);
}

#[test]
fn keyword_filter_folds_or_removes_matches() {
    let (mut engine, host) = engine_with("keyword-filter");
    host.sign_in(r#"{"id":"1","username":"me"}"#);
    assert_eq!(gateway(&mut engine, "MESSAGE_CREATE", message("1", "2", "spoiler ahead")), Outcome::Pass, "no words, no filter");
    set(&mut engine, "keyword-filter", "words", json!("Spoiler, leak"));
    let (_, folded) = json_of(gateway(&mut engine, "MESSAGE_CREATE", message("1", "2", "big SPOILER ahead")));
    assert_eq!(folded["content"], "-# 🙈 hidden by Keyword Filter");
    assert_eq!(gateway(&mut engine, "MESSAGE_CREATE", message("2", "2", "spoilers are words too")), Outcome::Pass, "whole words only");
    assert_eq!(gateway(&mut engine, "MESSAGE_CREATE", message("3", "1", "my own spoiler")), Outcome::Pass, "your own messages stay");
    set(&mut engine, "keyword-filter", "action", json!("remove"));
    assert_eq!(gateway(&mut engine, "MESSAGE_CREATE", message("4", "2", "a leak!")), Outcome::Drop);
    let (event, gone) = json_of(gateway(&mut engine, "MESSAGE_UPDATE", message("5", "2", "edited into a leak")));
    assert_eq!(event, "MESSAGE_DELETE");
    assert_eq!(gone, json!({ "id": "5", "channel_id": "100", "guild_id": "200" }));
}

#[test]
fn keyword_filter_takes_patterns_and_survives_a_bad_one() {
    let (mut engine, host) = engine_with("keyword-filter");
    set(&mut engine, "keyword-filter", "match", json!("regex"));
    set(&mut engine, "keyword-filter", "words", json!(r"discord\.gg/\w+"));
    assert!(matches!(gateway(&mut engine, "MESSAGE_CREATE", message("1", "2", "join discord.gg/abc")), Outcome::Replace(_)));
    set(&mut engine, "keyword-filter", "words", json!("(unclosed"));
    assert_eq!(gateway(&mut engine, "MESSAGE_CREATE", message("2", "2", "(unclosed")), Outcome::Pass);
    assert!(host.logs().iter().any(|line| line.message.contains("isn't a valid pattern")));
    set(&mut engine, "keyword-filter", "match", json!("anywhere"));
    set(&mut engine, "keyword-filter", "words", json!("oil"));
    assert!(matches!(gateway(&mut engine, "MESSAGE_CREATE", message("3", "2", "spoiled")), Outcome::Replace(_)));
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

#[test]
fn zero_width_cleaner_removes_invisible_characters() {
    let (mut engine, _host) = engine_with("zero-width-cleaner");
    let (_, out) = json_of(gateway(&mut engine, "MESSAGE_CREATE", message("1", "2", "he\u{200b}llo  wor\u{200b}ld")));
    assert_eq!(out["content"], "hello world");
    assert_eq!(gateway(&mut engine, "MESSAGE_CREATE", message("2", "2", "clean text")), Outcome::Pass);
    set(&mut engine, "zero-width-cleaner", "collapse", json!(false));
    let (_, spaced) = json_of(gateway(&mut engine, "MESSAGE_CREATE", message("3", "2", "a\u{200b}  b")));
    assert_eq!(spaced["content"], "a  b", "without collapsing, only the invisible character goes");
}

#[test]
fn attachment_hider_hides_the_kinds_you_pick() {
    let (mut engine, _host) = engine_with("attachment-hider");
    let mut payload = message("1", "2", "");
    payload["attachments"] = json!([
        { "id": "a", "filename": "cat.png", "content_type": "image/png" },
        { "id": "b", "filename": "notes.pdf", "content_type": "application/pdf" }
    ]);
    assert_eq!(gateway(&mut engine, "MESSAGE_CREATE", payload.clone()), Outcome::Pass, "nothing is hidden by default");
    set(&mut engine, "attachment-hider", "images", json!(true));
    let (_, out) = json_of(gateway(&mut engine, "MESSAGE_CREATE", payload));
    assert_eq!(out["attachments"], json!([{ "id": "b", "filename": "notes.pdf", "content_type": "application/pdf" }]));
    assert_eq!(out["content"], "-# 📎 attachment hidden");
}

#[test]
fn ghost_ping_reports_a_mention_that_disappears() {
    let (mut engine, host) = engine_with("ghost-ping");
    host.sign_in(r#"{"id":"1","username":"me"}"#);
    let mut ping = message("50", "2", "hey <@1>");
    ping["mentions"] = json!([{ "id": "1", "username": "me" }]);
    gateway(&mut engine, "MESSAGE_CREATE", ping);
    assert!(host.toasts().is_empty(), "a mention that stays put is not a ghost ping");
    gateway(&mut engine, "MESSAGE_DELETE", json!({ "id": "50", "channel_id": "100" }));
    let toasts = host.toasts();
    assert_eq!(toasts.len(), 1);
    assert!(toasts[0].1.contains("Ghost ping deleted"), "{}", toasts[0].1);
    let stored: Value = serde_json::from_str(&host.stored("ghost-ping", Area::Data).unwrap()).unwrap();
    assert_eq!(stored["ghosts"][0]["content"], "hey <@1>");
}
