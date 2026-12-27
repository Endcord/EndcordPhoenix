//! The built-ins that change what you send, and the text commands, run in the engine against the stand-in client.

use std::sync::Arc;

use endcord_common::BUILTIN;
use endcord_runtime::{Engine, Level, Options, Outcome, StandIn};
use serde_json::{Value, json};

fn with(ids: &[&str]) -> (Engine, Arc<StandIn>) {
    let host = StandIn::new();
    host.sign_in(r#"{"id":"1","username":"me"}"#);
    let mut engine = Engine::new(host.clone(), Options::default()).unwrap();
    for id in ids {
        let source = BUILTIN.iter().find(|builtin| builtin.id == *id).unwrap_or_else(|| panic!("{id} is built in")).source;
        engine.load(id, source).unwrap_or_else(|error| panic!("{id}: {error}"));
        engine.start(id).unwrap_or_else(|error| panic!("{id}: {error}"));
    }
    (engine, host)
}

/// What a message is sent as, if a plugin changed it
fn send(engine: &mut Engine, channel: &str, content: &str) -> Option<String> {
    let request = json!({ "method": "POST", "path": format!("/channels/{channel}/messages"), "query": {}, "body": { "content": content } });
    match engine.request(&request.to_string()) {
        Outcome::Replace(json) => serde_json::from_str::<Value>(&json).unwrap()["body"]["content"].as_str().map(str::to_owned),
        _ => None,
    }
}

/// What an edited message is saved as, if a plugin changed it
fn edit(engine: &mut Engine, channel: &str, message: &str, content: &str) -> Option<String> {
    let request = json!({
        "method": "PATCH",
        "path": format!("/channels/{channel}/messages/{message}"),
        "query": {},
        "body": { "content": content }
    });
    match engine.request(&request.to_string()) {
        Outcome::Replace(json) => serde_json::from_str::<Value>(&json).unwrap()["body"]["content"].as_str().map(str::to_owned),
        _ => None,
    }
}

fn command(engine: &mut Engine, text: &str) -> Option<String> {
    engine.command_text(text, r#"{"channelId":"5"}"#)
}

fn no_errors(host: &StandIn) {
    let errors: Vec<_> = host.logs().into_iter().filter(|line| line.level == Level::Error).collect();
    assert!(errors.is_empty(), "{errors:#?}");
}

#[test]
fn text_commands_make_their_messages() {
    let ids =
        ["bold-text", "clap-text", "leet-text", "reverse-text", "space-out", "starify", "vibe-check", "color-text", "calculator", "ship-calc", "google-that"];
    let (mut engine, host) = with(&ids);
    assert_eq!(command(&mut engine, "/bold Hi 2").as_deref(), Some("𝐇𝐢 𝟐"));
    assert_eq!(command(&mut engine, "/clap put claps here").as_deref(), Some("put 👏 claps 👏 here"));
    assert_eq!(command(&mut engine, "/leet leet speak").as_deref(), Some("1337 5p34k"));
    assert_eq!(command(&mut engine, "/reverse abc").as_deref(), Some("cba"));
    assert_eq!(command(&mut engine, "/spaceout ab c").as_deref(), Some("a b   c"));
    assert_eq!(command(&mut engine, "/starify hi").as_deref(), Some("✦ﾟ｡⋆ hi ⋆｡ﾟ✦"));
    assert!(command(&mut engine, "/vibe").is_some_and(|vibe| vibe.chars().count() > 10));
    let colored = command(&mut engine, "/color red navy bold hello\nthere").unwrap();
    assert_eq!(colored, "```ansi\n\u{1b}[1;31;40mhello\u{1b}[0m\n\u{1b}[1;31;40mthere\u{1b}[0m\n```");
    assert_eq!(command(&mut engine, "/color purple hi"), None, "an unknown colour sends the text as typed");
    assert_eq!(command(&mut engine, "/calc (2 + 3) * 4").as_deref(), Some("`(2 + 3) * 4` = **20**"));
    assert_eq!(command(&mut engine, "/calc alert(1)"), None);
    assert!(host.toasts().iter().any(|(_, text)| text.contains("Only numbers")));
    let ship = command(&mut engine, "/ship Alice Bob").unwrap();
    assert_eq!(
        ship,
        command(&mut engine, "/ship bob alice").unwrap().replace("**bob**", "**Alice**").replace("**alice**", "**Bob**"),
        "the same pair, the same score"
    );
    assert_eq!(command(&mut engine, "/googlethat rust lang").as_deref(), Some("https://www.google.com/search?q=rust%20lang"));
    no_errors(&host);
}

#[test]
fn outgoing_text_plugins_change_what_is_sent() {
    let (mut engine, host) = with(&["auto-vaporwave"]);
    assert_eq!(send(&mut engine, "5", "hi you").as_deref(), Some("ｈｉ\u{3000}ｙｏｕ"));
    no_errors(&host);

    let (mut engine, _) = with(&["write-upper-case"]);
    assert_eq!(send(&mut engine, "5", "hello. world? ok then! https x").as_deref(), Some("Hello. World? ok then! https x"));

    let (mut engine, _) = with(&["unindent"]);
    assert_eq!(send(&mut engine, "5", "```js\n    a\n      b\n```").as_deref(), Some("```js\na\n  b\n```"));
    assert_eq!(send(&mut engine, "5", "`  inline`"), None);

    let (mut engine, host) = with(&["zero-width-sanitizer"]);
    assert_eq!(send(&mut engine, "5", "hi\u{200b}there\u{feff}").as_deref(), Some("hithere"));
    assert!(host.toasts().iter().any(|(_, text)| text.contains("Removed invisible characters")));

    let (mut engine, _) = with(&["signature"]);
    assert_eq!(send(&mut engine, "5", "yo").as_deref(), Some("yo\n> a chronic discord user"));

    let (mut engine, _) = with(&["embedded-urls"]);
    assert_eq!(
        send(&mut engine, "5", "look https://x.com/a/status/1?s=2 and https://ok.test/").as_deref(),
        Some("look https://www.fxtwitter.com/a/status/1?s=2 and https://ok.test/")
    );

    let (mut engine, _) = with(&["normalize-message-links"]);
    assert_eq!(send(&mut engine, "5", "https://canary.discord.com/channels/1/2/3").as_deref(), Some("https://discord.com/channels/1/2/3"));

    let (mut engine, _) = with(&["at-someone"]);
    engine.gateway("GUILD_CREATE", &json!({ "id": "9", "channels": [{ "id": "5" }], "members": [{ "user": { "id": "77" } }] }).to_string());
    assert_eq!(send(&mut engine, "5", "hey @someone").as_deref(), Some("hey <@77>"));
}

#[test]
fn outgoing_text_plugins_change_what_is_edited() {
    let (mut engine, host) = with(&["zero-width-sanitizer"]);
    assert_eq!(edit(&mut engine, "5", "99", "hi\u{200b}there\u{feff}").as_deref(), Some("hithere"));
    assert!(host.toasts().iter().any(|(_, text)| text.contains("Removed invisible characters")));
    set_value(&mut engine, "zero-width-sanitizer", "sanitizeEdits", json!(false));
    assert_eq!(edit(&mut engine, "5", "99", "hi\u{200b}there"), None, "the edit setting turns it off");
    assert_eq!(send(&mut engine, "5", "hi\u{200b}there").as_deref(), Some("hithere"), "new messages still clean");
    no_errors(&host);

    let (mut engine, host) = with(&["polish-wording"]);
    assert_eq!(edit(&mut engine, "5", "99", "dont do that, Im busy").as_deref(), Some("don't do that, I'm busy"));
    assert_eq!(send(&mut engine, "5", "dont do that").as_deref(), Some("don't do that"));
    no_errors(&host);

    let (mut engine, _) = with(&["auto-vaporwave"]);
    assert_eq!(edit(&mut engine, "5", "99", "hi you").as_deref(), Some("ｈｉ\u{3000}ｙｏｕ"));

    let (mut engine, _) = with(&["write-upper-case"]);
    assert_eq!(edit(&mut engine, "5", "99", "hello. world?").as_deref(), Some("Hello. World?"));

    let (mut engine, _) = with(&["text-replace"]);
    set_value(&mut engine, "text-replace", "stringRules", json!("brb => be right back"));
    assert_eq!(edit(&mut engine, "5", "99", "brb").as_deref(), Some("be right back"));

    let (mut engine, _) = with(&["normalize-message-links"]);
    assert_eq!(edit(&mut engine, "5", "99", "https://canary.discord.com/channels/1/2/3").as_deref(), Some("https://discord.com/channels/1/2/3"));

    let (mut engine, _) = with(&["embedded-urls"]);
    assert_eq!(edit(&mut engine, "5", "99", "look https://x.com/a/status/1").as_deref(), Some("look https://www.fxtwitter.com/a/status/1"));

    let (mut engine, _) = with(&["send-timestamps"]);
    assert!(edit(&mut engine, "5", "99", "meet at `18:30`").is_some_and(|text| text.starts_with("meet at <t:")));

    let (mut engine, _) = with(&["unindent"]);
    assert_eq!(edit(&mut engine, "5", "99", "```js\n    a\n      b\n```").as_deref(), Some("```js\na\n  b\n```"));

    let (mut engine, _) = with(&["at-someone"]);
    engine.gateway("GUILD_CREATE", &json!({ "id": "9", "channels": [{ "id": "5" }], "members": [{ "user": { "id": "77" } }] }).to_string());
    assert_eq!(edit(&mut engine, "5", "99", "hey @someone").as_deref(), Some("hey <@77>"));
}

fn set_value(engine: &mut Engine, id: &str, key: &str, value: Value) {
    engine.set_setting(id, key, &value.to_string()).unwrap();
}

#[test]
fn secret_guard_holds_a_secret_back_once() {
    let (mut engine, host) = with(&["secret-guard"]);
    let token = concat!("here MTA5ODc2NTQzMjEwOTg3NjU0", ".", "GhIjKl", ".", "abcdefghijklmnopqrstuvwxyz0123456789AB");
    assert_eq!(send(&mut engine, "5", token).as_deref(), Some(""), "nothing goes out");
    assert!(host.toasts().iter().any(|(_, text)| text.contains("a Discord token")));
    assert_eq!(send(&mut engine, "5", token), None, "sent again, it goes");
    assert_eq!(send(&mut engine, "5", "my password: hunter22").as_deref(), Some(""));
    assert_eq!(send(&mut engine, "5", "card 4242 4242 4242 4242").as_deref(), Some(""));
    assert_eq!(send(&mut engine, "5", "an id 123456789012345678 and 2026"), None);
    no_errors(&host);
}

#[test]
fn clear_urls_cleans_links_you_send_by_the_clearurls_rules() {
    let (mut engine, host) = with(&["clear-urls"]);
    let fetches = host.fetches();
    assert!(fetches[0].2.contains("ClearURLs/Rules"), "the rules are fetched");
    let rules = json!({ "providers": { "globalRules": { "urlPattern": ".*", "rules": ["utm_[a-z]+", "fbclid"] } } });
    engine.fetched("clear-urls", fetches[0].1, 200, &rules.to_string(), "");
    assert_eq!(send(&mut engine, "5", "see https://ex.test/p?id=1&utm_source=a&fbclid=x.").as_deref(), Some("see https://ex.test/p?id=1."));
    let message = json!({ "id": "1", "channel_id": "5", "content": "https://ex.test/?gclid=3&k=v", "author": { "id": "2" }, "embeds": [] });
    let Outcome::Replace(json) = engine.gateway("MESSAGE_CREATE", &message.to_string()) else { panic!("received links are cleaned too") };
    assert_eq!(serde_json::from_str::<Value>(&json).unwrap()["content"], "https://ex.test/?k=v");
    no_errors(&host);
}

#[test]
fn remind_me_holds_the_command_back_and_keeps_the_reminder() {
    let (mut engine, host) = with(&["remind-me"]);
    let before = std::time::Instant::now();
    assert_eq!(send(&mut engine, "5", "/remindme 5 m stretch your legs").as_deref(), Some(""), "the command isn't sent");
    assert_eq!(host.toasts().last().unwrap().1, "I'll remind you about \"stretch your legs\" in 5 minutes");
    let stored = host.stored("remind-me", endcord_runtime::Area::Data).unwrap();
    assert!(stored.contains("stretch your legs") && stored.contains("\"channelId\":\"5\""), "{stored}");
    let due = engine.next_timer().expect("a timer waits for it");
    let wait = due.duration_since(before).as_secs();
    assert!((290..=301).contains(&wait), "due in about five minutes, not {wait} s");

    assert_eq!(send(&mut engine, "5", "/remindme soon"), Some(String::new()));
    assert!(host.toasts().last().unwrap().1.starts_with("Write it as /remindme"));
    assert_eq!(send(&mut engine, "5", "/remindme 0 h nothing"), Some(String::new()));
    assert_eq!(host.toasts().last().unwrap().1, "Give a positive amount of time");
    assert_eq!(send(&mut engine, "5", "remind me later"), None, "plain messages go as they are");
    no_errors(&host);
}

#[test]
fn more_commands_make_text() {
    let (mut engine, host) = with(&["more-commands"]);
    assert_eq!(command(&mut engine, "/mock hello there").as_deref(), Some("hElLo tHeRe"));
    assert_eq!(command(&mut engine, "/morse sos me").as_deref(), Some("... --- ... / -- ."));
    assert_eq!(command(&mut engine, "/morse ... --- ...").as_deref(), Some("Sos"));
    assert_eq!(command(&mut engine, "/rolldice 1").as_deref(), Some("You rolled a 1!"));
    assert_eq!(command(&mut engine, "/randomnumber 3 3").as_deref(), Some("Random number between 3 and 3: 3"));
    assert!(command(&mut engine, "/choose tea, coffee").is_some_and(|text| text == "I choose: tea" || text == "I choose: coffee"));
    assert_eq!(command(&mut engine, "/smug fine").as_deref(), Some("fine ಠ_ಠ"));
    assert_eq!(command(&mut engine, "/freaky hi").as_deref(), Some("𝓱𝓲"));
    assert_eq!(command(&mut engine, "/slap a fish").as_deref(), Some("<@1> slaps a fish around a bit with a large trout"));
    assert!(command(&mut engine, "/uwuify hello world").is_some_and(|text| text.starts_with("hewwo wowwd ")));
    assert_eq!(send(&mut engine, "5", "hello"), None, "messages go as they are until uwuEveryMessage is on");
    engine.set_setting("more-commands", "uwuEveryMessage", "true").unwrap();
    assert!(send(&mut engine, "5", "hello").is_some_and(|text| text.starts_with("hewwo ")));
    no_errors(&host);
}

#[test]
fn custom_commands_are_made_used_and_deleted() {
    let (mut engine, host) = with(&["custom-commands"]);
    assert_eq!(send(&mut engine, "5", "/tags create hi Hello {{name=there}}!").as_deref(), Some(""), "managing tags sends nothing");
    assert_eq!(host.toasts().last().unwrap().1, "Made /hi");
    assert_eq!(command(&mut engine, "/hi").as_deref(), Some("Hello there!"));
    assert_eq!(command(&mut engine, "/hi Ada").as_deref(), Some("Hello Ada!"));
    send(&mut engine, "5", "/tags create sig line one\nline two");
    assert_eq!(command(&mut engine, "/sig").as_deref(), Some("line one\nline two"));
    send(&mut engine, "5", "/tags list");
    assert_eq!(host.toasts().last().unwrap().1, "Your tags: /hi, /sig");
    send(&mut engine, "5", "/tags delete hi");
    assert_eq!(host.toasts().last().unwrap().1, "Deleted /hi");
    assert_eq!(command(&mut engine, "/hi"), None, "gone");
    send(&mut engine, "5", "/tags create bad!name x");
    assert!(host.toasts().last().unwrap().1.starts_with("Write it as /tags create"));
    assert!(host.stored("custom-commands", endcord_runtime::Area::Data).unwrap().contains("line one"));
    no_errors(&host);

    // The next start brings the tags back
    let mut again = Engine::new(host.clone(), Options::default()).unwrap();
    let source = BUILTIN.iter().find(|builtin| builtin.id == "custom-commands").unwrap().source;
    again.load("custom-commands", source).unwrap();
    again.start("custom-commands").unwrap();
    assert_eq!(command(&mut again, "/sig").as_deref(), Some("line one\nline two"));
}

#[test]
fn polish_wording_fixes_what_its_settings_say() {
    let (mut engine, host) = with(&["polish-wording"]);
    assert_eq!(send(&mut engine, "5", "dont do that, Im busy").as_deref(), Some("don't do that, I'm busy"), "apostrophes, on by default");
    assert_eq!(send(&mut engine, "5", "all good here"), None);
    engine.set_setting("polish-wording", "fixCapitalization", "true").unwrap();
    engine.set_setting("polish-wording", "fixPunctuation", "true").unwrap();
    assert_eq!(send(&mut engine, "5", "hi there. i think so\nsee https://ex.test/a").as_deref(), Some("Hi there. I think so.\nSee https://ex.test/a"));
    assert_eq!(send(&mut engine, "5", "use `npm i` now").as_deref(), Some("Use `npm i` now."), "code stays as typed");
    engine.set_setting("polish-wording", "expandContractions", "true").unwrap();
    assert_eq!(send(&mut engine, "5", "Dont stop").as_deref(), Some("Do not stop."));
    engine.set_setting("polish-wording", "quickDisable", "true").unwrap();
    assert_eq!(send(&mut engine, "5", "dont stop"), None);
    no_errors(&host);
}

#[test]
fn plugins_that_rewrite_text_leave_commands_links_and_emoji_alone() {
    let (mut engine, host) = with(&["more-commands", "remind-me", "polish-wording"]);
    engine.set_setting("more-commands", "uwuEveryMessage", "true").unwrap();
    assert_eq!(send(&mut engine, "5", "/remindme 5 m buy milk").as_deref(), Some(""), "the reminder is held back, not uwuified and sent");
    let sent = send(&mut engine, "5", "look <:lol:123456789012345678> https://ex.test/really").unwrap();
    assert!(sent.starts_with("wook <:lol:123456789012345678> https://ex.test/really "), "{sent}");

    let (mut engine, host2) = with(&["polish-wording"]);
    assert_eq!(send(&mut engine, "5", "I feel ill, see https://x.test/im/a <:dont:1>"), None, "a real word, a link and an emoji");
    assert_eq!(send(&mut engine, "5", "im fine").as_deref(), Some("i'm fine"));

    let (mut engine, host3) = with(&["custom-commands"]);
    send(&mut engine, "5", "/tags create tags x");
    assert!(host3.toasts().last().unwrap().1.contains("can't be called tags"));
    no_errors(&host);
    no_errors(&host2);
    no_errors(&host3);
}

fn set(engine: &mut Engine, id: &str, key: &str, value: Value) {
    engine.set_setting(id, key, &value.to_string()).unwrap();
}

fn event(engine: &mut Engine, name: &str, payload: Value) -> Outcome {
    engine.gateway(name, &payload.to_string())
}

fn changed(outcome: Outcome) -> Value {
    match outcome {
        Outcome::Replace(json) => serde_json::from_str(&json).unwrap(),
        other => panic!("expected a change, got {other:?}"),
    }
}

#[test]
fn silent_message_prefixes_the_command_text() {
    let (mut engine, host) = with(&["silent-message"]);
    assert_eq!(command(&mut engine, "/silent hello there").as_deref(), Some("@silent hello there"));
    assert_eq!(command(&mut engine, "/silent @silent already quiet").as_deref(), Some("@silent already quiet"));
    no_errors(&host);
}

#[test]
fn sticker_blocker_strips_listed_stickers() {
    let (mut engine, host) = with(&["sticker-blocker"]);
    let sticker = |id: &str| json!({ "id": id, "name": format!("sticker{id}"), "format_type": 1 });
    let message = |id: &str, stickers: Vec<Value>| {
        json!({
            "id": id, "channel_id": "100", "guild_id": "200", "content": "", "type": 0,
            "author": { "id": "2", "username": "friend" }, "attachments": [], "embeds": [],
            "sticker_items": stickers
        })
    };
    assert!(matches!(event(&mut engine, "MESSAGE_CREATE", message("1", vec![sticker("10")])), Outcome::Pass));
    set(&mut engine, "sticker-blocker", "blockedStickers", json!("10, 11"));

    assert!(matches!(event(&mut engine, "MESSAGE_CREATE", message("2", vec![sticker("10")])), Outcome::Drop), "a sticker-only message goes");
    let mixed = changed(event(&mut engine, "MESSAGE_CREATE", message("3", vec![sticker("10"), sticker("12")])));
    assert_eq!(mixed["sticker_items"].as_array().unwrap().len(), 1);
    assert_eq!(mixed["sticker_items"][0]["id"], "12");
    let mut with_text = message("4", vec![sticker("11")]);
    with_text["content"] = json!("look");
    let kept = changed(event(&mut engine, "MESSAGE_CREATE", with_text));
    assert_eq!(kept["sticker_items"], json!([]));
    assert_eq!(kept["content"], "look");
    let update = changed(event(&mut engine, "MESSAGE_UPDATE", message("5", vec![sticker("10"), sticker("13")])));
    assert_eq!(update["sticker_items"].as_array().unwrap().len(), 1);
    no_errors(&host);
}

#[test]
fn client_side_block_hides_messages_replies_and_typing() {
    let (mut engine, host) = with(&["client-side-block"]);
    set(&mut engine, "client-side-block", "usersToBlock", json!("2, 3"));
    let message = |id: &str, author: &str, content: &str| {
        json!({
            "id": id, "channel_id": "100", "guild_id": "200", "content": content, "type": 0,
            "author": { "id": author, "username": format!("user{author}") }, "attachments": [], "embeds": []
        })
    };
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", message("1", "2", "hi")), Outcome::Drop);
    assert!(matches!(event(&mut engine, "MESSAGE_CREATE", message("2", "4", "visible")), Outcome::Pass));

    let update = event(&mut engine, "MESSAGE_UPDATE", message("1", "2", "edited"));
    match update {
        Outcome::Retype { event, payload } => {
            assert_eq!(event, "MESSAGE_DELETE");
            let payload: Value = serde_json::from_str(&payload).unwrap();
            assert_eq!(payload["id"], "1");
        }
        other => panic!("expected a delete, got {other:?}"),
    }

    let mut reply = message("3", "4", "<@2>");
    reply["message_reference"] = json!({ "message_id": "1", "channel_id": "100" });
    reply["referenced_message"] = message("1", "2", "hi");
    let cleaned = changed(event(&mut engine, "MESSAGE_CREATE", reply));
    assert!(cleaned.get("message_reference").is_none() && cleaned.get("referenced_message").is_none());
    assert_eq!(cleaned["content"], "<@2>");

    assert_eq!(event(&mut engine, "TYPING_START", json!({ "channel_id": "100", "guild_id": "200", "user_id": "2" })), Outcome::Drop);
    assert!(matches!(event(&mut engine, "TYPING_START", json!({ "channel_id": "100", "guild_id": "200", "user_id": "4" })), Outcome::Pass));

    set(&mut engine, "client-side-block", "guildBlackList", json!("200"));
    assert!(matches!(event(&mut engine, "MESSAGE_CREATE", message("4", "2", "back")), Outcome::Pass), "server is exempt");
    assert!(matches!(event(&mut engine, "TYPING_START", json!({ "channel_id": "100", "guild_id": "200", "user_id": "2" })), Outcome::Pass));

    set(&mut engine, "client-side-block", "guildBlackList", json!(""));
    set(&mut engine, "client-side-block", "guildWhiteList", json!("201"));
    assert!(matches!(event(&mut engine, "MESSAGE_CREATE", message("5", "2", "other")), Outcome::Pass), "only listed servers are filtered");
    set(&mut engine, "client-side-block", "hideTyping", json!(false));
    set(&mut engine, "client-side-block", "guildWhiteList", json!("200"));
    assert!(matches!(event(&mut engine, "TYPING_START", json!({ "channel_id": "100", "guild_id": "200", "user_id": "2" })), Outcome::Pass));
    no_errors(&host);
}
