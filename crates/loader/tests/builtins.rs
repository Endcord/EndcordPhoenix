//! The built-in plugins, run in the real engine against the stand-in client with the payloads Discord sends.

use std::sync::Arc;

use endcord_common::BUILTIN;
use endcord_runtime::{Area, Engine, Options, Outcome, StandIn};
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

fn request(engine: &mut Engine, method: &str, path: &str, body: Value) -> Outcome {
    engine.request(&json!({ "method": method, "path": path, "body": body }).to_string())
}

fn replaced(outcome: Outcome) -> Value {
    match outcome {
        Outcome::Replace(json) => serde_json::from_str(&json).unwrap(),
        other => panic!("expected the request to change, got {other:?}"),
    }
}

fn json_of(outcome: Outcome) -> (String, Value) {
    match outcome {
        Outcome::Replace(json) => (String::new(), serde_json::from_str(&json).unwrap()),
        Outcome::Retype { event, payload } => (event, serde_json::from_str(&payload).unwrap()),
        other => panic!("expected a change, got {other:?}"),
    }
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
fn silent_typing_drops_only_typing_requests() {
    let (mut engine, _host) = engine_with("silent-typing");
    assert_eq!(request(&mut engine, "POST", "/channels/100/typing", json!(null)), Outcome::Drop);
    assert_eq!(request(&mut engine, "POST", "/channels/100/messages", json!({ "content": "hi" })), Outcome::Pass);
}

#[test]
fn no_track_blocks_telemetry_and_leaves_the_rest() {
    let (mut engine, _host) = engine_with("no-track");
    assert_eq!(request(&mut engine, "POST", "/science", json!({ "events": [] })), Outcome::Drop);
    assert_eq!(request(&mut engine, "POST", "/track", json!({})), Outcome::Drop);
    assert_eq!(request(&mut engine, "POST", "/channels/100/messages", json!({ "content": "hi" })), Outcome::Pass);
}

#[test]
fn no_reply_mention_unsets_the_ping_only_on_replies() {
    let (mut engine, _host) = engine_with("no-reply-mention");
    let reply = json!({ "content": "ok", "message_reference": { "message_id": "9" }, "allowed_mentions": { "replied_user": true } });
    let out = replaced(request(&mut engine, "POST", "/channels/100/messages", reply));
    assert_eq!(out["body"]["allowed_mentions"]["replied_user"], false);
    // a plain message, and a reply that already doesn't ping, are left alone
    assert_eq!(request(&mut engine, "POST", "/channels/100/messages", json!({ "content": "hi" })), Outcome::Pass);
    let quiet = json!({ "content": "ok", "message_reference": { "message_id": "9" }, "allowed_mentions": { "replied_user": false } });
    assert_eq!(request(&mut engine, "POST", "/channels/100/messages", quiet), Outcome::Pass);
}

#[test]
fn clear_urls_strips_tracking_params_only() {
    let (mut engine, _host) = engine_with("clear-urls");
    let body = json!({ "content": "see https://example.com/p?id=7&utm_source=x&fbclid=abc#frag and https://ok.test/a" });
    let out = replaced(request(&mut engine, "POST", "/channels/100/messages", body));
    assert_eq!(out["body"]["content"], "see https://example.com/p?id=7#frag and https://ok.test/a");
    // nothing to strip means the request passes through untouched
    assert_eq!(request(&mut engine, "POST", "/channels/100/messages", json!({ "content": "https://example.com/p?id=7" })), Outcome::Pass);
}
