use std::sync::Arc;

use endcord_common::BUILTIN;
use endcord_runtime::{Engine, Level, Options, Outcome, StandIn};
use serde_json::{Value, json};

fn with(id: &str) -> (Engine, Arc<StandIn>) {
    let host = StandIn::new();
    let mut engine = Engine::new(host.clone(), Options::default()).unwrap();
    let source = BUILTIN.iter().find(|plugin| plugin.id == id).unwrap().source;
    engine.load(id, source).unwrap();
    engine.start(id).unwrap();
    (engine, host)
}

fn send_command(engine: &mut Engine, text: &str) {
    assert_eq!(engine.command_text(text, r#"{"channelId":"7"}"#).as_deref(), Some(""), "handled locally");
}

fn event(engine: &mut Engine, kind: &str, data: Value) {
    assert_eq!(engine.gateway(kind, &data.to_string()), Outcome::Pass);
}

fn menu(engine: &mut Engine, host: &StandIn, plugin: &str, channel: &str, id: &str) -> String {
    let key = host.menu_items().into_iter().find(|(owner, _, _)| owner == plugin).unwrap().1;
    engine.action_data(plugin, &key, &json!({"id":id,"channelId":channel}).to_string());
    host.toasts().last().unwrap().1.clone()
}

fn no_errors_or_network(host: &StandIn) {
    assert!(host.logs().iter().all(|line| line.level != Level::Error));
    assert!(host.api_calls().is_empty());
    assert!(host.fetches().is_empty());
}

#[test]
fn unit_conversions_are_local_and_check_dimensions() {
    let (mut engine, host) = with("unit-converter");
    for (input, expected) in [
        ("/convert 1 mi to km", "1 mi = 1.609344 km"),
        ("/convert 1 m ft", "1 m = 3.2808399 ft"),
        ("/convert -40 C F", "-40 °C = -40 °F"),
        ("/convert 212 F C", "212 °F = 100 °C"),
        ("/convert 1lb", "1 lb = 0.45359237 kg"),
        ("/convert 100 kph mph", "100 km/h = 62.137119 mph"),
    ] {
        send_command(&mut engine, input);
        assert_eq!(host.toasts().last().unwrap().1, expected);
    }
    for input in ["/convert", "/convert 3 m g", "/convert 1 unknown", "/convert NaN cm"] {
        send_command(&mut engine, input);
        assert!(host.toasts().last().unwrap().1.starts_with("Write /convert"));
    }
    no_errors_or_network(&host);
}

#[test]
fn base64_is_copied_only_when_it_is_valid_utf8() {
    let (mut engine, host) = with("decode-base64");
    send_command(&mut engine, "/decodebase64 aMOpbGxvIPCfmIA=");
    send_command(&mut engine, "/decodebase64 aGk");
    for input in ["/decodebase64", "/decodebase64 a=Gk", "/decodebase64 aGk==", "/decodebase64 aGl=", "/decodebase64 /w==", "/decodebase64 AA=="] {
        send_command(&mut engine, input);
    }
    assert_eq!(host.copied(), ["héllo 😀", "hi"]);
    assert!(host.toasts().iter().all(|(_, text)| !text.contains("héllo") && !text.contains("aMOpbGxv")));
    no_errors_or_network(&host);
}

#[test]
fn word_count_keeps_only_recent_counts_and_follows_updates_and_deletes() {
    let (mut engine, host) = with("word-count");
    event(&mut engine, "MESSAGE_CREATE", json!({"channel_id":"7", "id":"42", "content":"hi  🌍\nbye"}));
    assert_eq!(menu(&mut engine, &host, "word-count", "7", "42"), "3 words, 9 characters");
    event(&mut engine, "MESSAGE_UPDATE", json!({"channel_id":"7", "id":"42", "content":"changed"}));
    event(&mut engine, "MESSAGE_UPDATE", json!({"channel_id":"7", "id":"42", "pinned":true}));
    assert_eq!(menu(&mut engine, &host, "word-count", "7", "42"), "1 word, 7 characters");
    assert!(menu(&mut engine, &host, "word-count", "8", "42").contains("hasn't been observed"));
    event(&mut engine, "MESSAGE_DELETE_BULK", json!({"channel_id":"7", "ids":["42"]}));
    assert!(menu(&mut engine, &host, "word-count", "7", "42").contains("hasn't been observed"));
    event(&mut engine, "MESSAGE_CREATE", json!({"channel_id":"7", "id":"42", "content":"again"}));
    for id in 100..1124 {
        event(&mut engine, "MESSAGE_CREATE", json!({"channel_id":"7", "id":id.to_string(), "content":"recent"}));
    }
    assert!(menu(&mut engine, &host, "word-count", "7", "42").contains("hasn't been observed"));
    event(&mut engine, "READY", json!({}));
    assert!(menu(&mut engine, &host, "word-count", "7", "1123").contains("hasn't been observed"));
    engine.stop("word-count").unwrap();
    assert!(host.menu_items().is_empty());
    no_errors_or_network(&host);
}

#[test]
fn server_info_uses_observed_metadata_and_skips_unknown_fields() {
    let (mut engine, host) = with("server-info");
    event(
        &mut engine,
        "READY",
        json!({"guilds":[{"id":"200", "name":"Server", "member_count":800, "premium_tier":0, "owner_id":"9", "channels":[{"id":"7", "type":0}]}], "private_channels":[{"id":"8", "type":1}]}),
    );
    assert_eq!(menu(&mut engine, &host, "server-info", "7", "42"), "Server\nID: 200\nOwner: 9\nReported members: 800\nBoost level: 0");
    assert_eq!(menu(&mut engine, &host, "server-info", "8", "43"), "This channel has no observed server.");
    assert_eq!(menu(&mut engine, &host, "server-info", "9", "44"), "Channel details haven't been observed yet.");
    event(&mut engine, "GUILD_UPDATE", json!({"id":"200", "verification_level":4, "afk_timeout":300}));
    assert!(menu(&mut engine, &host, "server-info", "7", "42").ends_with("Verification: Very high\nAFK timeout: 300s"));
    event(&mut engine, "READY", json!({}));
    assert!(menu(&mut engine, &host, "server-info", "7", "42").contains("haven't been observed"));
    no_errors_or_network(&host);
}
