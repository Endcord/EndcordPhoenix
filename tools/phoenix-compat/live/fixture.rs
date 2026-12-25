// Compiled only in the temporary test checkout created by fixture.py.
fn spawn_fixture() {
    std::thread::spawn(|| {
        for _ in 0..300 {
            std::thread::sleep(std::time::Duration::from_millis(250));
            let Some(loader) = crate::running::loader() else { continue };
            let Ok(source) = std::fs::read_to_string(loader.paths.root.join("message-menu-fixture.json")) else { continue };
            let Ok(original) = serde_json::from_str::<serde_json::Value>(&source) else { break };
            if original["author"]["id"] != "0" || original["author"]["username"] != "Endcord Test" {
                break;
            }
            let data = original.to_string();
            let id = original["id"].clone();
            let channel = original["channel_id"].clone();
            loader.engine.post(move |engine| {
                engine.gateway("MESSAGE_CREATE", &data);
                let deleted = serde_json::json!({ "id": id, "channel_id": channel }).to_string();
                if let endcord_runtime::Outcome::Retype { payload, .. } = engine.gateway("MESSAGE_DELETE", &deleted) {
                    let queued = crate::local_messages::queue_event("MESSAGE_CREATE", &payload).is_some();
                    if let Some(loader) = crate::running::loader() {
                        loader.log.info(&format!("local fixture queued: {queued}"));
                    }
                }
            });
            break;
        }
    });
}
