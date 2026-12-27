use std::sync::Arc;

use endcord_runtime::{Engine, Level, Options, Outcome, StandIn};
use serde_json::{Value, json};

fn event(engine: &mut Engine, kind: &str, data: Value) {
    assert_eq!(engine.gateway(kind, &data.to_string()), Outcome::Pass);
}

fn with(id: &str, source: &str) -> (Engine, Arc<StandIn>) {
    let host = StandIn::new();
    host.sign_in(r#"{"id":"1","username":"me"}"#);
    let mut engine = Engine::new(host.clone(), Options::default()).unwrap();
    engine.load(id, source).unwrap();
    engine.start(id).unwrap();
    (engine, host)
}

macro_rules! plugin {
    ($id:literal) => {
        with($id, include_str!(concat!("../../../plugins/", $id, ".js")))
    };
}

fn ready(engine: &mut Engine) {
    event(
        engine,
        "READY",
        json!({
            "user":{"id":"1","username":"me"},
            "guilds":[
                {"id":"200","name":"Work","channels":[{"id":"7","type":0,"name":"general","parent_id":"6","rate_limit_per_user":10},{"id":"6","type":4,"name":"Chats"},{"id":"8","type":13,"name":"Stage"},{"id":"9","type":2,"name":"Lounge"}],
                 "roles":[{"id":"70","name":"Builder","position":2},{"id":"71","name":"Member","position":1}],
                 "presences":[{"user":{"id":"1"},"status":"online"},{"user":{"id":"11"},"status":"idle"}],
                 "voice_states":[{"user_id":"1","channel_id":"8","suppress":false,"self_mute":true},{"user_id":"11","channel_id":"8","suppress":true}]},
                {"id":"201","name":"Other","channels":[{"id":"16","type":4,"name":"Elsewhere"},{"id":"17","type":0,"name":"other","rate_limit_per_user":30}],
                 "roles":[{"id":"90","name":"Other role","position":99}],"presences":[{"user":{"id":"11"},"status":"dnd"}]}
            ],
            "private_channels":[{"id":"12","type":1},{"id":"13","type":3,"name":"Group"}],
            "relationships":[{"id":"11","type":1,"user":{"id":"11","username":"Alice","global_name":"Ace"}},{"id":"15","type":2,"user":{"id":"15","username":"Alice blocked"}}]
        }),
    );
}

fn command(engine: &mut Engine, host: &StandIn, channel: &str, text: &str) -> String {
    let previous = host.toasts().len();
    assert_eq!(engine.command_text(text, &json!({"channelId":channel}).to_string()).as_deref(), Some(""), "{text}");
    assert_eq!(host.toasts().len(), previous + 1);
    assert!(host.api_calls().is_empty());
    assert!(host.fetches().is_empty());
    assert!(host.copied().is_empty());
    assert!(host.logs().iter().all(|line| line.level != Level::Error), "{:?}", host.logs());
    host.toasts().last().unwrap().1.clone()
}

#[test]
fn categories_scope_and_update() {
    let (mut engine, host) = plugin!("category-directory");
    ready(&mut engine);
    let result = command(&mut engine, &host, "7", "/categories");
    assert!(result.contains("Chats: 1 observed channels") && !result.contains("Elsewhere"));
    event(&mut engine, "CHANNEL_UPDATE", json!({"id":"7","guild_id":"200","parent_id":null}));
    assert!(command(&mut engine, &host, "7", "/categories").contains("Chats: 0 observed channels"));
    assert!(command(&mut engine, &host, "7", "/categories 2").contains("Choose a page"));
}

#[test]
fn inventory_counts_only_this_server() {
    let (mut engine, host) = plugin!("server-inventory");
    ready(&mut engine);
    let result = command(&mut engine, &host, "7", "/serverinventory");
    assert!(result.contains("Total: 4") && result.contains("Stage: 1"));
    event(&mut engine, "CHANNEL_CREATE", json!({"id":"27","guild_id":"200","type":15,"name":"Forum"}));
    assert!(command(&mut engine, &host, "7", "/serverinventory").contains("Forum: 1"));
    assert!(command(&mut engine, &host, "12", "/serverinventory").contains("observed server channel"));
}

#[test]
fn friend_search_excludes_blocked_relationships() {
    let (mut engine, host) = plugin!("friend-finder");
    ready(&mut engine);
    let result = command(&mut engine, &host, "7", "/findfriend Alice");
    assert!(result.contains("Ace (11)") && !result.contains("15"));
    event(&mut engine, "RELATIONSHIP_REMOVE", json!({"id":"11"}));
    assert!(command(&mut engine, &host, "7", "/findfriend Ace").contains("No matches"));
}

#[test]
fn role_positions_sorted_and_scoped() {
    let (mut engine, host) = plugin!("role-hierarchy");
    ready(&mut engine);
    let result = command(&mut engine, &host, "7", "/rolehierarchy");
    assert!(result.contains("2: Builder (70)\n1: Member (71)") && !result.contains("Other role"));
    event(&mut engine, "GUILD_ROLE_UPDATE", json!({"guild_id":"200","role":{"id":"71","position":3}}));
    assert!(command(&mut engine, &host, "7", "/rolehierarchy").contains("3: Member (71)\n2: Builder (70)"));
}

#[test]
fn own_voice_uses_unknown_for_missing_flags() {
    let (mut engine, host) = plugin!("my-voice-status");
    ready(&mut engine);
    let result = command(&mut engine, &host, "7", "/myvoicestatus");
    assert!(result.contains("Stage") && result.contains("Self mute: yes") && result.contains("Camera: unknown"));
    event(&mut engine, "VOICE_STATE_UPDATE", json!({"guild_id":"200","user_id":"1","channel_id":null}));
    assert!(command(&mut engine, &host, "7", "/myvoicestatus").contains("has not been observed"));
}

#[test]
fn stages_distinguish_suppression_and_unknown() {
    let (mut engine, host) = plugin!("stage-overview");
    ready(&mut engine);
    event(&mut engine, "VOICE_STATE_UPDATE", json!({"guild_id":"200","user_id":"20","channel_id":"8"}));
    let result = command(&mut engine, &host, "7", "/stageoverview");
    assert!(result.contains("Stage: 1 speakers, 1 listeners, 1 unknown"));
    event(&mut engine, "VOICE_STATE_UPDATE", json!({"guild_id":"200","user_id":"11","channel_id":null}));
    assert!(command(&mut engine, &host, "7", "/stageoverview").contains("1 speakers, 0 listeners, 1 unknown"));
}

#[test]
fn presence_counts_are_scoped_and_follow_updates() {
    let (mut engine, host) = plugin!("presence-breakdown");
    ready(&mut engine);
    let result = command(&mut engine, &host, "7", "/presencebreakdown");
    assert!(result.contains("online: 1") && result.contains("idle: 1") && result.contains("dnd: 0"));
    event(&mut engine, "PRESENCE_UPDATE", json!({"guild_id":"200","user":{"id":"11"},"status":"dnd"}));
    let result = command(&mut engine, &host, "7", "/presencebreakdown");
    assert!(result.contains("idle: 0") && result.contains("dnd: 1"));
}

#[test]
fn dm_directory_lists_private_channels_only() {
    let (mut engine, host) = plugin!("dm-directory");
    ready(&mut engine);
    let result = command(&mut engine, &host, "7", "/dmdirectory");
    assert!(result.contains("DM: 12") && result.contains("Group DM Group: 13") && !result.contains("general"));
    event(&mut engine, "CHANNEL_DELETE", json!({"id":"12","type":1}));
    assert!(!command(&mut engine, &host, "7", "/dmdirectory").contains("DM: 12"));
}

#[test]
fn state_health_reports_ready_and_counts() {
    let (mut engine, host) = plugin!("state-health");
    assert!(command(&mut engine, &host, "7", "/statehealth").contains("Waiting for READY"));
    ready(&mut engine);
    let result = command(&mut engine, &host, "7", "/statehealth");
    assert!(result.contains("READY received") && result.contains("guild: 2") && result.contains("channel: 8"));
}

#[test]
fn slowmode_directory_tracks_configuration() {
    let (mut engine, host) = plugin!("slowmode-directory");
    ready(&mut engine);
    let result = command(&mut engine, &host, "7", "/slowmodes");
    assert!(result.contains("general: 10s") && !result.contains("other:"));
    event(&mut engine, "CHANNEL_UPDATE", json!({"id":"7","guild_id":"200","rate_limit_per_user":0}));
    assert!(command(&mut engine, &host, "7", "/slowmodes").contains("No nonzero slowmodes"));
}
