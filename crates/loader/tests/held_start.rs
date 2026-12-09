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
