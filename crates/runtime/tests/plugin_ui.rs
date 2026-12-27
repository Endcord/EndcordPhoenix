use endcord_runtime::{Engine, Options, StandIn};

#[test]
fn validates_layout_before_starting_and_stops_actions() {
    let source = r#"
        export default definePlugin({
            name: "Layout", description: "Local layout",
            apiVersion: 2, permissions: ["ui-actions"],
            authors: [{name:"Test"}],
            settings: {enabled:{type:"boolean",default:true,description:"Enabled",page:"main"}},
            actions: {show:{label:"Show",page:"main"}, open:{label:"Open",opens:"help"}},
            ui: {pages:[
                {id:"main",title:"Main",nodes:[{type:"card",title:"Actions",nodes:[
                    {type:"setting",key:"enabled"}, {type:"button",key:"show"}
                ]}]},
                {id:"help",title:"Help",nodes:[{type:"text",text:"Read this"}]}
            ]},
            start(ctx) {
                ctx.ui.onAction("show", () => ctx.ui.toast(String(ctx.settings.enabled)));
            }
        });
    "#;
    let host = StandIn::new();
    let mut engine = Engine::new(host.clone(), Options::default()).unwrap();
    let info = engine.load("layout", source).unwrap();
    let layout = endcord_common::plugin_ui::parse(&info.ui, &info.settings, &info.actions).unwrap().unwrap();
    assert_eq!(layout.page("main").unwrap().title, "Main");
    assert!(host.toasts().is_empty());
    engine.start("layout").unwrap();
    engine.action("layout", "show");
    assert_eq!(host.toasts(), vec![("layout".into(), "true".into())]);
    engine.stop("layout").unwrap();
    engine.action("layout", "show");
    assert_eq!(host.toasts().len(), 1);

    for bad in [
        source.replace(r#"type:"text",text:"Read this""#, r#"type:"image",url:"https://bad.test""#),
        source.replace(r#"key:"show""#, r#"key:"open""#),
        source.replace(r#"key:"enabled""#, r#"key:"foreign""#),
    ] {
        assert!(engine.load("invalid", &bad).is_err());
        assert_eq!(host.toasts().len(), 1);
    }
}
