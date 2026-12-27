use std::path::PathBuf;

use endcord_runtime::{Engine, Options, StandIn};
use serde_json::{Value, json};

#[test]
#[ignore = "requires the SDK example bundled with npm run build"]
fn loads_a_typescript_plugin_bundle() {
    let path = std::env::var_os("ENDCORD_SDK_PLUGIN").expect("set ENDCORD_SDK_PLUGIN to the bundled example");
    let source = std::fs::read_to_string(path).unwrap();
    let mut engine = Engine::new(StandIn::new(), Options::default()).unwrap();
    engine.load("id-time", &source).unwrap();
    engine.start("id-time").unwrap();
    assert_eq!(engine.command_text("/idtime 175928847299117063", r#"{"channelId":"9"}"#).as_deref(), Some("<t:1462015105:F>"));
    engine.stop("id-time").unwrap();
    assert!(engine.commands().is_empty());
}

#[test]
#[ignore = "requires the SDK examples bundled with npm run build"]
fn typed_plugin_counts_observed_channels_locally() {
    let path = PathBuf::from(std::env::var_os("ENDCORD_SDK_PLUGIN").expect("set ENDCORD_SDK_PLUGIN to the bundled id-time example"));
    let source = std::fs::read_to_string(path.with_file_name("channel-count.js")).unwrap();
    let host = StandIn::new();
    let mut engine = Engine::new(host.clone(), Options::default()).unwrap();
    let info = engine.load("channel-count", &source).unwrap();
    assert_eq!(info.api_version, 2);
    assert_eq!(info.ui["pages"][0]["id"], "count");
    engine.start("channel-count").unwrap();
    let where_json = r#"{"channelId":"100"}"#;
    assert_eq!(engine.command_text("/channelcount", where_json).as_deref(), Some(""));
    assert_eq!(host.toasts().last().unwrap().1, "No observed server found");

    let channels: Vec<Value> = (100..230).map(|id| json!({"id":id.to_string(), "type":0})).collect();
    let threads = json!([{"id":"230", "type":11}, {"id":"231", "type":12}]);
    engine.gateway("READY", &json!({"guilds":[{"id":"1", "channels":channels, "threads":threads}]}).to_string());
    assert_eq!(engine.command_text("/channelcount", where_json).as_deref(), Some(""));
    assert_eq!(host.toasts().last().unwrap().1, "130 observed channels");

    engine.set_setting("channel-count", "includeThreads", "true").unwrap();
    engine.gateway("CHANNEL_CREATE", r#"{"id":"232","guild_id":"1","type":0}"#);
    assert_eq!(engine.command_text("/channelcount 1", where_json).as_deref(), Some(""));
    assert_eq!(host.toasts().last().unwrap().1, "133 observed channels");

    engine.stop("channel-count").unwrap();
    assert_eq!(engine.command_text("/channelcount", where_json), None);
}
