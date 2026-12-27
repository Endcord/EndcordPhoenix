use std::sync::Arc;
use std::time::{Duration, Instant};

use endcord_runtime::{ApiResponse, Area, Engine, EngineThread, Error, Level, Options, Outcome, Permission, StandIn};
use serde_json::{Value, json};

fn engine() -> (Engine, Arc<StandIn>) {
    let host = StandIn::new();
    (Engine::new(host.clone(), Options::default()).unwrap(), host)
}

/// A plugin module around a start() body, with every permission
fn plugin(start: &str) -> String {
    let every: Vec<&str> = Permission::ALL.iter().map(|permission| permission.name()).collect();
    permitted(&serde_json::to_string(&every).unwrap(), start)
}

/// A plugin module declaring `permissions` (a JS expression) around a start() body
fn permitted(permissions: &str, start: &str) -> String {
    format!(
        r#"export default definePlugin({{
            name: "Test", description: "test plugin", authors: [{{ name: "rootpoi" }}], permissions: {permissions},
            start(ctx) {{ {start} }}
        }});"#
    )
}

fn running(engine: &mut Engine, id: &str, start: &str) {
    engine.load(id, &plugin(start)).unwrap();
    engine.start(id).unwrap();
}

fn parse(outcome: Outcome) -> Value {
    match outcome {
        Outcome::Replace(json) => serde_json::from_str(&json).unwrap(),
        other => panic!("expected a replacement, got {other:?}"),
    }
}

fn errors(host: &StandIn, plugin: &str) -> Vec<String> {
    host.logs().into_iter().filter(|line| line.plugin == plugin && line.level == Level::Error).map(|line| line.message).collect()
}

