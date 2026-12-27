//! A start after several that ended early keeps the plugins that are on from starting, and only those.

use std::sync::Arc;

use endcord::host::PhoenixHost;
use endcord::log::Log;
use endcord::plugins::Plugins;
use endcord_common::{Config, Paths};
use endcord_runtime::{EngineThread, Options};

fn turn(paths: &Paths, id: &str, on: bool) {
    let mut config = Config::load(paths);
    config.plugins.insert(id.into(), on);
    config.save(paths).unwrap();
}

#[test]
fn plugins_that_are_on_stay_off_and_one_turned_on_later_starts() {
    let root = std::env::temp_dir().join(format!("endcord-held-{}", std::process::id()));
    _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let paths = Paths::at(&root);
    let log = Arc::new(Log::open(&root.join("endcord.log")));
    let engine = EngineThread::spawn(Arc::new(PhoenixHost::new(paths.clone(), log.clone())), Options::default()).unwrap();
    turn(&paths, "bold-text", true);
    turn(&paths, "calculator", true);

    let mut folder = Plugins::new(paths.clone());
    folder.hold_enabled();
    folder.sync(&engine, &log);
    assert_eq!(folder.held(), ["bold-text", "calculator"]);
    assert!(folder.running().is_empty(), "nothing that was on started");

    turn(&paths, "clap-text", true);
    folder.sync(&engine, &log);
    assert_eq!(folder.running(), ["clap-text"], "one turned on during the start runs");

    turn(&paths, "bold-text", false);
    folder.sync(&engine, &log);
    turn(&paths, "bold-text", true);
    folder.sync(&engine, &log);
    assert_eq!(folder.running(), ["clap-text"], "a held plugin stays held until the next start");

    drop(engine);
    // The next start: a new engine and folder, nothing held
    let engine = EngineThread::spawn(Arc::new(PhoenixHost::new(paths.clone(), log.clone())), Options::default()).unwrap();
    let mut next = Plugins::new(paths.clone());
    next.sync(&engine, &log);
    assert_eq!(next.running(), ["bold-text", "calculator", "clap-text"], "the next start is normal");
    drop(engine);
    _ = std::fs::remove_dir_all(&root);
}

#[test]
fn only_plugins_that_are_on_load_while_discord_waits() {
    let root = std::env::temp_dir().join(format!("endcord-enabled-first-{}", std::process::id()));
    _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let paths = Paths::at(&root);
    let log = Arc::new(Log::open(&root.join("endcord.log")));
    let engine = EngineThread::spawn(Arc::new(PhoenixHost::new(paths.clone(), log.clone())), Options::default()).unwrap();
    turn(&paths, "calculator", true);

    let mut folder = Plugins::new(paths.clone());
    folder.sync_enabled(&engine, &log);
    let names: Vec<String> = folder.names().into_iter().map(|(id, _)| id).collect();
    assert_eq!(names, ["calculator"], "nothing else is loaded yet");
    assert_eq!(folder.running(), ["calculator"]);

    folder.sync(&engine, &log);
    assert_eq!(folder.names().len(), endcord_common::BUILTIN.len(), "the next pass loads the rest for the catalog");
    assert_eq!(folder.running(), ["calculator"]);
    drop(engine);
    _ = std::fs::remove_dir_all(&root);
}

#[test]
fn disabled_and_changed_third_party_code_is_never_loaded() {
    let root = std::env::temp_dir().join(format!("endcord-source-approval-{}", std::process::id()));
    _ = std::fs::remove_dir_all(&root);
    let paths = Paths::at(&root);
    std::fs::create_dir_all(paths.plugins()).unwrap();
    let plugin = paths.plugins().join("local.js");
    let source = r#"export default definePlugin({ name: 'Local', description: 'test', authors: [], permissions: ['gateway'], start() {} });"#;
    std::fs::write(&plugin, source).unwrap();
    let log = Arc::new(Log::open(&root.join("endcord.log")));
    let engine = EngineThread::spawn(Arc::new(PhoenixHost::new(paths.clone(), log.clone())), Options::default()).unwrap();
    let mut folder = Plugins::new(paths.clone());
    folder.sync(&engine, &log);
    assert!(!folder.names().iter().any(|(id, _)| id == "local"), "disabled source wasn't evaluated to list its metadata");
    turn(&paths, "local", true);
    folder.sync(&engine, &log);
    assert!(!folder.running().contains(&"local".to_owned()), "an old on/off setting is not source approval");
    let hash = endcord_common::sha256::hex(source.as_bytes());
    endcord_common::tab::set_plugin_source(&paths, "local", &hash, true).unwrap();
    folder.sync(&engine, &log);
    assert!(!folder.running().contains(&"local".to_owned()), "source approval alone does not grant capabilities");
    let permissions = folder.catalog()["local"].permissions.clone();
    assert_eq!(permissions, ["gateway"]);
    endcord_common::tab::set_plugin_permissions(&paths, "local", &hash, &permissions).unwrap();
    folder.sync(&engine, &log);
    assert!(folder.running().contains(&"local".to_owned()));
    std::fs::write(&plugin, "throw new Error('must never evaluate changed source');").unwrap();
    folder.sync(&engine, &log);
    assert!(!folder.names().iter().any(|(id, _)| id == "local"), "unapproved changed bytes were not loaded");
    assert!(!folder.running().contains(&"local".to_owned()), "the prior version is stopped");
    endcord_common::tab::set_plugin(&paths, "local", false).unwrap();
    folder.sync(&engine, &log);
    assert!(!folder.names().iter().any(|(id, _)| id == "local"));
    drop(engine);
    _ = std::fs::remove_dir_all(&root);
}
