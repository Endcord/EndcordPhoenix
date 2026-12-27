use std::sync::Arc;

use endcord_runtime::{Engine, Level, Options, Outcome, StandIn};
use serde_json::{Value, json};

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

fn event(engine: &mut Engine, kind: &str, data: Value) {
    assert_eq!(engine.gateway(kind, &data.to_string()), Outcome::Pass);
}

fn ready(engine: &mut Engine) {
    event(
        engine,
        "READY",
        json!({
            "user":{"id":"1","username":"me"},
            "guilds":[
                {"id":"200","name":"Work","channels":[{"id":"7","name":"general","type":0},{"id":"8","name":"Lounge","type":2}],
                 "roles":[{"id":"70","name":"Builder","color":16711935,"position":2},{"id":"71","name":"Member","position":1}],
                 "members":[{"user":{"id":"1","username":"me"},"roles":["71","70","72"]},{"user":{"id":"9","username":"Alice","global_name":"Alice Example"},"nick":"Ace","roles":["71"]}]},
                {"id":"201","name":"Other","channels":[{"id":"10","name":"General","type":0}],"roles":[{"id":"90","name":"Builder"}],"members":[{"user":{"id":"11","username":"Alice"}}]}
            ],
            "private_channels":[{"id":"12","type":1}],
            "relationships":[{"id":"9","type":1,"user":{"id":"9","username":"Alice"}}]
        }),
    );
}

fn command(engine: &mut Engine, host: &StandIn, channel: &str, text: &str) -> String {
    let previous = host.toasts().len();
    assert_eq!(engine.command_text(text, &json!({"channelId":channel}).to_string()).as_deref(), Some(""), "handled locally: {text}");
    assert_eq!(host.toasts().len(), previous + 1);
    host.toasts().last().unwrap().1.clone()
}

fn menu(engine: &mut Engine, host: &StandIn, plugin: &str, channel: &str, message: &str) -> String {
    let key = host.menu_items().into_iter().find(|(owner, _, _)| owner == plugin).unwrap().1;
    engine.action_data(plugin, &key, &json!({"id":message,"channelId":channel}).to_string());
    host.toasts().last().unwrap().1.clone()
}

fn local(host: &StandIn) {
    assert!(host.logs().iter().all(|line| line.level != Level::Error), "{:?}", host.logs());
    assert!(host.api_calls().is_empty());
    assert!(host.fetches().is_empty());
}

#[test]
fn place_search_matches_names_and_pages_without_skipping_matches() {
    let (mut engine, host) = plugin!("place-finder");
    ready(&mut engine);
    assert!(command(&mut engine, &host, "7", "/findserver WORK").contains("Work (200)"));
    let result = command(&mut engine, &host, "7", "/findchannel general");
    assert!(result.contains("general (7) · Work") && result.contains("General (10) · Other"));
    for id in 100..109 {
        event(&mut engine, "CHANNEL_CREATE", json!({"id":id.to_string(),"guild_id":"200","name":"target","type":0}));
    }
    let first = command(&mut engine, &host, "7", "/findchannel target");
    assert_eq!(first.matches("target (").count(), 6);
    assert!(first.contains("--next"));
    let second = command(&mut engine, &host, "7", "/findchannel --next");
    assert_eq!(second.matches("target (").count(), 3);
    assert!(second.contains("target (106)") && second.contains("target (108)"));
    assert!(!second.contains("target (105)"));
    assert!(command(&mut engine, &host, "7", "/findchannel --next").contains("No more results"));
    local(&host);
}

#[test]
fn role_search_is_scoped_and_follows_updates() {
    let (mut engine, host) = plugin!("role-finder");
    ready(&mut engine);
    let result = command(&mut engine, &host, "7", "/findrole builder");
    assert!(result.contains("Builder (70) #ff00ff") && !result.contains("90"));
    event(&mut engine, "GUILD_ROLE_UPDATE", json!({"guild_id":"200","role":{"id":"70","name":"Architect"}}));
    assert!(command(&mut engine, &host, "7", "/findrole architect").contains("Architect (70)"));
    assert!(command(&mut engine, &host, "12", "/findrole builder").contains("observed server channel"));
    local(&host);
}

#[test]
fn member_finder_uses_guild_members_and_only_copies_on_explicit_command() {
    let (mut engine, host) = plugin!("member-finder");
    ready(&mut engine);
    let found = command(&mut engine, &host, "7", "/findmember Alice");
    assert!(found.contains("Ace (9)"));
    assert!(!found.contains("(11)"));
    assert!(command(&mut engine, &host, "7", "/findmember 9").contains("Ace (9)"));
    assert!(host.copied().is_empty());
    command(&mut engine, &host, "7", "/copymention 11");
    assert!(host.copied().is_empty());
    command(&mut engine, &host, "7", "/copymention 9");
    assert_eq!(host.copied(), ["<@9>"]);
    event(&mut engine, "GUILD_MEMBER_REMOVE", json!({"guild_id":"200","user":{"id":"9"}}));
    assert!(command(&mut engine, &host, "7", "/findmember 9").contains("hasn't been observed"));
    local(&host);
}

