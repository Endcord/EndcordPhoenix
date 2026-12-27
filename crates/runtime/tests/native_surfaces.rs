use endcord_runtime::{Engine, Options, StandIn};

#[test]
fn unmeasured_context_menus_do_not_register_message_actions() {
    let host = StandIn::new();
    let mut engine = Engine::new(host.clone(), Options::default()).unwrap();
    engine
        .load(
            "menus",
            r#"export default definePlugin({
                name: "Menus", description: "Context menu probes", authors: [],
                apiVersion: 2, permissions: ["ui-actions"],
                start(ctx) {
                    for (const surface of ["user", "channel", "guild", "server", "role", "image", "attachment", "activity", "picker"]) {
                        if (ctx.ui.contextMenu(surface, { label: surface }, () => {}) !== null)
                            throw new Error("Unexpected menu: " + surface);
                    }
                    ctx.ui.contextMenu("message", { label: "Message" }, () => {});
                }
            });"#,
        )
        .unwrap();
    engine.start("menus").unwrap();
    assert_eq!(host.menu_items(), [("menus".into(), "menu:0".into(), "Message".into())]);
    engine.stop("menus").unwrap();
    assert!(host.menu_items().is_empty());
}
