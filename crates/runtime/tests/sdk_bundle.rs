use endcord_runtime::{Engine, Options, StandIn};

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