#[test]
fn my_roles_reports_observed_assignments_without_assuming_permissions() {
    let (mut engine, host) = plugin!("my-roles");
    ready(&mut engine);
    let roles = command(&mut engine, &host, "7", "/myroles");
    assert!(roles.contains("Builder (70)\nMember (71)\nUnknown role (72)"));
    event(&mut engine, "GUILD_MEMBER_UPDATE", json!({"guild_id":"200","user":{"id":"1"}, "roles":[]}));
    assert!(command(&mut engine, &host, "7", "/myroles").contains("No roles reported"));
    assert!(command(&mut engine, &host, "10", "/myroles").contains("haven't been observed"));
    local(&host);
}

#[test]
fn voice_overview_reports_observed_occupancy_and_leavers() {
    let (mut engine, host) = plugin!("voice-overview");
    ready(&mut engine);
    for id in ["1", "9"] {
        event(&mut engine, "VOICE_STATE_UPDATE", json!({"guild_id":"200","channel_id":"8","user_id":id}));
    }
    event(&mut engine, "VOICE_STATE_UPDATE", json!({"guild_id":"201","channel_id":"92","user_id":"11"}));
    assert!(command(&mut engine, &host, "7", "/voiceroster").contains("Lounge: 2 observed"));
    event(&mut engine, "VOICE_STATE_UPDATE", json!({"guild_id":"200","channel_id":null,"user_id":"9"}));
    assert!(command(&mut engine, &host, "7", "/voiceroster 8").contains("Lounge: 1 observed"));
    assert!(command(&mut engine, &host, "7", "/voiceroster 10").contains("hasn't been observed in this server"));
    event(&mut engine, "VOICE_STATE_UPDATE", json!({"guild_id":"200","channel_id":null,"user_id":"1"}));
    assert!(command(&mut engine, &host, "7", "/voiceroster 8").contains("Lounge: 0 observed"));
    local(&host);
}

#[test]
fn canonical_links_distinguish_servers_dms_and_unknown_channels() {
    let (mut engine, host) = plugin!("copy-message-link");
    ready(&mut engine);
    menu(&mut engine, &host, "copy-message-link", "7", "42");
    menu(&mut engine, &host, "copy-message-link", "12", "43");
    assert!(menu(&mut engine, &host, "copy-message-link", "99", "44").contains("until the channel has been observed"));
    assert_eq!(host.copied(), ["https://discord.com/channels/200/7/42", "https://discord.com/channels/@me/12/43"]);
    local(&host);
}

#[test]
fn snowflake_inspector_preserves_u64_precision_and_rejects_bad_ids() {
    let (mut engine, host) = plugin!("snowflake-inspector");
    let encoded = "Encoded creation time: 2016-04-30T11:18:25.796Z";
    assert_eq!(command(&mut engine, &host, "7", "/idinfo 175928847299117063"), encoded);
    assert_eq!(menu(&mut engine, &host, "snowflake-inspector", "7", "175928847299117063"), encoded);
    assert!(command(&mut engine, &host, "7", "/idinfo 18446744073709551616").contains("valid Discord"));
    local(&host);
}

#[test]
fn session_bookmarks_keep_stable_numbers_and_reset_on_ready() {
    let (mut engine, host) = plugin!("session-bookmarks");
    ready(&mut engine);
    assert!(menu(&mut engine, &host, "session-bookmarks", "7", "42").contains("#1"));
    assert!(menu(&mut engine, &host, "session-bookmarks", "12", "43").contains("#2"));
    assert!(command(&mut engine, &host, "7", "/bookmarks").contains("#2 · 12 · 43"));
    command(&mut engine, &host, "7", "/bookmarks copy 1");
    assert_eq!(host.copied(), ["https://discord.com/channels/200/7/42"]);
    command(&mut engine, &host, "7", "/bookmarks remove 1");
    assert!(!command(&mut engine, &host, "7", "/bookmarks").contains("#1 ·"));
    for id in 100..131 {
        menu(&mut engine, &host, "session-bookmarks", "7", &id.to_string());
    }
    assert!(menu(&mut engine, &host, "session-bookmarks", "7", "131").contains("limit reached"));
    ready(&mut engine);
    assert!(command(&mut engine, &host, "7", "/bookmarks").contains("No bookmarks yet"));
    local(&host);
}

#[test]
fn friend_status_requires_friend_relationship_and_dm_scope_presence() {
    let (mut engine, host) = plugin!("friend-status");
    ready(&mut engine);
    event(&mut engine, "PRESENCE_UPDATE", json!({"user":{"id":"9"},"guild_id":"200","status":"online"}));
    assert!(command(&mut engine, &host, "7", "/friendstatus 9").contains("hasn't been observed"));
    event(&mut engine, "PRESENCE_UPDATE", json!({"user":{"id":"9"},"status":"idle"}));
    assert!(command(&mut engine, &host, "7", "/friendstatus 9").contains("Alice Example: idle"));
    event(&mut engine, "RELATIONSHIP_REMOVE", json!({"id":"9","type":1}));
    assert!(command(&mut engine, &host, "7", "/friendstatus 9").contains("observed friend"));
    local(&host);
}