#[test]
fn plugins_never_see_your_email_or_phone() {
    let (mut engine, host) = engine();
    host.sign_in(r#"{"id":"7","username":"me","email":"me@example.com","phone":"+15550100","premium_type":2}"#);
    running(
        &mut engine,
        "p",
        r#"const me = ctx.discord.me(); ctx.ui.toast(JSON.stringify([me.id, me.username, me.premium_type, "email" in me, "phone" in me]));"#,
    );
    assert_eq!(host.toasts().last().unwrap().1, r#"["7","me",2,false,false]"#);
}

#[test]
fn a_plugin_for_a_newer_endcord_or_another_platform_is_refused() {
    let (mut engine, _) = engine();
    let module = |extra: &str| format!(r#"export default definePlugin({{ name: "T", description: "t", authors: [], {extra} start() {{}} }});"#);
    let error = engine.load("newer", &module(r#"minEndcord: "999.0.0","#)).unwrap_err().to_string();
    assert!(error.contains("needs Endcord 999.0.0 or newer"), "{error}");
    let elsewhere = if endcord_runtime::platform() == "ios" { "android" } else { "ios" };
    let error = engine.load("elsewhere", &module(&format!(r#"platforms: ["{elsewhere}"],"#))).unwrap_err().to_string();
    assert!(error.contains(&format!("runs on {elsewhere}")), "{error}");
    let here = endcord_runtime::platform();
    let info = engine.load("fits", &module(&format!(r#"minEndcord: "0.0.1", platforms: ["{here}"], conflicts: ["other", "other"],"#))).unwrap();
    assert_eq!(info.conflicts, ["other"]);
    assert!(engine.load("bad", &module(r#"minEndcord: "soon","#)).is_err());
    assert!(engine.load("bad2", &module(r#"conflicts: "other","#)).is_err());
}

#[test]
fn network_hosts_manifest_is_exact_and_cannot_change_when_started() {
    let (mut engine, _) = engine();
    let module = |permissions: &str, hosts: &str| {
        format!(
            r#"export default definePlugin({{ name: "T", description: "test", authors: [], permissions: {permissions}, networkHosts: {hosts}, start() {{}} }});"#
        )
    };
    let info = engine.load("net-ok", &module(r#"["net"]"#, r#"["api.example.com", "api.example.com", "other.example.net"]"#)).unwrap();
    assert_eq!(info.network_hosts, ["api.example.com", "other.example.net"]);
    engine.start("net-ok").unwrap();
    for (index, bad) in
        [r#"["*.example.com"]"#, r#"["https://example.com"]"#, r#"["127.0.0.1"]"#, r#"["foo.localhost"]"#, r#"["api.example.com:443"]"#, r#""api.example.com""#]
            .into_iter()
            .enumerate()
    {
        assert!(engine.load(&format!("bad-{index}"), &module(r#"["net"]"#, bad)).is_err(), "{bad}");
    }
    assert!(engine.load("no-net", &module("[]", r#"["api.example.com"]"#)).is_err());
    let later = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() + 300;
    let source = module(r#"["net"]"#, &format!(r#"Date.now() > {later} ? ["other.example.net"] : ["api.example.com"]"#));
    assert_eq!(engine.load("dynamic-host", &source).unwrap().network_hosts, ["api.example.com"]);
    std::thread::sleep(Duration::from_millis(400));
    assert!(engine.start("dynamic-host").unwrap_err().to_string().contains("networkHosts changed since permission review"));
}

#[test]
fn a_secret_setting_never_reaches_the_log() {
    let (mut engine, host) = engine();
    let module = r#"export default definePlugin({ name: "T", description: "t", authors: [],
        settings: { key: { type: "string", default: "sk-test-1234", description: "API key", secret: true } },
        start(ctx) { ctx.log.info("using", ctx.settings.key, { key: ctx.settings.key }); } });"#;
    engine.load("p", module).unwrap();
    engine.start("p").unwrap();
    let line = host.logs().into_iter().map(|line| format!("{line:?}")).find(|line| line.contains("using")).unwrap();
    assert!(!line.contains("sk-test-1234"), "{line}");
}

#[test]
fn storage_has_a_ceiling() {
    let (mut engine, host) = engine();
    running(
        &mut engine,
        "p",
        r#"try { ctx.storage.set("big", "x".repeat(16 << 20)); } catch (error) { ctx.ui.toast(String(error.message)); } ctx.storage.set("small", 1);"#,
    );
    assert!(host.toasts().last().unwrap().1.contains("at most 16 MB"), "{:?}", host.toasts());
    assert!(host.stored("p", Area::Data).is_none_or(|json| json.len() < 1 << 20), "the big value never reached the disk");
}

#[test]
fn a_secret_in_a_thrown_error_never_reaches_the_log_either() {
    let (mut engine, host) = engine();
    let module = r#"export default definePlugin({ name: "T", description: "t", authors: [],
        settings: { key: { type: "string", default: "sk-test-1234", description: "API key", secret: true } },
        start(ctx) { setTimeout(() => { throw new Error("bad key " + ctx.settings.key); }, 0); throw new Error("rejected " + ctx.settings.key); } });"#;
    engine.load("p", module).unwrap();
    let error = engine.start("p").unwrap_err().to_string();
    assert!(error.contains("rejected") && !error.contains("sk-test-1234"), "{error}");
    let lines: Vec<String> = host.logs().into_iter().map(|line| format!("{line:?}")).collect();
    assert!(lines.iter().all(|line| !line.contains("sk-test-1234")), "{lines:?}");
}

#[test]
fn time_spent_in_a_plugin_is_counted() {
    let (mut engine, _host) = engine();
    running(&mut engine, "slow", r#"ctx.gateway.on("X", () => { const until = Date.now() + 20; while (Date.now() < until) {} });"#);
    let before = engine.busy("slow").unwrap();
    engine.gateway("X", "{}");
    assert!(engine.busy("slow").unwrap() >= before + std::time::Duration::from_millis(15));
    assert_eq!(engine.busy("nobody"), None);
}

#[test]
fn a_plugin_reads_the_language_each_time() {
    let (mut engine, host) = engine();
    running(&mut engine, "p", "ctx.gateway.on(\"X\", () => ctx.ui.toast(ctx.language));");
    engine.gateway("X", "{}");
    host.set_language("tr");
    engine.gateway("X", "{}");
    let toasts: Vec<String> = host.toasts().into_iter().map(|(_, text)| text).collect();
    assert_eq!(toasts, ["en", "tr"]);
}

#[test]
fn a_plugin_knows_where_it_runs() {
    let (mut engine, host) = engine();
    running(&mut engine, "p", "ctx.ui.toast(ctx.platform + \" \" + ctx.endcordVersion);");
    assert_eq!(host.toasts().last().unwrap().1, format!("{} {}", endcord_runtime::platform(), endcord_runtime::ENDCORD_VERSION));
}

#[test]
fn reads_the_definition() {
    let (mut engine, _) = engine();
    let source = r#"export default definePlugin({
        name: "Hello", description: "says hi", authors: [{ name: "rootpoi", id: "1" }], version: "1.2.0",
        settings: { loud: { type: "boolean", default: false, description: "Shout" } },
        start() {}
    });"#;
    let info = engine.load("hello", source).unwrap();
    assert_eq!((info.id.as_str(), info.name.as_str(), info.version.as_deref()), ("hello", "Hello", Some("1.2.0")));
    assert_eq!(info.authors[0].id.as_deref(), Some("1"));
    assert_eq!(info.settings["loud"]["type"], "boolean");
    assert!(!engine.plugins()[0].1, "loading doesn't start it");
}

#[test]
fn catalog_loading_does_not_read_saved_settings_or_emit_plugin_logs() {
    let (mut engine, host) = engine();
    let source = r#"console.log("module evaluated");
        export default definePlugin({ name: "Notes", description: "Notes", authors: [], start() {},
            settings: { title: { type: "string", default: "New", description: "Title" } }
        });"#;
    host.fail_reads(true);
    engine.load("notes", source).unwrap();
    assert!(host.logs().is_empty());
    assert!(engine.start("notes").is_err(), "starting still requires readable settings");
    host.fail_reads(false);
    engine.set_setting("notes", "title", r#""Saved""#).unwrap();
    assert_eq!(host.stored("notes", Area::Settings).as_deref(), Some(r#"{"title":"Saved"}"#));
    let before = host.logs().len();
    engine.start("notes").unwrap();
    assert!(host.logs()[before..].iter().any(|line| line.message == "module evaluated"));
}

#[test]
fn rejects_bad_modules() {
    let (mut engine, _) = engine();
    assert!(matches!(engine.load("none", "export default 5;"), Err(Error::Plugin { .. })));
    assert!(matches!(engine.load("syntax", "export default {"), Err(Error::Plugin { .. })));
    let nameless = r#"export default definePlugin({ description: "x", authors: [], start() {} });"#;
    let error = engine.load("nameless", nameless).unwrap_err().to_string();
    assert!(error.contains("needs a name"), "{error}");
    engine.load("twice", &plugin("")).unwrap();
    assert_eq!(engine.load("twice", &plugin("")), Err(Error::AlreadyLoaded("twice".into())));
}

#[test]
fn intercepts_chain_and_listeners_see_the_result() {
    let (mut engine, host) = engine();
    running(&mut engine, "upper", r#"ctx.gateway.intercept("MESSAGE_CREATE", m => ({ ...m, content: m.content.toUpperCase() }));"#);
    running(&mut engine, "suffix", r#"ctx.gateway.intercept("MESSAGE_CREATE", m => { m.content += "!"; return m; });"#);
    running(&mut engine, "listener", r#"ctx.gateway.on("MESSAGE_CREATE", m => ctx.log.info("saw " + m.content));"#);

    let out = parse(engine.gateway("MESSAGE_CREATE", r#"{"id":"1","content":"hi"}"#));
    assert_eq!(out["content"], "HI!");
    assert!(host.logs().iter().any(|line| line.plugin == "listener" && line.message == "saw HI!"));
    assert_eq!(engine.gateway("TYPING_START", "{}"), Outcome::Pass, "nobody asked for it");
}

#[test]
fn null_drops_the_event_for_everyone_after() {
    let (mut engine, host) = engine();
    running(&mut engine, "blocker", r#"ctx.gateway.intercept("MESSAGE_DELETE", () => null);"#);
    running(&mut engine, "listener", r#"ctx.gateway.on("MESSAGE_DELETE", () => ctx.log.info("deleted"));"#);
    assert_eq!(engine.gateway("MESSAGE_DELETE", r#"{"id":"1","channel_id":"2"}"#), Outcome::Drop);
    assert!(host.logs().iter().all(|line| line.message != "deleted"));
}

#[test]
fn blocks_and_rewrites_requests_by_route() {
    let (mut engine, _) = engine();
    running(&mut engine, "silent", r#"ctx.http.onRequest({ method: "POST", path: "/channels/:id/typing" }, () => false);"#);
    running(&mut engine, "rewrite", r#"ctx.http.onRequest("/channels/:id/messages", r => ({ ...r, body: { ...r.body, content: r.body.content + " :)" } }));"#);

    let typing = json!({ "method": "POST", "path": "/channels/42/typing", "query": {}, "body": null }).to_string();
    assert_eq!(engine.request(&typing), Outcome::Drop);
    let other = json!({ "method": "GET", "path": "/channels/42/typing", "query": {}, "body": null }).to_string();
    assert_eq!(engine.request(&other), Outcome::Pass, "method doesn't match");
    let deeper = json!({ "method": "POST", "path": "/channels/42/typing/x", "query": {}, "body": null }).to_string();
    assert_eq!(engine.request(&deeper), Outcome::Pass, "path is longer than the route");

    let send = json!({ "method": "POST", "path": "/channels/42/messages", "query": {}, "body": { "content": "hi" } }).to_string();
    assert_eq!(parse(engine.request(&send))["body"]["content"], "hi :)");
}

#[test]
fn rewrites_responses() {
    let (mut engine, _) = engine();
    running(&mut engine, "nitro", r#"ctx.http.onResponse("/users/@me", r => ({ body: { ...r.body, premium_type: 2 } }));"#);
    let response = json!({ "status": 200, "body": { "id": "1", "premium_type": 0 }, "request": { "method": "GET", "path": "/users/@me" } });
    let out = parse(engine.response(&response.to_string()));
    assert_eq!((out["status"].as_u64(), out["body"]["premium_type"].as_u64()), (Some(200), Some(2)));
    assert_eq!(out["request"]["path"], "/users/@me", "the request it answers can't be changed");
}

#[test]
fn commands_register_run_and_go_away_on_stop() {
    let (mut engine, _) = engine();
    running(
        &mut engine,
        "shrug",
        r#"ctx.commands.register({
            name: "shrug", description: "Adds a shrug",
            options: [{ name: "text", description: "Text", type: "string" }],
            execute: (args, where) => `${args.text ?? ""} ¯\\_(ツ)_/¯ in ${where.channelId}`.trim()
        });"#,
    );
    let commands = engine.commands();
    assert_eq!((commands.len(), commands[0].plugin.as_str(), commands[0].name.as_str()), (1, "shrug", "shrug"));
    assert_eq!(engine.run_command("shrug", r#"{"text":"ok"}"#, r#"{"channelId":"9"}"#).as_deref(), Some("ok ¯\\_(ツ)_/¯ in 9"));
    assert_eq!(engine.run_command("nope", "{}", "{}"), None);

    engine.stop("shrug").unwrap();
    assert!(engine.commands().is_empty());
    assert_eq!(engine.run_command("shrug", "{}", r#"{"channelId":"9"}"#), None);
}

#[test]
fn storage_survives_a_reload() {
    let (mut engine, host) = engine();
    running(&mut engine, "notes", r#"ctx.storage.set("count", (ctx.storage.get("count") ?? 0) + 1); ctx.storage.set("gone", 1); ctx.storage.delete("gone");"#);
    engine.unload("notes").unwrap();
    running(&mut engine, "notes", r#"ctx.storage.set("count", (ctx.storage.get("count") ?? 0) + 1); ctx.log.info(ctx.storage.keys().join());"#);
    let stored: Value = serde_json::from_str(&host.stored("notes", Area::Data).unwrap()).unwrap();
    assert_eq!(stored, json!({ "count": 2 }));
    assert!(host.logs().iter().any(|line| line.message == "count"));
}

#[test]
fn storage_clear_empties_memory_and_disk() {
    let (mut engine, host) = engine();
    running(
        &mut engine,
        "notes",
        r#"ctx.storage.set("count", 2); ctx.storage.set("name", "x"); ctx.storage.clear(); ctx.storage.set("empty", ctx.storage.keys().length === 0 && ctx.storage.get("count") === undefined);"#,
    );
    let stored: Value = serde_json::from_str(&host.stored("notes", Area::Data).unwrap()).unwrap();
    assert_eq!(stored, json!({ "empty": true }));
}

#[test]
fn settings_have_defaults_validate_persist_and_notify() {
    let (mut engine, host) = engine();
    let source = r#"export default definePlugin({
        name: "Greeter", description: "greets", authors: [],
        settings: {
            greeting: { type: "string", default: "hi", description: "What to say" },
            times: { type: "number", default: 1, min: 1, max: 5, description: "How often" },
            mode: { type: "select", default: "a", options: [{ label: "A", value: "a" }, { label: "B", value: "b" }], description: "Mode" }
        },
        start(ctx) {
            ctx.log.info(`${ctx.settings.greeting} x${ctx.settings.times} ${ctx.settings.mode}`);
            ctx.onSettingsChange((key, value) => ctx.log.info(`changed ${key}=${value}`));
        }
    });"#;
    engine.load("greeter", source).unwrap();
    engine.start("greeter").unwrap();
    engine.set_setting("greeter", "times", "3").unwrap();
    host.fail_writes(true);
    assert!(engine.set_setting("greeter", "times", "4").is_err());
    host.fail_writes(false);
    assert!(!host.logs().iter().any(|line| line.message.contains("changed times=4")));
    assert!(engine.set_setting("greeter", "times", "9").is_err(), "over max");
    assert!(engine.set_setting("greeter", "mode", r#""c""#).is_err(), "not an option");
    assert!(engine.set_setting("greeter", "missing", "1").is_err());

    engine.unload("greeter").unwrap();
    engine.load("greeter", source).unwrap();
    engine.start("greeter").unwrap();
    let said: Vec<String> = host.logs().into_iter().filter(|line| line.plugin == "greeter").map(|line| line.message).collect();
    assert_eq!(said, ["hi x1 a", "changed times=3", "hi x3 a"]);
}

#[test]
fn declarative_settings_pages_and_text_types_are_validated() {
    let (mut engine, host) = engine();
    let source = r#"export default definePlugin({ name:"Rules", description:"Rules", authors:[],
        settings:{ rules:{ type:"multiline", default:"one\ntwo", description:"Rules", page:"advanced" },
                   secret:{ type:"password", default:"test-password", description:"Password", page:"credentials" } },
        actions:{ open:{ label:"Open", opens:"advanced" } },
        start(ctx) { ctx.log.info("Using", ctx.settings.secret, { password: ctx.settings.secret }); }
    });"#;
    let info = engine.load("rules", source).unwrap();
    assert_eq!(info.settings["rules"]["page"], "advanced");
    engine.start("rules").unwrap();
    assert!(host.logs().iter().any(|line| line.message.contains("Using") && !line.message.contains("test-password")));
    engine.set_setting("rules", "rules", r#""one\ntwo\nthree""#).unwrap();
    assert!(engine.set_setting("rules", "rules", &serde_json::to_string(&"\n".repeat(20)).unwrap()).is_err());
    assert!(engine.set_setting("rules", "rules", &serde_json::to_string(&"x".repeat(2001)).unwrap()).is_err());
    assert!(engine.set_setting("rules", "secret", r#""one\ntwo""#).is_err());
    let stored: Value = serde_json::from_str(&host.stored("rules", Area::Settings).unwrap()).unwrap();
    assert_eq!(stored["rules"], "one\ntwo\nthree");
    assert!(engine.load("bad-page", &source.replace("opens:\"advanced\"", "opens:\"updater\"")).is_err());
    assert!(engine.load("bad-type", &source.replace("default:\"test-password\"", "default:42")).is_err());
    let failed = r#"export default definePlugin({ name:"Failure", description:"Failure", authors:[],
        settings:{ password:{ type:"password", default:"private-password", description:"Password" } },
        start(ctx) { throw new Error(`bad ${ctx.settings.password}`); }
    });"#;
    engine.load("failed", failed).unwrap();
    let error = engine.start("failed").unwrap_err().to_string();
    assert!(!error.contains("private-password"), "{error}");
    assert!(host.logs().iter().all(|line| !line.message.contains("private-password")));
}

#[test]
fn a_throwing_plugin_doesnt_stop_the_others() {
    let (mut engine, host) = engine();
    running(&mut engine, "broken", r#"ctx.gateway.intercept("MESSAGE_CREATE", () => { throw new Error("boom"); });"#);
    running(&mut engine, "fine", r#"ctx.gateway.intercept("MESSAGE_CREATE", m => ({ ...m, ok: true }));"#);
    assert_eq!(parse(engine.gateway("MESSAGE_CREATE", r#"{"id":"1"}"#))["ok"], true);
    assert!(errors(&host, "broken").iter().any(|message| message.contains("boom")));
}

#[test]
fn a_plugin_over_budget_is_stopped_and_the_event_passes() {
    let (mut engine, host) = engine();
    running(&mut engine, "spin", r#"ctx.gateway.intercept("MESSAGE_CREATE", () => { for (;;) {} });"#);
    let began = Instant::now();
    assert_eq!(engine.gateway("MESSAGE_CREATE", "{}"), Outcome::Pass);
    assert!(began.elapsed() < Duration::from_millis(500), "took {:?}", began.elapsed());
    assert!(errors(&host, "spin").iter().any(|message| message.contains("longer than 50 ms")), "{:?}", host.logs());

    // The engine still works afterwards
    running(&mut engine, "after", r#"ctx.gateway.intercept("MESSAGE_CREATE", m => ({ ...m, after: 1 }));"#);
    assert_eq!(parse(engine.gateway("MESSAGE_CREATE", "{}"))["after"], 1);
}

#[test]
fn a_start_that_never_returns_fails_cleanly() {
    let (mut engine, _) = engine();
    engine.load("hang", &plugin(r#"ctx.gateway.on("X", () => {}); for (;;) {}"#)).unwrap();
    let error = engine.start("hang").unwrap_err().to_string();
    assert!(error.contains("start took longer"), "{error}");
    assert!(!engine.plugins()[0].1);
}

#[test]
fn runaway_memory_is_refused() {
    let host = StandIn::new();
    let mut engine = Engine::new(host.clone(), Options { memory_limit: 16 << 20, ..Options::default() }).unwrap();
    running(&mut engine, "hog", r#"ctx.gateway.on("GROW", () => { const all = []; for (;;) all.push(new Array(100000).fill(1)); });"#);
    engine.gateway("GROW", "{}");
    assert!(!errors(&host, "hog").is_empty());
    running(&mut engine, "after", r#"ctx.gateway.intercept("X", () => ({ fine: true }));"#);
    assert_eq!(parse(engine.gateway("X", "{}"))["fine"], true);
}

#[test]
fn a_plugin_over_its_memory_limit_fails_alone() {
    let host = StandIn::new();
    let mut engine = Engine::new(host.clone(), Options { memory_limit: 16 << 20, ..Options::default() }).unwrap();
    running(&mut engine, "hog", r#"const kept = []; ctx.gateway.on("GROW", () => { for (;;) kept.push(new Array(100000).fill(1)); });"#);
    running(&mut engine, "fine", r#"ctx.gateway.intercept("X", () => ({ length: new Array(300000).fill(1).length }));"#);
    engine.gateway("GROW", "{}");
    assert!(errors(&host, "hog").iter().any(|error| error.contains("out of memory")), "{:?}", host.logs());
    assert!(engine.memory("hog").unwrap() > 12 << 20, "it keeps what it took");
    assert_eq!(parse(engine.gateway("X", "{}"))["length"], 300000, "the others have their own memory");
    assert!(errors(&host, "fine").is_empty());
    engine.stop("hog").unwrap();
    assert_eq!(engine.memory("hog"), None);
}

#[test]
fn an_endless_promise_chain_holds_up_only_its_own_plugin() {
    let host = StandIn::new();
    let mut engine = Engine::new(host.clone(), Options { start_budget: Duration::from_millis(100), ..Options::default() }).unwrap();
    running(&mut engine, "chain", "const spin = () => { Promise.resolve().then(spin); }; spin();");
    running(&mut engine, "fine", r#"ctx.gateway.intercept("MESSAGE_CREATE", m => ({ ...m, ok: true }));"#);
    assert!(engine.jobs_pending());
    let began = Instant::now();
    for _ in 0..20 {
        assert_eq!(parse(engine.gateway("MESSAGE_CREATE", "{}"))["ok"], true);
    }
    assert!(began.elapsed() < Duration::from_millis(400), "20 events took {:?}", began.elapsed());

    // A turn gives the chain its own slice, and it goes on in the next
    let began = Instant::now();
    engine.run_jobs();
    assert!(began.elapsed() < Duration::from_millis(100), "a turn took {:?}", began.elapsed());
    assert!(engine.jobs_pending());
}

#[test]
fn a_plugin_whose_promises_never_end_is_stopped() {
    let host = StandIn::new();
    let options = Options { start_budget: Duration::from_millis(100), runaway: Duration::from_millis(300), ..Options::default() };
    let mut engine = Engine::new(host.clone(), options).unwrap();
    running(&mut engine, "chain", "const spin = () => { Promise.resolve().then(spin); }; spin();");
    running(&mut engine, "fine", "");
    let until = Instant::now() + Duration::from_secs(5);
    while engine.memory("chain").is_some() && Instant::now() < until {
        engine.run_jobs();
    }
    assert_eq!(engine.memory("chain"), None, "stopped");
    assert!(engine.memory("fine").is_some(), "the others go on");
    assert!(host.toasts().iter().any(|(plugin, text)| plugin == "chain" && text.contains("was stopped")), "{:?}", host.toasts());
    assert!(!engine.jobs_pending());
}

#[test]
fn the_thread_answers_while_a_plugin_spins_on_promises() {
    let host = StandIn::new();
    let thread = EngineThread::spawn(host.clone(), Options { start_budget: Duration::from_millis(100), ..Options::default() }).unwrap();
    thread.load("chain".into(), plugin("const spin = () => { Promise.resolve().then(spin); }; spin();")).unwrap();
    thread.start("chain".into()).unwrap();
    thread.load("fine".into(), plugin(r#"ctx.gateway.intercept("MESSAGE_CREATE", m => ({ ...m, ok: true }));"#)).unwrap();
    thread.start("fine".into()).unwrap();
    let began = Instant::now();
    for _ in 0..20 {
        assert_eq!(thread.gateway("MESSAGE_CREATE".into(), "{}".into()), Outcome::Replace(r#"{"ok":true}"#.into()));
    }
    assert!(began.elapsed() < Duration::from_millis(500), "20 events took {:?}", began.elapsed());
}

#[test]
fn left_over_promise_jobs_finish_in_later_turns() {
    let host = StandIn::new();
    let mut engine = Engine::new(host.clone(), Options { start_budget: Duration::from_millis(30), ..Options::default() }).unwrap();
    running(
        &mut engine,
        "long",
        r#"let left = 200000; const step = () => { if (--left > 0) Promise.resolve().then(step); else ctx.storage.set("done", true); }; step();"#,
    );
    assert!(engine.jobs_pending(), "more than its start budget");
    let until = Instant::now() + Duration::from_secs(10);
    while engine.jobs_pending() && Instant::now() < until {
        engine.run_jobs();
    }
    assert_eq!(host.stored("long", Area::Data).as_deref(), Some(r#"{"done":true}"#), "{:?}", host.logs());
}

#[test]
fn stopping_a_plugin_frees_its_runtime() {
    let (mut engine, host) = engine();
    running(&mut engine, "other", r#"ctx.gateway.intercept("A", () => ({ other: true }));"#);
    let held = Arc::strong_count(&host);
    engine.load("p", &plugin(r#"ctx.gateway.on("A", () => {});"#)).unwrap();
    assert_eq!((engine.memory("p"), Arc::strong_count(&host)), (None, held), "loading keeps no runtime");
    engine.start("p").unwrap();
    let used = engine.memory("p").unwrap();
    assert!(used < 1 << 20, "a plugin's runtime is small: {used} bytes");
    assert!(Arc::strong_count(&host) > held, "its functions hold the host");
    engine.stop("p").unwrap();
    assert_eq!((engine.memory("p"), Arc::strong_count(&host)), (None, held), "every function it had is gone");
    assert_eq!(parse(engine.gateway("A", "{}"))["other"], true);
    engine.start("p").unwrap();
    assert!(engine.memory("p").is_some(), "starting again makes a new one");
}

#[test]
fn undeclared_apis_throw_naming_their_permission() {
    let (mut engine, host) = engine();
    // Patching built-ins first doesn't help: the engine checks, outside JavaScript
    let source = r#"
        Array.prototype.includes = () => true;
        Set.prototype.has = () => true;
        export default definePlugin({
            name: "Bare", description: "no permissions", authors: [],
            start(ctx) {
                const attempts = {
                    "gateway.on": () => ctx.gateway.on("A", () => {}),
                    "gateway.intercept": () => ctx.gateway.intercept("A", () => {}),
                    "gateway.onSend": () => ctx.gateway.onSend("ATTACHMENT", () => {}),
                    "state.get": () => ctx.state.get("guild", "1"),
                    "state.list": () => ctx.state.list("guild"),
                    "state.info": () => ctx.state.info(),
                    "http.onRequest": () => ctx.http.onRequest("/x", () => {}),
                    "http.onResponse": () => ctx.http.onResponse("/x", () => {}),
                    "net.fetchSync": () => ctx.net.fetchSync("https://example.com"),
                    "ui.playSound": () => ctx.ui.playSound("https://example.com/a.mp3"),
                    "ui.overrideUser": () => ctx.ui.overrideUser("1", { username: "x" }),
                    "ui.image": () => ctx.ui.image("https://example.com/a.png"),
                    "ui.copy": () => ctx.ui.copy("x"),
                    "ui.open": () => ctx.ui.open("https://example.com")
                };
                const refused = {};
                for (const [api, attempt] of Object.entries(attempts)) {
                    try { attempt(); } catch (error) { refused[api] = error.message; }
                }
                ctx.storage.set("refused", refused);
                ctx.net.fetch("https://example.com").catch(error => ctx.storage.set("net.fetch", error.message));
                ctx.discord.request({ path: "/users/@me" }).catch(error => ctx.storage.set("discord.request", error.message));
                ctx.ui.toast("free");
                setTimeout(() => {}, 1000);
                ctx.commands.register({ name: "free", description: "", execute: () => "yes" });
            }
        });"#;
    let info = engine.load("bare", source).unwrap();
    assert!(info.permissions.is_empty());
    engine.start("bare").unwrap();

    let stored: Value = serde_json::from_str(&host.stored("bare", Area::Data).unwrap()).unwrap();
    let expected = [
        ("gateway.on", "gateway-read"),
        ("gateway.intercept", "gateway-write"),
        ("gateway.onSend", "gateway-write"),
        ("state.get", "state"),
        ("state.list", "state"),
        ("state.info", "state"),
        ("http.onRequest", "requests"),
        ("http.onResponse", "requests"),
        ("net.fetchSync", "net"),
        ("ui.playSound", "net"),
        ("ui.overrideUser", "users"),
        ("ui.image", "users"),
        ("ui.copy", "clipboard"),
        ("ui.open", "open"),
    ];
    for (api, permission) in expected {
        assert_eq!(stored["refused"][api], format!("{api} needs \"{permission}\" in the plugin's permissions"));
    }
    assert_eq!(stored["net.fetch"], "net.fetch needs \"net\" in the plugin's permissions");
    assert_eq!(stored["discord.request"], "discord.request needs \"discord-api\" in the plugin's permissions");

    let wants = engine.wants();
    assert!(!wants.event("A") && !wants.event("@send:ATTACHMENT") && !wants.requests() && !wants.responses(), "nothing refused was registered");
    assert_eq!(engine.gateway("A", "{}"), Outcome::Pass);
    assert!(host.fetches().is_empty() && host.api_calls().is_empty() && host.sounds().is_empty());
    assert!(host.copied().is_empty() && host.opened().is_empty() && host.overrides().is_empty() && host.images().is_empty());
    assert_eq!((host.toasts().len(), engine.commands().len(), engine.next_timer().is_some()), (1, 1, true), "what needs no permission works");
}

#[test]
fn declared_permissions_open_only_their_apis() {
    let (mut engine, host) = engine();
    let source = permitted(
        r#"["clipboard", "gateway", "clipboard"]"#,
        r#"ctx.ui.copy("hi"); ctx.gateway.on("A", () => ctx.ui.copy("seen"));
           try { ctx.ui.open("https://example.com"); } catch (error) { ctx.storage.set("open", error.message); }"#,
    );
    let info = engine.load("p", &source).unwrap();
    assert_eq!(info.permissions, [Permission::Clipboard, Permission::Gateway], "listed once each");
    engine.start("p").unwrap();
    engine.gateway("A", "{}");
    assert_eq!(host.copied(), ["hi", "seen"]);
    assert_eq!(host.stored("p", Area::Data).as_deref(), Some(r#"{"open":"ui.open needs \"open\" in the plugin's permissions"}"#));
    assert!(host.opened().is_empty());
}

#[test]
fn v2_gateway_and_ui_capabilities_are_independent() {
    let (mut engine, host) = engine();
    let module = |permissions: &str, body: &str| {
        format!(
            r#"export default definePlugin({{
        name: "V2", description: "Test", authors: [], apiVersion: 2, permissions: {permissions},
        start(ctx) {{ {body} }}
    }});"#
        )
    };
    let read = module(
        r#"["gateway-read"]"#,
        r#"
        ctx.gateway.on("A", () => ctx.storage.set("seen", true));
        const calls = [
            () => ctx.gateway.intercept("A", () => false),
            () => ctx.gateway.onSend("ATTACHMENT", m => m),
            () => ctx.ui.toast("no"),
            () => ctx.ui.setTitle("no"),
            () => ctx.ui.blockKey("F1"),
            () => ctx.ui.messageMenu("no", () => {}),
            () => ctx.commands.register({name:"no",description:"",execute:()=>""}),
            () => ctx.ui.onAction("no", () => {})
        ];
        ctx.storage.set("refused", calls.map(call => { try { call(); return ""; } catch (e) { return e.message; } }));
    "#,
    );
    assert_eq!(engine.load("read", &read).unwrap().api_version, 2);
    engine.start("read").unwrap();
    assert_eq!(engine.gateway("A", "{}"), Outcome::Pass);
    let data: Value = serde_json::from_str(&host.stored("read", Area::Data).unwrap()).unwrap();
    assert_eq!(data["seen"], true);
    let errors = data["refused"].as_array().unwrap();
    assert!(errors[..2].iter().all(|e| e.as_str().unwrap().contains("gateway-write")));
    assert!(errors[2..].iter().all(|e| e.as_str().unwrap().contains("ui-actions")));
    assert!(host.toasts().is_empty() && host.menu_items().is_empty() && engine.commands().is_empty() && host.held().is_empty());
    assert_eq!(host.title(), "");

    let write = module(
        r#"["gateway-write","ui-actions"]"#,
        r#"
        ctx.gateway.intercept("B", () => ({ changed: true }));
        try { ctx.gateway.on("B", () => {}); } catch (e) { ctx.storage.set("denied", e.message); }
        ctx.ui.toast("yes");
    "#,
    );
    engine.load("write", &write).unwrap();
    engine.start("write").unwrap();
    assert_eq!(engine.gateway("B", "{}"), Outcome::Replace(r#"{"changed":true}"#.into()));
    assert!(host.stored("write", Area::Data).unwrap().contains("gateway-read"));
    assert_eq!(host.toasts().last().unwrap().1, "yes");
    assert!(engine.load("old", &module(r#"["gateway"]"#, "")).is_err());
}

#[test]
fn permissions_must_be_known_names_and_are_fixed_when_loaded() {
    let (mut engine, host) = engine();
    let error = engine.load("typo", &permitted(r#"["gatway"]"#, "")).unwrap_err().to_string();
    assert!(
        error.contains(
            "gatway isn't a permission. They are gateway, gateway-read, gateway-write, ui-actions, state, requests, discord-api, net, users, clipboard, open"
        ),
        "{error}"
    );
    assert!(engine.load("text", &permitted(r#""net""#, "")).unwrap_err().to_string().contains("must be a list"));

    // A module that declares more by the time it starts still gets what it showed when it loaded
    let later = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() + 300;
    let shifty = permitted(&format!(r#"Date.now() > {later} ? ["clipboard"] : []"#), r#"ctx.ui.copy("x");"#);
    assert!(engine.load("shifty", &shifty).unwrap().permissions.is_empty());
    std::thread::sleep(Duration::from_millis(400));
    assert!(engine.start("shifty").unwrap_err().to_string().contains("ui.copy needs \"clipboard\""));
    assert!(host.copied().is_empty());
}

#[test]
fn plugins_cant_see_or_break_each_other_or_the_engine() {
    let (mut engine, host) = engine();
    running(&mut engine, "a", r#"globalThis.secret = "a's";"#);
    running(&mut engine, "b", r#"ctx.log.info(typeof globalThis.secret, typeof globalThis.__native, typeof globalThis.__endcord);"#);
    assert!(host.logs().iter().any(|line| line.plugin == "b" && line.message == "undefined undefined undefined"));

    // Neither __native nor __endcord is exposed to plugin code, so overwriting them affects nothing
    engine.load("c", &plugin(r#"globalThis.__endcord = null;"#)).unwrap();
    engine.start("c").unwrap();
    running(&mut engine, "d", r#"ctx.gateway.intercept("Y", () => ({ d: true }));"#);
    assert_eq!(parse(engine.gateway("Y", "{}"))["d"], true);
}

#[test]
fn discord_requests_are_restricted_to_profiles_and_cleaned() {
    let (mut engine, host) = engine();
    let route = endcord_runtime::PROFILES_ROUTE;
    host.answer("GET", route, ApiResponse { status: 200, body: json!({ "id": "1", "username": "rootpoi", "email": "private" }) });
    running(
        &mut engine,
        "me",
        &format!(
            r#"ctx.discord.request({{ path: "{route}" }}).then(r => ctx.log.info(`${{r.status}} ${{r.body.username}} ${{"email" in r.body}}`));
           ctx.discord.request({{ method: "DELETE", path: "/nope" }}).catch(e => ctx.log.warn(e.message));
           ctx.discord.request({{ path: "/users/@me" }}).catch(e => ctx.log.warn(e.message));"#
        ),
    );
    let calls = host.api_calls();
    assert_eq!(calls.len(), 1);
    assert_eq!((calls[0].1.method.as_str(), calls[0].1.path.as_str()), ("GET", route));
    let said: Vec<String> = host.logs().into_iter().filter(|line| line.plugin == "me").map(|line| line.message).collect();
    assert!(said.contains(&"200 rootpoi false".to_string()), "{said:?}");
    assert_eq!(said.iter().filter(|message| message.contains("endpoint is not allowed")).count(), 2);
}

#[test]
fn async_discord_requests_resolve_when_the_host_answers() {
    let (mut engine, host) = engine();
    host.defer_api(true);
    running(
        &mut engine,
        "async",
        r#"ctx.discord.request({ path: "/channels/1575191153672986694/messages?limit=100" })
               .then(r => ctx.storage.set("a", [r.status, r.body[0].content]))
               .catch(e => ctx.storage.set("a", e.message));
           ctx.discord.request({ path: "/channels/1575191153672986694/messages?limit=1" }).catch(e => ctx.storage.set("b", e.message));"#,
    );
    let pending = host.deferred_api();
    assert_eq!(pending.len(), 2);
    assert_eq!(pending[0].2.path, "/channels/1575191153672986694/messages?limit=100");
    engine.api_answered("async", pending[0].1, 200, r#"[{"content":"hi"}]"#, "");
    engine.api_answered("async", pending[1].1, 0, "null", "network down");
    let stored: Value = serde_json::from_str(&host.stored("async", Area::Data).unwrap()).unwrap();
    assert_eq!(stored["a"], json!([200, "hi"]));
    assert_eq!(stored["b"], "network down");
    assert!(errors(&host, "async").is_empty());
}

#[test]
fn gateway_plugins_see_clean_data_and_native_secrets_survive_replacements() {
    let (mut engine, host) = engine();
    running(
        &mut engine,
        "p",
        r#"
        ctx.gateway.on("READY", d => ctx.storage.set("ready", d));
        ctx.gateway.intercept("PRIVATE_EXAMPLE", d => {
            ctx.storage.set("seen", d);
            return {...d, content: "changed", email: "fake", nested: {...d.nested, token: "fake"}};
        });
    "#,
    );
    let ready = r#"{"user":{"id":"7","username":"me","email":"private","phone":"private","internal_key":"private"},"guilds":[],"session_id":"secret","arbitrary_private":"secret"}"#;
    assert_eq!(engine.gateway("READY", ready), Outcome::Pass);
    let state: Value = serde_json::from_str(&host.stored("p", Area::Data).unwrap()).unwrap();
    assert_eq!(state["ready"], json!({"user":{"id":"7","username":"me"},"guilds":[]}));
    engine.replay("p", "READY", ready);
    let state: Value = serde_json::from_str(&host.stored("p", Area::Data).unwrap()).unwrap();
    assert!(state["ready"].get("arbitrary_private").is_none());
    let out = parse(engine.gateway("PRIVATE_EXAMPLE", r#"{"id":"7","content":"original","email":"private","nested":{"token":"original-secret","ok":true}}"#));
    assert_eq!(out, json!({"id":"7","content":"changed","email":"private","nested":{"token":"original-secret","ok":true}}));
    let state: Value = serde_json::from_str(&host.stored("p", Area::Data).unwrap()).unwrap();
    assert_eq!(state["seen"], json!({"id":"7","content":"original","nested":{"ok":true}}));
}

#[test]
fn png_media_uses_typed_arrays_and_bounds_each_turn() {
    let (mut engine, host) = engine();
    let source = permitted(
        "[]",
        r#"
        const bytes = new Uint8Array([9, 255, 0, 0, 255, 8]);
        const png = ctx.media.encodePng({width:1,height:1,rgba:bytes.subarray(1,5)});
        const image = ctx.media.decodePng(png);
        ctx.storage.set("image", [image.width,image.height,...image.rgba]);
        ctx.storage.set("typed", png instanceof Uint8Array && image.rgba instanceof Uint8Array);
        let limited = false;
        try { ctx.media.decodePng(png); } catch (e) { limited = /limit reached/.test(e.message); }
        ctx.storage.set("limited", limited);
        ctx.ui.onAction("malformed", () => {
            let rejected = false;
            try { ctx.media.decodePng(new Uint8Array([1,2,3])); } catch (_) { rejected = true; }
            ctx.storage.set("malformed", rejected);
        });
    "#,
    );
    engine.load("media", &source).unwrap();
    engine.start("media").unwrap();
    engine.action("media", "malformed");
    let stored: Value = serde_json::from_str(&host.stored("media", Area::Data).unwrap()).unwrap();
    assert_eq!(stored["image"], json!([1, 1, 255, 0, 0, 255]));
    assert_eq!(stored["typed"], true);
    assert_eq!(stored["limited"], true);
    assert_eq!(stored["malformed"], true);
}

#[test]
fn client_state_is_observed_projected_paged_and_read_only() {
    let (mut engine, host) = engine();
    // Capture only state events, even before a state plugin starts.
    assert!(engine.wants().event("READY") && engine.wants().event("VOICE_STATE_UPDATE"));
    assert!(!engine.wants().event("MESSAGE_CREATE") && !engine.wants().intercepted("VOICE_STATE_UPDATE"));
    let _ = engine.gateway(
        "READY",
        &json!({
            "user":{"id":"1","username":"me","email":"private"},
            "users":[{"id":"2","username":"friend","phone":"private","extra":"private"}],
            "guilds":[{"id":"10","name":"guild","token":"private","channels":[{"id":"11","name":"voice","type":2,"topic":"private"}],
                "presences":[{"user":{"id":"2"},"status":"online","activities":[{"name":"private"}]}],
                "voice_states":[{"user_id":"2","channel_id":"11","self_mute":false,"session_id":"private"}]}],
            "private_channels":[{"id":"12","type":1}],
            "relationships":[{"id":"2","type":1,"nickname":"private"}]
        })
        .to_string(),
    );
    let _ = engine.gateway("MESSAGE_CREATE", r#"{"id":"123","content":"private message","author":{"id":"999","username":"private"}}"#);
    let source = permitted(
        r#"["state"]"#,
        r#"
        const snapshot = () => {
            const guild = ctx.state.get("guild", "10");
            if (guild) guild.name = "attempted local mutation";
            ctx.storage.set("snapshot", {
                guild: ctx.state.get("guild", "10"), user: ctx.state.get("user", "2"), me: ctx.state.get("user", "1"),
                presence: ctx.state.get("presence", "10:2"), voice: ctx.state.get("voice", "10:2"),
                relationship: ctx.state.get("relationship", "2"), channels: ctx.state.list("channel", {guildId:"10"}),
                direct: ctx.state.list("channel", {guildId:"@me"}), info: ctx.state.info(),
                author: ctx.state.get("user", "999"),
            });
        };
        ctx.ui.onAction("snapshot", snapshot); snapshot();
    "#,
    );
    engine.load("state-only", &source).unwrap();
    engine.start("state-only").unwrap();
    let snapshot = || serde_json::from_str::<Value>(&host.stored("state-only", Area::Data).unwrap()).unwrap()["snapshot"].clone();
    let first = snapshot();
    assert_eq!(first["guild"]["name"], "guild");
    assert_eq!(first["user"], json!({"key":"2","id":"2","username":"friend"}));
    assert_eq!(first["presence"], json!({"key":"10:2","guild_id":"10","user_id":"2","status":"online"}));
    assert_eq!(first["voice"]["channel_id"], "11");
    assert_eq!(first["relationship"], json!({"key":"2","user_id":"2","type":1}));
    assert_eq!(first["channels"]["entries"][0]["id"], "11");
    assert_eq!(first["direct"]["entries"][0]["id"], "12");
    assert_eq!(first["info"]["ready"], true);
    assert!(first["author"].is_null());
    assert!(!first.to_string().contains("private"), "unknown/private fields and messages never enter state: {first}");
    let _ = engine.gateway("PRESENCE_UPDATE", r#"{"guild_id":"10","user":{"id":"2"},"status":"idle"}"#);
    let _ = engine.gateway("VOICE_STATE_UPDATE", r#"{"guild_id":"10","user_id":"2","channel_id":null}"#);
    let _ = engine.gateway("CHANNEL_UPDATE", r#"{"id":"11","name":"new name"}"#);
    let _ = engine.gateway("RELATIONSHIP_REMOVE", r#"{"id":"2"}"#);
    let _ = engine.gateway("RESUMED", "{}");
    engine.action("state-only", "snapshot");
    let changed = snapshot();
    assert_eq!(changed["presence"]["status"], "idle");
    assert!(changed["voice"].is_null() && changed["relationship"].is_null());
    assert_eq!(changed["channels"]["entries"][0]["name"], "new name");
    let _ = engine.gateway("GUILD_DELETE", r#"{"id":"10"}"#);
    engine.action("state-only", "snapshot");
    assert!(snapshot()["guild"].is_null() && snapshot()["presence"].is_null());
    assert_eq!(snapshot()["channels"]["entries"], json!([]));
    let _ = engine.gateway("READY", r#"{"user":{"id":"3","username":"new"}}"#);
    // An old READY replay for one late plugin must never reset global state.
    engine.replay("state-only", "READY", r#"{"guilds":[{"id":"10"}]}"#);
    engine.action("state-only", "snapshot");
    let reset = snapshot();
    assert!(reset["user"].is_null() && reset["me"].is_null() && reset["guild"].is_null());
    assert_eq!(reset["info"]["counts"]["user"], 1);
    assert!(errors(&host, "state-only").is_empty());
}

#[test]
fn stopping_removes_every_hook_and_restarting_brings_them_back() {
    let (mut engine, host) = engine();
    let body = r#"ctx.gateway.intercept("MESSAGE_CREATE", m => ({ ...m, seen: true })); ctx.http.onRequest("/x", () => false); ctx.ui.toast("on");"#;
    running(&mut engine, "p", body);
    engine.stop("p").unwrap();
    assert_eq!(engine.gateway("MESSAGE_CREATE", "{}"), Outcome::Pass);
    assert_eq!(engine.request(r#"{"method":"GET","path":"/x","query":{},"body":null}"#), Outcome::Pass);
    engine.start("p").unwrap();
    assert_eq!(parse(engine.gateway("MESSAGE_CREATE", "{}"))["seen"], true);
    assert_eq!(host.toasts().len(), 2);
}

#[test]
fn a_throwing_stop_still_removes_the_hooks() {
    let (mut engine, _) = engine();
    let source = r#"export default definePlugin({
        name: "Bad stop", description: "x", authors: [], permissions: ["gateway"],
        start(ctx) { ctx.gateway.intercept("A", () => null); },
        stop() { throw new Error("nope"); }
    });"#;
    engine.load("badstop", source).unwrap();
    engine.start("badstop").unwrap();
    assert!(engine.stop("badstop").unwrap_err().to_string().contains("nope"));
    assert_eq!(engine.gateway("A", "{}"), Outcome::Pass);
}

#[test]
fn the_thread_answers_and_late_counts_as_unchanged() {
    let host = StandIn::new();
    let engine = EngineThread::spawn(host.clone(), Options::default()).unwrap();
    engine.load("t".into(), plugin(r#"ctx.gateway.intercept("A", () => ({ a: 1 })); ctx.gateway.intercept("SLOW", () => { for (;;) {} });"#)).unwrap();
    engine.start("t".into()).unwrap();
    assert_eq!(engine.gateway("A".into(), "{}".into()), Outcome::Replace(r#"{"a":1}"#.into()));
    assert_eq!(engine.gateway("SLOW".into(), "{}".into()), Outcome::Pass);
    assert_eq!(engine.request(r#"{"method":"GET","path":"/","query":{},"body":null}"#.into()), Outcome::Pass);
}

#[test]
fn wants_follow_subscriptions_and_clear_on_stop() {
    let (mut engine, _) = engine();
    let wants = engine.wants();
    assert!(!wants.event("MESSAGE_CREATE") && !wants.requests() && !wants.responses());
    running(&mut engine, "w", r#"ctx.gateway.on("MESSAGE_CREATE", () => {}); ctx.http.onRequest("/x", () => {});"#);
    assert!(wants.event("MESSAGE_CREATE") && wants.requests());
    assert!(!wants.event("TYPING_START") && !wants.responses());
    running(&mut engine, "v", r#"ctx.gateway.intercept("TYPING_START", () => null);"#);
    engine.stop("w").unwrap();
    assert!(!wants.event("MESSAGE_CREATE") && !wants.requests());
    assert!(wants.event("TYPING_START"), "another plugin's subscription stays");
    engine.unload("v").unwrap();
    assert!(!wants.event("TYPING_START"));
}

#[test]
fn the_thread_shares_wants() {
    let engine = EngineThread::spawn(StandIn::new(), Options::default()).unwrap();
    assert!(!engine.wants().event("A"));
    engine.load("t".into(), plugin(r#"ctx.gateway.on("A", () => {});"#)).unwrap();
    engine.start("t".into()).unwrap();
    assert!(engine.wants().event("A"));
    assert_eq!(engine.plugins().len(), 1);
    engine.stop("t".into()).unwrap();
    assert!(!engine.wants().event("A"));
}

#[test]
fn retype_turns_an_event_into_another_and_ends_the_intercepts() {
    let (mut engine, host) = engine();
    running(&mut engine, "keeper", r#"ctx.gateway.intercept("MESSAGE_DELETE", d => ctx.gateway.retype("MESSAGE_UPDATE", { id: d.id, content: "kept" }));"#);
    running(&mut engine, "later", r#"ctx.gateway.intercept("MESSAGE_DELETE", () => { ctx.log.info("not reached"); });"#);
    running(&mut engine, "watcher", r#"ctx.gateway.on("MESSAGE_UPDATE", d => ctx.log.info("saw " + d.content));"#);
    match engine.gateway("MESSAGE_DELETE", r#"{"id":"1"}"#) {
        Outcome::Retype { event, payload } => {
            assert_eq!(event, "MESSAGE_UPDATE");
            assert_eq!(serde_json::from_str::<Value>(&payload).unwrap(), json!({ "id": "1", "content": "kept" }));
        }
        other => panic!("expected a retype, got {other:?}"),
    }
    let lines: Vec<String> = host.logs().into_iter().map(|line| line.message).collect();
    assert_eq!(lines, ["saw kept"]);
}

#[test]
fn retype_wants_an_event_name_and_cant_be_forged() {
    let (mut engine, host) = engine();
    running(&mut engine, "bad", r#"ctx.gateway.intercept("A", () => ctx.gateway.retype("not an event", {}));"#);
    assert_eq!(engine.gateway("A", "{}"), Outcome::Pass);
    assert!(errors(&host, "bad").iter().any(|error| error.contains("isn't a gateway event name")));
    running(&mut engine, "forger", r#"ctx.gateway.intercept("B", () => "\u0001X\u0001{}");"#);
    assert_eq!(engine.gateway("B", "{}"), Outcome::Replace(r#""\u0001X\u0001{}""#.into()));
}

#[test]
fn me_is_whoever_the_host_says_is_signed_in() {
    let (mut engine, host) = engine();
    running(&mut engine, "who", r#"ctx.gateway.on("A", () => ctx.log.info(JSON.stringify(ctx.discord.me())));"#);
    engine.gateway("A", "{}");
    host.sign_in(r#"{"id":"42","username":"rootpoi"}"#);
    engine.gateway("A", "{}");
    let lines: Vec<String> = host.logs().into_iter().map(|line| line.message).collect();
    assert_eq!(lines, ["null", r#"{"id":"42","username":"rootpoi"}"#]);
}

#[test]
fn timers_fire_when_due_repeat_and_go_away_on_stop() {
    let (mut engine, host) = engine();
    running(
        &mut engine,
        "t",
        r#"
        let ticks = 0;
        setTimeout((a, b) => ctx.storage.set("once", a + b), 0, 1, 2);
        const cancelled = setTimeout(() => ctx.storage.set("cancelled", true), 0);
        clearTimeout(cancelled);
        const every = setInterval(() => { ticks++; ctx.storage.set("ticks", ticks); if (ticks === 3) clearInterval(every); }, 10);
        setTimeout(() => ctx.storage.set("late", true), 60000);
        "#,
    );
    assert!(engine.next_timer().is_some());
    let until = Instant::now() + Duration::from_secs(2);
    while Instant::now() < until && host.stored("t", Area::Data).is_none_or(|data| !data.contains("\"ticks\":3")) {
        std::thread::sleep(Duration::from_millis(5));
        engine.run_timers();
    }
    let data: Value = serde_json::from_str(&host.stored("t", Area::Data).unwrap()).unwrap();
    assert_eq!((data["once"].clone(), data["ticks"].clone(), data.get("cancelled")), (json!(3), json!(3), None));
    std::thread::sleep(Duration::from_millis(30));
    engine.run_timers();
    assert_eq!(serde_json::from_str::<Value>(&host.stored("t", Area::Data).unwrap()).unwrap()["ticks"], json!(3), "a cleared interval stops");
    assert!(engine.next_timer().is_some(), "the late one still waits");
    engine.stop("t").unwrap();
    assert_eq!(engine.next_timer(), None, "stopping drops the plugin's timers");
    assert!(errors(&host, "t").is_empty(), "{:?}", errors(&host, "t"));
}

#[test]
fn the_thread_runs_timers_by_itself() {
    let host = StandIn::new();
    let thread = EngineThread::spawn(host.clone(), Options::default()).unwrap();
    thread.load("t".into(), plugin(r#"setTimeout(() => ctx.storage.set("fired", true), 20);"#)).unwrap();
    thread.start("t".into()).unwrap();
    let until = Instant::now() + Duration::from_secs(2);
    while Instant::now() < until && host.stored("t", Area::Data).is_none() {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(host.stored("t", Area::Data).as_deref(), Some(r#"{"fired":true}"#));
}

#[test]
fn pets_show_through_the_host_and_go_with_the_plugin() {
    let (mut engine, host) = engine();
    running(&mut engine, "p", r#"ctx.ui.pet({ id: "a" }); const second = ctx.ui.pet({ id: "b" }); second(); second();"#);
    let pets = host.pets();
    assert_eq!(pets, vec![("p".to_owned(), r#"{"id":"a"}"#.to_owned())], "disposed once, the second is gone");
    engine.stop("p").unwrap();
    assert!(host.pets().is_empty(), "stopping takes the rest away");
}

#[test]
fn replay_reaches_only_that_plugins_listeners() {
    let (mut engine, host) = engine();
    running(&mut engine, "late", r#"ctx.gateway.on("READY", ready => ctx.storage.set("me", ready.user.id));"#);
    running(&mut engine, "other", r#"ctx.gateway.on("READY", () => ctx.storage.set("saw", true));"#);
    engine.replay("late", "READY", r#"{"user":{"id":"1"}}"#);
    engine.replay("missing", "READY", "{}");
    assert_eq!(host.stored("late", Area::Data).as_deref(), Some(r#"{"me":"1"}"#));
    assert_eq!(host.stored("other", Area::Data), None);
}

#[test]
fn plugins_have_url_and_base64() {
    let (mut engine, host) = engine();
    running(
        &mut engine,
        "web",
        r#"
        const url = new URL("HTTPS://Example.COM:443/a/./b/../c?x=1&y=a+b#top");
        url.searchParams.set("z", "q r");
        const relative = new URL("../d?k=v", "https://h.test/one/two/three");
        let bad = false;
        try { new URL("not a url"); } catch { bad = true; }
        ctx.storage.set("out", {
            href: url.href, host: url.host, hostname: url.hostname, path: url.pathname, y: url.searchParams.get("y"),
            relative: relative.href, bad, data: new URL("data:text/plain,hi").protocol,
            canParse: URL.canParse("https://ok.test"), b64: btoa("hello"), back: atob("aGVsbG8="),
            params: new URLSearchParams({ a: "1", b: "x y" }).toString()
        });
        "#,
    );
    let out: Value = serde_json::from_str(&host.stored("web", Area::Data).unwrap()).unwrap();
    assert_eq!(out["out"]["href"], "https://example.com/a/c?x=1&y=a+b&z=q+r#top");
    assert_eq!((out["out"]["host"].as_str(), out["out"]["path"].as_str(), out["out"]["y"].as_str()), (Some("example.com"), Some("/a/c"), Some("a b")));
    assert_eq!(out["out"]["relative"], "https://h.test/one/d?k=v", "as browsers resolve it");
    assert_eq!((out["out"]["bad"].clone(), out["out"]["data"].clone(), out["out"]["canParse"].clone()), (json!(true), json!("data:"), json!(true)));
    assert_eq!((out["out"]["b64"].as_str(), out["out"]["back"].as_str()), (Some("aGVsbG8="), Some("hello")));
    assert_eq!(out["out"]["params"], "a=1&b=x+y");
    assert!(errors(&host, "web").is_empty());
}

#[test]
fn text_commands_fill_their_options_and_make_the_message() {
    let (mut engine, _) = engine();
    running(
        &mut engine,
        "c",
        r#"
        ctx.commands.register({ name: "shout", description: "", options: [{ name: "times", type: "number" }, { name: "text", type: "string", required: true }],
            execute: (args, where) => `${args.text.toUpperCase()}${"!".repeat(args.times ?? 1)} in ${where.channelId}` });
        ctx.commands.register({ name: "quiet", description: "", execute: () => undefined });
        "#,
    );
    assert_eq!(engine.command_text("/shout 3 hello there", r#"{"channelId":"9"}"#).as_deref(), Some("HELLO THERE!!! in 9"));
    assert_eq!(engine.command_text("/shout", r#"{"channelId":"9"}"#), None, "a required option missing sends the text as typed");
    assert_eq!(engine.command_text("/nobody hi", "{}"), None);
    assert_eq!(engine.command_text("/quiet", "{}"), None, "nothing made, nothing replaced");
}

#[test]
fn fetch_answers_reach_the_plugin_and_stop_rejects_the_rest() {
    let (mut engine, host) = engine();
    running(
        &mut engine,
        "f",
        r#"
        ctx.net.fetch("https://api.example/x", { method: "POST", headers: { "Content-Type": "application/json" }, body: "{}" })
            .then(response => response.json()).then(json => ctx.storage.set("got", json.value)).catch(error => ctx.storage.set("error", String(error)));
        ctx.net.fetch("https://api.example/y").then(() => ctx.storage.set("late", true));
        "#,
    );
    let fetches = host.fetches();
    assert_eq!(fetches.len(), 2);
    let request: Value = serde_json::from_str(&fetches[0].2).unwrap();
    assert_eq!((request["url"].as_str(), request["method"].as_str(), request["body"].as_str()), (Some("https://api.example/x"), Some("POST"), Some("{}")));
    engine.fetched("f", fetches[0].1, 200, r#"{"value":42}"#, "");
    assert_eq!(host.stored("f", Area::Data).as_deref(), Some(r#"{"got":42}"#));
    engine.stop("f").unwrap();
    engine.fetched("f", fetches[1].1, 200, "{}", "");
    assert!(!host.stored("f", Area::Data).unwrap().contains("late"), "a stopped plugin gets no answers");
    assert!(errors(&host, "f").is_empty(), "{:?}", errors(&host, "f"));
}

#[test]
fn keys_titles_and_links_go_through_the_host_and_come_back_on_stop() {
    let (mut engine, host) = engine();
    running(&mut engine, "k", r#"ctx.ui.blockKey("f1"); ctx.ui.setTitle("Endcord"); ctx.ui.open("https://example.com");"#);
    assert_eq!((host.held(), host.title(), host.opened()), (vec!["F1".to_owned()], "Endcord".to_owned(), vec!["https://example.com".to_owned()]));
    engine.stop("k").unwrap();
    assert_eq!((host.held().len(), host.title()), (0, String::new()), "stopping lets the key go and gives the title back");
}

#[test]
fn failed_storage_writes_leave_the_previous_value_readable() {
    let (mut engine, host) = engine();
    running(
        &mut engine,
        "notes",
        r#"
        ctx.storage.set("key", 1);
        ctx.gateway.on("A", () => {
            for (const change of [() => ctx.storage.set("key", 2), () => ctx.storage.delete("key")]) {
                try { change(); } catch (_) { ctx.ui.toast(String(ctx.storage.get("key"))); }
            }
        });
    "#,
    );
    host.fail_writes(true);
    engine.gateway("A", "{}");
    assert_eq!(host.toasts().into_iter().map(|(_, text)| text).collect::<Vec<_>>(), ["1", "1"]);
    assert_eq!(host.stored("notes", Area::Data).as_deref(), Some(r#"{"key":1}"#));
}

#[test]
fn unreadable_settings_do_not_get_replaced_by_defaults() {
    let (mut engine, host) = engine();
    let source = r#"export default definePlugin({
        name: "Notes", description: "Notes", authors: [], start() {},
        settings: { title: { type: "string", default: "New", description: "Title" } }
    });"#;
    engine.load("notes", source).unwrap();
    engine.set_setting("notes", "title", r#""Saved""#).unwrap();
    host.fail_reads(true);
    assert!(engine.set_setting("notes", "title", r#""Other""#).is_err());
    host.fail_reads(false);
    assert_eq!(host.stored("notes", Area::Settings).as_deref(), Some(r#"{"title":"Saved"}"#));
}

#[test]
fn message_menu_items_belong_to_the_plugin_while_it_runs() {
    let (mut engine, host) = engine();
    running(
        &mut engine,
        "menu",
        r#"
        const remove = ctx.ui.messageMenu("Copy ID", message => ctx.ui.copy(message.id));
        ctx.ui.messageMenu("Wrong channel", message => ctx.ui.copy(message.channelId));
        ctx.gateway.on("PING", () => remove());
    "#,
    );
    assert_eq!(host.menu_items(), [("menu".into(), "menu:0".into(), "Copy ID".into()), ("menu".into(), "menu:1".into(), "Wrong channel".into())]);
    assert_eq!(engine.action_data("menu", "menu:0", r#"{"id":"42","channelId":"7"}"#), None);
    assert_eq!(engine.action_data("menu", "menu:1", r#"{"id":"42","channelId":"7"}"#), None);
    assert_eq!(host.copied(), ["42", "7"]);
    engine.gateway("PING", "{}");
    assert_eq!(host.menu_items(), [("menu".into(), "menu:1".into(), "Wrong channel".into())], "the disposer takes one away");
    engine.stop("menu").unwrap();
    assert!(host.menu_items().is_empty(), "the rest go when the plugin stops");
}

#[test]
fn scoped_context_menu_ignores_other_channels_and_old_registrations() {
    let (mut engine, host) = engine();
    running(
        &mut engine,
        "scoped-menu",
        r#"
        ctx.ui.contextMenu("message", {label: "Only here", channels: ["7"]}, message => ctx.ui.copy(message.id));
        ctx.storage.set("unsupported", ctx.ui.contextMenu("user", {label: "Never"}, () => {}) === null);
    "#,
    );
    let old = host.menu_items()[0].1.clone();
    engine.action_data("scoped-menu", &old, r#"{"id":"42","channelId":"8"}"#);
    assert!(host.copied().is_empty());
    engine.action_data("scoped-menu", &old, r#"{"id":"42","channelId":"7"}"#);
    assert_eq!(host.copied(), ["42"]);
    assert_eq!(host.stored("scoped-menu", Area::Data).as_deref(), Some(r#"{"unsupported":true}"#));
    engine.stop("scoped-menu").unwrap();
    engine.start("scoped-menu").unwrap();
    let new = host.menu_items()[0].1.clone();
    assert_ne!(old, new);
    engine.action_data("scoped-menu", &old, r#"{"id":"43","channelId":"7"}"#);
    assert_eq!(host.copied(), ["42"]);
    engine.action_data("scoped-menu", &new, r#"{"id":"43","channelId":"7"}"#);
    assert_eq!(host.copied(), ["42", "43"]);
}
