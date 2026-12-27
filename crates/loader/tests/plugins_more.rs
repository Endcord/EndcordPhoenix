//! More built-ins against the stand-in client: files, keys, the title, profiles, and messages both ways.

use std::sync::Arc;

use endcord_common::BUILTIN;
use endcord_runtime::{ApiResponse, Engine, Level, Options, Outcome, StandIn};
use serde_json::{Value, json};

fn with(ids: &[&str]) -> (Engine, Arc<StandIn>) {
    let host = StandIn::new();
    host.sign_in(r#"{"id":"1","username":"me","global_name":"Me"}"#);
    let mut engine = Engine::new(host.clone(), Options::default()).unwrap();
    for id in ids {
        let source = BUILTIN.iter().find(|builtin| builtin.id == *id).unwrap_or_else(|| panic!("{id} is built in")).source;
        engine.load(id, source).unwrap_or_else(|error| panic!("{id}: {error}"));
        engine.start(id).unwrap_or_else(|error| panic!("{id}: {error}"));
    }
    (engine, host)
}

fn set(engine: &mut Engine, id: &str, key: &str, value: Value) {
    engine.set_setting(id, key, &value.to_string()).unwrap();
}

fn changed(outcome: Outcome) -> Value {
    match outcome {
        Outcome::Replace(json) => serde_json::from_str(&json).unwrap(),
        other => panic!("expected a change, got {other:?}"),
    }
}

fn event(engine: &mut Engine, name: &str, payload: Value) -> Outcome {
    engine.gateway(name, &payload.to_string())
}

/// What a message is sent as, if a plugin changed it
fn send(engine: &mut Engine, content: &str) -> Option<String> {
    let request = json!({ "method": "POST", "path": "/channels/5/messages", "query": {}, "body": { "content": content } });
    match engine.request(&request.to_string()) {
        Outcome::Replace(json) => serde_json::from_str::<Value>(&json).unwrap()["body"]["content"].as_str().map(str::to_owned),
        _ => None,
    }
}

fn received(engine: &mut Engine, content: &str) -> Option<String> {
    let message = json!({
        "id": "900", "channel_id": "100", "guild_id": "200", "content": content, "type": 0,
        "author": { "id": "2", "username": "friend", "global_name": "Friend" }, "mentions": [], "attachments": [], "embeds": []
    });
    match event(engine, "MESSAGE_CREATE", message) {
        Outcome::Replace(json) => serde_json::from_str::<Value>(&json).unwrap()["content"].as_str().map(str::to_owned),
        _ => None,
    }
}

fn profile(engine: &mut Engine, user: &str, user_profile: Value) -> Outcome {
    let response = json!({
        "status": 200,
        "body": { "user": { "id": user, "username": "someone" }, "user_profile": user_profile, "badges": [] },
        "request": { "method": "GET", "path": format!("/users/{user}/profile") }
    });
    engine.response(&response.to_string())
}

fn no_errors(host: &StandIn) {
    let errors: Vec<_> = host.logs().into_iter().filter(|line| line.level == Level::Error).collect();
    assert!(errors.is_empty(), "{errors:#?}");
}

#[test]
fn files_go_out_under_another_name() {
    let (mut engine, host) = with(&["anonymise-file-names"]);
    let rename = |engine: &mut Engine, name: &str| match event(engine, "@send:ATTACHMENT", json!({ "filename": name, "uploaded_filename": "abc/x" })) {
        Outcome::Replace(json) => Some(serde_json::from_str::<Value>(&json).unwrap()["filename"].as_str().unwrap().to_owned()),
        _ => None,
    };
    let random = rename(&mut engine, "holiday photo.png").unwrap();
    assert!(random.len() == 11 && random.ends_with(".png") && random[..7].chars().all(|c| "0123456789bdfhjkmnpqrstvwxz".contains(c)), "{random}");
    assert!(rename(&mut engine, "backup.tar.gz").unwrap().ends_with(".tar.gz"), "a .tar.* extension stays whole");
    assert_eq!(rename(&mut engine, "README").unwrap().len(), 7, "no extension");
    set(&mut engine, "anonymise-file-names", "method", json!(1));
    assert_eq!(rename(&mut engine, "me.jpeg").as_deref(), Some("image.jpeg"));
    set(&mut engine, "anonymise-file-names", "method", json!(2));
    let stamped = rename(&mut engine, "me.jpeg").unwrap();
    assert!(stamped.ends_with(".jpeg") && stamped.trim_end_matches(".jpeg").parse::<u64>().unwrap() > 1_700_000_000_000);
    set(&mut engine, "anonymise-file-names", "anonymiseByDefault", json!(false));
    assert_eq!(rename(&mut engine, "me.jpeg"), None);
    no_errors(&host);
}

#[test]
fn f1_is_held_back_while_no_f1_runs() {
    let (mut engine, host) = with(&["no-f1"]);
    assert_eq!(host.held(), ["F1"]);
    engine.stop("no-f1").unwrap();
    assert!(host.held().is_empty(), "given back when it stops");
}

#[test]
fn the_window_title_is_yours() {
    let (mut engine, host) = with(&["title"]);
    assert_eq!(host.title(), "Endcord");
    set(&mut engine, "title", "title", json!("My Discord"));
    assert_eq!(host.title(), "My Discord");
    engine.stop("title").unwrap();
    assert_eq!(host.title(), "", "Discord's own title back");
}

#[test]
fn files_in_age_restricted_channels_arrive_as_spoilers() {
    let (mut engine, host) = with(&["blur-nsfw"]);
    event(&mut engine, "GUILD_CREATE", json!({ "id": "200", "channels": [{ "id": "100", "name": "nsfw", "nsfw": true }, { "id": "101", "name": "general" }] }));
    let post = |channel: &str| {
        json!({ "id": "9", "channel_id": channel, "guild_id": "200", "content": "", "author": { "id": "2" },
                "attachments": [{ "id": "7", "filename": "cat.png", "url": "https://cdn.example/cat.png" }, { "id": "8", "filename": "SPOILER_dog.png", "flags": 4 }] })
    };
    let out = changed(event(&mut engine, "MESSAGE_CREATE", post("100")));
    assert_eq!(out["attachments"][0]["filename"], "SPOILER_cat.png");
    assert_eq!(out["attachments"][0]["flags"], 8);
    assert_eq!((out["attachments"][1]["filename"].clone(), out["attachments"][1]["flags"].clone()), (json!("SPOILER_dog.png"), json!(12)));
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", post("101")), Outcome::Pass);
    event(&mut engine, "THREAD_CREATE", json!({ "id": "102", "parent_id": "100", "guild_id": "200" }));
    assert!(matches!(event(&mut engine, "MESSAGE_CREATE", post("102")), Outcome::Replace(_)), "a thread in it too");
    event(&mut engine, "CHANNEL_UPDATE", json!({ "id": "100", "name": "nsfw", "nsfw": false }));
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", post("100")), Outcome::Pass, "not age-restricted any more");
    no_errors(&host);
}

#[test]
fn other_peoples_profile_themes_go_away() {
    let (mut engine, host) = with(&["no-profile-themes"]);
    let out = changed(profile(&mut engine, "2", json!({ "bio": "hi", "theme_colors": [1, 2] })));
    assert_eq!(out["body"]["user_profile"]["theme_colors"], Value::Null);
    assert_eq!(out["body"]["user_profile"]["bio"], "hi");
    assert_eq!(profile(&mut engine, "1", json!({ "theme_colors": [1, 2] })), Outcome::Pass, "yours stays");
    assert_eq!(profile(&mut engine, "2", json!({ "bio": "plain" })), Outcome::Pass);
    no_errors(&host);
}

#[test]
fn colours_hidden_in_a_bio_become_its_theme() {
    let (mut engine, host) = with(&["fake-profile-themes"]);
    set(&mut engine, "fake-profile-themes", "primary", json!("red"));
    engine.action("fake-profile-themes", "copy");
    assert!(host.copied().is_empty(), "not a colour");
    set(&mut engine, "fake-profile-themes", "primary", json!("#ff0000"));
    set(&mut engine, "fake-profile-themes", "accent", json!("00ff00"));
    engine.action("fake-profile-themes", "copy");
    let hidden = host.copied()[0].clone();
    let expected: String = std::iter::once(' ').chain("[#ff0000,#00ff00]".chars().map(|c| char::from_u32(c as u32 + 0xe0000).unwrap())).collect();
    assert_eq!(hidden, expected, "Endcord's 3y3 text");
    let out = changed(profile(&mut engine, "2", json!({ "bio": format!("about me{hidden}") })));
    assert_eq!(out["body"]["user_profile"]["theme_colors"], json!([0xff0000, 0x00ff00]));
    assert_eq!(out["body"]["premium_type"], 2);
    assert_eq!(profile(&mut engine, "2", json!({ "bio": format!("x{hidden}"), "theme_colors": [5, 6] })), Outcome::Pass, "Nitro colours first");
    set(&mut engine, "fake-profile-themes", "nitroFirst", json!(false));
    assert_eq!(
        changed(profile(&mut engine, "2", json!({ "bio": format!("x{hidden}"), "theme_colors": [5, 6] })))["body"]["user_profile"]["theme_colors"],
        json!([0xff0000, 0x00ff00])
    );
    no_errors(&host);
}

#[test]
fn tone_indicators_are_spelled_out() {
    let (mut engine, host) = with(&["tone-indicators"]);
    assert_eq!(received(&mut engine, "that was a joke /j").as_deref(), Some("that was a joke /j (Joking)"));
    assert_eq!(received(&mut engine, "/SRS question, /gq!").as_deref(), Some("/SRS (Serious) question, /gq (Genuine Question)!"));
    assert_eq!(received(&mut engine, "s/find/replace"), None, "not sed");
    assert_eq!(received(&mut engine, "`/j` in code"), None);
    assert_eq!(received(&mut engine, "/jk"), None);
    set(&mut engine, "tone-indicators", "customIndicators", json!("jk=Just Kidding; srs=Super Serious"));
    assert_eq!(received(&mut engine, "/jk /srs").as_deref(), Some("/jk (Just Kidding) /srs (Super Serious)"));
    set(&mut engine, "tone-indicators", "prefix", json!("*"));
    assert_eq!(received(&mut engine, "ok *j").as_deref(), Some("ok *j (Joking)"));
    no_errors(&host);
}

#[test]
fn usernames_show_next_to_nicknames() {
    let (mut engine, host) = with(&["show-me-your-name"]);
    event(&mut engine, "READY", json!({ "relationships": [{ "id": "3", "type": 1, "nickname": "Buddy" }] }));
    let post = |author: Value, nick: Option<&str>| json!({ "id": "9", "channel_id": "100", "guild_id": "200", "content": "hi", "author": author, "member": { "nick": nick, "roles": [] } });
    let friend = json!({ "id": "2", "username": "friend", "global_name": "Friend" });
    let nick = |outcome: Outcome| changed(outcome)["member"]["nick"].as_str().unwrap().to_owned();
    assert_eq!(nick(event(&mut engine, "MESSAGE_CREATE", post(friend.clone(), Some("Nicky")))), "friend Nicky");
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", post(friend.clone(), None)), Outcome::Pass, "Friend is friend");
    set(&mut engine, "show-me-your-name", "mode", json!("nick-user"));
    assert_eq!(nick(event(&mut engine, "MESSAGE_CREATE", post(friend.clone(), Some("Nicky")))), "Nicky friend");
    set(&mut engine, "show-me-your-name", "mode", json!("user"));
    assert_eq!(nick(event(&mut engine, "MESSAGE_CREATE", post(friend.clone(), Some("Nicky")))), "friend");
    set(&mut engine, "show-me-your-name", "mode", json!("user-nick"));
    set(&mut engine, "show-me-your-name", "displayNames", json!(true));
    assert_eq!(nick(event(&mut engine, "MESSAGE_CREATE", post(friend.clone(), Some("Nicky")))), "Friend Nicky");
    set(&mut engine, "show-me-your-name", "displayNames", json!(false));
    let pal = json!({ "id": "3", "username": "pal" });
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", post(pal.clone(), None)), Outcome::Pass, "friend nicknames are for DMs by default");
    set(&mut engine, "show-me-your-name", "friendNicknames", json!("always"));
    assert_eq!(nick(event(&mut engine, "MESSAGE_CREATE", post(pal.clone(), Some("Server")))), "pal Buddy");
    set(&mut engine, "show-me-your-name", "friendNicknames", json!("fallback"));
    assert_eq!(nick(event(&mut engine, "MESSAGE_CREATE", post(pal.clone(), Some("Server")))), "pal Server");
    assert_eq!(nick(event(&mut engine, "MESSAGE_CREATE", post(pal, None))), "pal Buddy");
    let dm = json!({ "id": "9", "channel_id": "400", "content": "hi", "author": friend });
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", dm), Outcome::Pass, "DMs keep Phoenix's names");
    no_errors(&host);
}

#[test]
fn text_replace_rules_change_what_you_send() {
    let (mut engine, host) = with(&["text-replace"]);
    assert_eq!(send(&mut engine, "brb"), None, "no rules yet");
    set(&mut engine, "text-replace", "stringRules", json!("brb => be right back ;; idk => I don't know => ?"));
    assert_eq!(send(&mut engine, "brb, idk").as_deref(), Some("be right back, idk"), "idk only with a question mark");
    assert_eq!(send(&mut engine, "idk?").as_deref(), Some("I don't know?"));
    set(&mut engine, "text-replace", "regexRules", json!("/(\\d+)c\\b/g => $1°C"));
    assert_eq!(send(&mut engine, "it is 20c, then 25c").as_deref(), Some("it is 20°C, then 25°C"));
    set(&mut engine, "text-replace", "stringRules", json!(r#"[{"find":"hi","replace":"hello\\nthere","onlyIfIncludes":""}]"#));
    assert_eq!(send(&mut engine, "hi").as_deref(), Some("hello\nthere"), "Endcord's rules as JSON, \\n as a new line");
    set(&mut engine, "text-replace", "regexRules", json!("/(unclosed/ => x"));
    send(&mut engine, "anything");
    assert!(host.logs().iter().any(|line| line.message.contains("Invalid regex")));
}

#[test]
fn times_in_backticks_become_timestamps() {
    let (mut engine, host) = with(&["send-timestamps"]);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let sent = send(&mut engine, "meet at `18:30` or `6:30 PM`").unwrap();
    let stamps: Vec<i64> = sent.split("<t:").skip(1).map(|part| part.split(':').next().unwrap().parse().unwrap()).collect();
    assert_eq!(stamps.len(), 2, "{sent}");
    assert_eq!(stamps[0], stamps[1], "18:30 is 6:30 PM");
    assert!(stamps[0] > now && stamps[0] <= now + 86400 && stamps[0] % 60 == 0, "the next 18:30");
    assert!(sent.starts_with("meet at <t:") && sent.ends_with(":t>"));
    assert_eq!(send(&mut engine, "`25:00` and 18:30"), None, "not a time, or not in backticks");
    let made = engine.command_text("/timestamp 2026-12-24 18:00 R", r#"{"channelId":"5"}"#).unwrap();
    let at: i64 = made.trim_start_matches("<t:").trim_end_matches(":R>").parse().unwrap();
    assert!((at - 1798135200).abs() <= 14 * 3600, "18:00 on the 24th in your own time zone: {made}");
    assert!(engine.command_text("/timestamp 2026-12-24", r#"{"channelId":"5"}"#).unwrap().ends_with('>'));
    assert_eq!(engine.command_text("/timestamp next week", r#"{"channelId":"5"}"#), None);
    set(&mut engine, "send-timestamps", "replaceMessageContents", json!(false));
    assert_eq!(send(&mut engine, "`18:30`"), None);
    no_errors(&host);
}

#[test]
fn encrypted_messages_match_endcords_and_read_back() {
    // Made by Endcord's own EncryptedMessage (technique 5, then 399)
    let endcord = "\u{200b}\u{200c}\u{200d}bc7f78a4\u{2465}5543\u{2469}91b9cbc23261a66d\u{2463}b854\u{2467}9f3c0a\u{2467}3f\u{246a}f6a708\u{2461}0b5c09\u{2465}053da8\u{2461}";
    let (mut engine, host) = with(&["encrypted-message"]);
    assert_eq!(send(&mut engine, "hello there, çağrı 🔐"), None, "off by default");
    set(&mut engine, "encrypted-message", "encrypt", json!(true));
    set(&mut engine, "encrypted-message", "technique", json!(5));
    assert_eq!(send(&mut engine, "hello there, çağrı 🔐").as_deref(), Some(endcord));
    set(&mut engine, "encrypted-message", "technique", json!(399));
    assert_eq!(send(&mut engine, "x").as_deref(), Some("\u{200b}\u{200c}\u{200d}59a4a8cc"));
    assert_eq!(received(&mut engine, endcord).as_deref(), Some(format!("{endcord}\nhello there, çağrı 🔐\n-# (decoded, not secure, technique 5)").as_str()));
    assert_eq!(received(&mut engine, "\u{200b}\u{200c}\u{200d}zz"), None, "not one of ours");
    let long = "a".repeat(1500);
    assert_eq!(send(&mut engine, &long).as_deref(), Some(""), "too long: held back");
    assert!(host.toasts().iter().any(|(_, text)| text.contains("too long to obfuscate")));
    set(&mut engine, "encrypted-message", "decryptIncoming", json!(false));
    assert_eq!(received(&mut engine, endcord), None);
    no_errors(&host);

    let (mut engine, _) = with(&["encrypted-message", "zero-width-sanitizer"]);
    set(&mut engine, "encrypted-message", "encrypt", json!(true));
    set(&mut engine, "encrypted-message", "technique", json!(5));
    assert_eq!(send(&mut engine, "hello there, çağrı 🔐").as_deref(), Some(endcord), "ZeroWidthSanitizer leaves the mark");
    set(&mut engine, "encrypted-message", "encrypt", json!(false));
    assert_eq!(send(&mut engine, "\u{200b}\u{200c}\u{200d}hi").as_deref(), Some("hi"), "but not a mark with nothing encrypted after it");
}

#[test]
fn links_pretending_to_be_other_sites_are_pointed_out() {
    let (mut engine, host) = with(&["suspicious-links"]);
    let warning = |engine: &mut Engine, content: &str| received(engine, content).map(|out| out[content.len()..].to_owned());
    assert_eq!(
        warning(&mut engine, "free nitro https://discord-gift.com/claim").as_deref(),
        Some("\n-# Suspicious link: discord-gift.com uses the name of discord.com, but it isn't discord.com.")
    );
    assert_eq!(
        warning(&mut engine, "https://dlscord.com/x").as_deref(),
        Some("\n-# Suspicious link: dlscord.com looks like discord.com, but it's a different site.")
    );
    assert_eq!(
        warning(&mut engine, "https://xn--dscord-pvf.com").as_deref(),
        Some("\n-# Suspicious link: xn--dscord-pvf.com is spelled with letters from another alphabet to look like discord.com.")
    );
    assert_eq!(
        warning(&mut engine, "https://d\u{456}scord.com").as_deref(),
        Some("\n-# Suspicious link: d\u{456}scord.com is spelled with letters from another alphabet to look like discord.com.")
    );
    assert_eq!(
        warning(&mut engine, "https://discord.com.evil.example/").as_deref(),
        Some("\n-# Suspicious link: discord.com.evil.example looks like discord.com, but it's a different site.")
    );
    assert_eq!(
        warning(&mut engine, "[discord.com](https://evil.example/login)").as_deref(),
        Some("\n-# Suspicious link: The link says discord.com but goes to evil.example.")
    );
    assert_eq!(
        warning(&mut engine, "https://discord.com@evil.example/").as_deref(),
        Some("\n-# Suspicious link: The link starts with discord.com but goes to evil.example.")
    );
    for fine in
        ["https://discord.com/channels/1/2", "https://www.steamgifts.com", "https://discord.ru", "https://finance.example", "no links", "https://github.io/x"]
    {
        assert_eq!(received(&mut engine, fine), None, "{fine}");
    }
    let two = received(&mut engine, "https://dlscord.com https://paypa1.com https://steamcommunlty.com").unwrap();
    assert_eq!(two.matches("-# Suspicious link:").count(), 2, "two at most");
    no_errors(&host);
}

#[test]
fn global_badges_show_on_profiles_with_their_pictures() {
    let (mut engine, host) = with(&["global-badges"]);
    let fetches = host.fetches();
    assert_eq!(fetches.len(), 1);
    let (plugin, request, json) = fetches[0].clone();
    assert_eq!(serde_json::from_str::<Value>(&json).unwrap()["url"], "https://badges.equicord.org/users");
    let list = json!({ "users": { "2": [
        { "tooltip": "Aero Contributor", "badge": "https://badges.example/aero.png", "mod": "aero" },
        { "tooltip": "Vencord thing", "badge": "https://badges.example/v.png", "mod": "vencord" },
        { "tooltip": "Reviewer", "badge": "https://badges.example/r.png", "mod": "reviewdb" },
        { "tooltip": "Plain http", "badge": "http://badges.example/p.png", "mod": "nekocord" }
    ] } });
    engine.fetched(&plugin, request, 200, &list.to_string(), "");
    let out = changed(profile(&mut engine, "2", json!({ "bio": "hi" })));
    let badges = out["body"]["badges"].as_array().unwrap();
    let descriptions: Vec<&str> = badges.iter().map(|badge| badge["description"].as_str().unwrap()).collect();
    assert_eq!(descriptions, ["Aero - Aero Contributor", "ReviewDB - Reviewer"], "Endcord's own mods are left out, and a picture must be https");
    let images = host.images();
    assert_eq!(
        badges[0]["icon"].as_str().unwrap(),
        images.iter().find(|(url, _)| url == "https://badges.example/aero.png").unwrap().1,
        "the picture's stand-in"
    );
    assert_eq!(profile(&mut engine, "3", json!({})), Outcome::Pass, "nobody else has any");
    set(&mut engine, "global-badges", "showPrefix", json!(false));
    set(&mut engine, "global-badges", "showSuffix", json!(true));
    set(&mut engine, "global-badges", "showAero", json!(false));
    let out = changed(profile(&mut engine, "2", json!({})));
    assert_eq!(out["body"]["badges"][0]["description"], "Reviewer - ReviewDB");
    assert_eq!(out["body"]["badges"].as_array().unwrap().len(), 1);
    engine.action("global-badges", "refetch");
    assert_eq!(host.fetches().len(), 2);
    let (plugin, request, _) = host.fetches()[1].clone();
    engine.fetched(&plugin, request, 200, r#"{"users":{}}"#, "");
    assert!(host.toasts().iter().any(|(_, text)| text == "Global badges refetched"));
    engine.stop("global-badges").unwrap();
    assert!(host.images().is_empty(), "its pictures go when it stops");
    no_errors(&host);
}

#[test]
fn global_badges_keep_the_previous_list_and_back_off_after_failures() {
    use std::time::{Duration, Instant};

    let (mut engine, host) = with(&["global-badges"]);
    let id = "global-badges";
    engine.action(id, "refetch");
    assert_eq!(host.fetches().len(), 1, "an in-flight refresh isn't duplicated");
    let (plugin, request, _) = host.fetches()[0].clone();
    engine.fetched(&plugin, request, 200, r#"{"users":{"2":[{"tooltip":"Badge","badge":"https://badges.example/b.png","mod":"aero"}]}}"#, "");
    set(&mut engine, id, "refreshMinutes", json!(15));
    let delay = || Duration::from_secs(15 * 60);
    assert!(engine.next_timer().unwrap().saturating_duration_since(Instant::now()) <= delay());

    for (attempt, body) in [(0, r#"{"users":[]}"#), (1, r#"{"users":null}"#)] {
        engine.action(id, "refetch");
        let (plugin, request, _) = host.fetches().last().unwrap().clone();
        engine.fetched(&plugin, request, 200, body, "");
        assert!(matches!(profile(&mut engine, "2", json!({})), Outcome::Replace(_)));
        let wait = engine.next_timer().unwrap().saturating_duration_since(Instant::now());
        let target = Duration::from_secs(60 * (1 << attempt));
        assert!(wait <= target && wait > target - Duration::from_secs(5), "retry delay: {wait:?}");
    }
    engine.action(id, "refetch");
    let (plugin, request, _) = host.fetches().last().unwrap().clone();
    engine.fetched(&plugin, request, 200, r#"{"users":{}}"#, "");
    assert_eq!(profile(&mut engine, "2", json!({})), Outcome::Pass);
    assert!(engine.next_timer().unwrap().saturating_duration_since(Instant::now()) > delay() - Duration::from_secs(5));
    no_errors(&host);
}

#[test]
fn custom_profile_pictures_come_from_discords_cdn() {
    let (mut engine, host) = with(&["custom-profile"]);
    set(&mut engine, "custom-profile", "avatar", json!("https://evil.example/me.png"));
    assert_eq!(host.images().len(), 1, "any picture shows to you, as in Endcord");
    engine.action("custom-profile", "share");
    assert!(host.copied().is_empty(), "but only Discord's CDN goes to others, so there is nothing to share yet");
    assert!(host.toasts().last().unwrap().1.contains("cdn.discordapp.com"));
    let picture = "https://cdn.discordapp.com/attachments/1/2/me.png";
    set(&mut engine, "custom-profile", "avatar", json!(picture));
    set(&mut engine, "custom-profile", "banner", json!("https://media.discordapp.net/attachments/1/2/banner.gif"));
    let images = host.images();
    let key = &images.iter().find(|(url, _)| url == picture).unwrap().1;
    let overrides = host.overrides();
    let (_, mine) = overrides.iter().rev().find(|(user, _)| user == "@me").unwrap();
    let mine: Value = serde_json::from_str(mine).unwrap();
    assert_eq!(mine["avatar"].as_str(), Some(key.as_str()));
    assert!(mine["banner"].as_str().unwrap().starts_with("ecec"));
    let out = changed(profile(&mut engine, "1", json!({ "bio": "real" })));
    assert_eq!(out["body"]["user_profile"]["banner"], mine["banner"]);
    engine.action("custom-profile", "share");
    let shared: Value = serde_json::from_str(host.copied().last().unwrap().strip_prefix("ecp1 ").unwrap()).unwrap();
    assert_eq!(shared["avatar"], picture);
    assert_eq!(shared["banner"], "https://media.discordapp.net/attachments/1/2/banner.gif");
}

#[test]
fn translate_sends_translated_and_reads_the_last_message() {
    let (mut engine, host) = with(&["translate"]);
    assert!(engine.wants().slow_requests(), "the client waits longer for its messages");
    assert_eq!(send(&mut engine, "hello"), None, "Auto-Translate is off by default");
    set(&mut engine, "translate", "autoTranslate", json!(true));
    set(&mut engine, "translate", "sentOutput", json!("tr"));
    host.answer_fetch("https://translate.googleapis.com/translate_a/single?", 200, r#"[[["merhaba dünya","hello world",null,null,10]],null,"en"]"#);
    assert_eq!(send(&mut engine, "hello world").as_deref(), Some("merhaba dünya"));
    let (_, number, request) = host.fetches().last().unwrap().clone();
    assert_eq!(number, 0, "answered right away");
    let url = serde_json::from_str::<Value>(&request).unwrap()["url"].as_str().unwrap().to_owned();
    assert!(url.contains("sl=auto") && url.contains("tl=tr") && url.contains("q=hello+world"), "{url}");

    // Google answering an error: sent as written, with a notification
    let (mut engine, host) = with(&["translate"]);
    set(&mut engine, "translate", "autoTranslate", json!(true));
    host.answer_fetch("https://translate.googleapis.com/", 500, "nope");
    assert_eq!(send(&mut engine, "hello"), None);
    assert!(host.toasts().iter().any(|(_, text)| text.contains("went as written")));

    // The last message in the channel you're in, translated on request
    let (mut engine, host) = with(&["translate"]);
    engine.action("translate", "last");
    assert!(host.toasts().last().unwrap().1.starts_with("No message to translate yet"));
    host.set_current_channel("100");
    received(&mut engine, "hola amigo");
    engine.action("translate", "last");
    let (plugin, number, request) = host.fetches().last().unwrap().clone();
    assert!(serde_json::from_str::<Value>(&request).unwrap()["url"].as_str().unwrap().contains("q=hola+amigo"));
    engine.fetched(&plugin, number, 200, r#"[[["hello friend","hola amigo",null,null,10]],null,"es"]"#, "");
    assert_eq!(host.copied().last().unwrap(), "hello friend");
    assert_eq!(host.toasts().last().unwrap().1, "Translated from es: hello friend");
    no_errors(&host);
}

#[test]
fn your_own_encrypted_message_shows_its_text_in_a_card_not_in_its_text() {
    let endcord = "\u{200b}\u{200c}\u{200d}bc7f78a4\u{2465}5543\u{2469}91b9cbc23261a66d\u{2463}b854\u{2467}9f3c0a\u{2467}3f\u{246a}f6a708\u{2461}0b5c09\u{2465}053da8\u{2461}";
    let (mut engine, host) = with(&["encrypted-message"]);
    let mine = json!({ "id": "901", "channel_id": "100", "content": endcord, "author": { "id": "1", "username": "me" }, "embeds": [] });
    let shown = changed(event(&mut engine, "MESSAGE_CREATE", mine));
    assert_eq!(shown["content"], endcord, "the text Discord puts in the edit box stays the ciphertext");
    assert_eq!(shown["embeds"][0]["description"], "hello there, çağrı 🔐");
    // A message that only starts like one, decided quickly enough for every technique
    let started = std::time::Instant::now();
    assert_eq!(received(&mut engine, &format!("\u{200b}\u{200c}\u{200d}{}", "ab".repeat(400))), None);
    assert!(started.elapsed() < std::time::Duration::from_millis(150), "{:?}", started.elapsed());
    no_errors(&host);
}

#[test]
fn messages_other_plugins_stop_stay_stopped_and_emoji_stay_whole() {
    let (mut engine, host) = with(&["secret-guard", "signature"]);
    // Discord tokens of accounts from before late 2015 (17-digit ids) count too
    let old = concat!("MTIzNDU2Nzg5MDEyMzQ1Njc", ".", "GAbCdE", ".", "abcdefghijklmnopqrstuvwxyz0123456789");
    assert_eq!(send(&mut engine, old).as_deref(), Some(""), "held back, and no signature sends it after all");
    assert!(host.toasts().last().unwrap().1.contains("a Discord token"));

    let (mut engine, _) = with(&["zero-width-sanitizer"]);
    assert_eq!(send(&mut engine, "\u{1f469}\u{200d}\u{1f4bb} hi"), None, "the joiner inside an emoji stays");
    assert_eq!(send(&mut engine, "h\u{200d}i \u{1f469}\u{200d}\u{1f4bb}").as_deref(), Some("hi \u{1f469}\u{200d}\u{1f4bb}"), "one between letters goes");

    let (mut engine, host) = with(&["write-upper-case", "id-translater"]);
    set(&mut engine, "write-upper-case", "blockedWords", json!(""));
    assert_eq!(send(&mut engine, "hello. there").as_deref(), Some("Hello. There"), "an empty list blocks nothing");
    set(&mut engine, "write-upper-case", "blockedWords", json!("hello,http"));
    assert_eq!(send(&mut engine, "hello. there").as_deref(), Some("hello. There"), "commas without spaces split too");
    set(&mut engine, "id-translater", "minIdLength", json!(20));
    set(&mut engine, "id-translater", "maxIdLength", json!(19));
    _ = received(&mut engine, "look at 123456789012345678901");
    no_errors(&host);
}

#[test]
fn a_profile_deleted_while_message_logger_is_on_goes_too() {
    let (mut engine, host) = with(&["custom-profile", "message-logger"]);
    set(&mut engine, "custom-profile", "showOthers", json!(true));
    let post = json!({
        "id": "70", "channel_id": "1575191153672986694", "guild_id": "1543323763695820942", "content": r#"ecp1 {"username":"gone_soon"}"#,
        "author": { "id": "7", "username": "o" }, "mentions": [], "attachments": [], "embeds": []
    });
    _ = event(&mut engine, "MESSAGE_CREATE", post);
    assert!(host.overrides().iter().any(|(user, _)| user == "7"));
    // MessageLogger turns the deletion into an edit; CustomProfile sees it among the intercepts, before that
    _ = event(&mut engine, "MESSAGE_DELETE", json!({ "id": "70", "channel_id": "1575191153672986694", "guild_id": "1543323763695820942" }));
    assert!(host.overrides().iter().all(|(user, _)| user != "7"), "the profile goes with its message");
    no_errors(&host);
}

/// Answers CustomProfile's newest mirror read with `mirror`
fn mirror(engine: &mut Engine, host: &StandIn, mirror: Value) {
    let (plugin, request, _) = host.fetches().last().expect("the mirror was asked for").clone();
    engine.fetched(&plugin, request, 200, &mirror.to_string(), "");
}

fn profile_post(id: &str, author: &str, content: &str) -> Value {
    json!({
        "id": id, "channel_id": "1575191153672986694", "guild_id": "1543323763695820942", "content": content,
        "author": { "id": author, "username": "someone" }, "mentions": [], "attachments": [], "embeds": []
    })
}

fn laid_over(host: &StandIn, user: &str) -> Option<Value> {
    host.overrides().into_iter().find(|(id, _)| id == user).map(|(_, fields)| serde_json::from_str(&fields).unwrap())
}

#[test]
fn the_profiles_mirror_follows_deletions_edits_and_size() {
    let (mut engine, host) = with(&["custom-profile"]);
    set(&mut engine, "custom-profile", "showOthers", json!(true));
    let channel = "1575191153672986694";
    // v1, then v2 live; v2 deleted while this computer was away: the copy has v1 as their newest, so v1 shows
    _ = event(&mut engine, "MESSAGE_CREATE", profile_post("400", "7", r#"ecp1 {"username":"v1"}"#));
    _ = event(&mut engine, "MESSAGE_CREATE", profile_post("500", "7", r#"ecp1 {"username":"v2"}"#));
    assert_eq!(laid_over(&host, "7").unwrap()["username"], "v2");
    set(&mut engine, "custom-profile", "mirror", json!("https://example.com/a.json"));
    mirror(
        &mut engine,
        &host,
        json!({ "version": 1, "channel": channel, "newest": "600", "profiles": [{ "author": "7", "message": "400", "content": r#"ecp1 {"username":"v1"}"# }] }),
    );
    assert_eq!(laid_over(&host, "7").unwrap()["username"], "v1", "the newer one was deleted");

    // The same message again with a fresh picture address: read again
    let with_picture = |expires: &str| {
        json!({ "version": 1, "channel": channel, "newest": "600", "profiles": [{
            "author": "7", "message": "400", "content": r#"ecp1 {"username":"v1","avatar":"att:a.png"}"#,
            "attachments": [{ "filename": "a.png", "url": format!("https://cdn.discordapp.com/attachments/1/2/a.png?ex={expires}") }]
        }] })
    };
    set(&mut engine, "custom-profile", "mirror", json!("https://example.com/b.json"));
    mirror(&mut engine, &host, with_picture("1"));
    set(&mut engine, "custom-profile", "mirror", json!("https://example.com/c.json"));
    mirror(&mut engine, &host, with_picture("2"));
    assert!(host.stored("custom-profile", endcord_runtime::Area::Data).unwrap().contains("ex=2"), "the fresh address is kept");

    // An empty copy while profiles are known is a broken copy: nothing goes
    set(&mut engine, "custom-profile", "mirror", json!("https://example.com/d.json"));
    mirror(&mut engine, &host, json!({ "version": 1, "channel": channel, "newest": "700", "profiles": [] }));
    assert!(laid_over(&host, "7").is_some());

    // A big copy is read a hundred at a time, each in its own call
    let many: Vec<Value> = (0..450)
        .map(|n| json!({ "author": format!("{}", 1000 + n), "message": format!("{}", 2000 + n), "content": format!(r#"ecp1 {{"username":"user{n}"}}"#) }))
        .collect();
    set(&mut engine, "custom-profile", "mirror", json!("https://example.com/e.json"));
    mirror(&mut engine, &host, json!({ "version": 1, "channel": channel, "newest": "3000", "profiles": many }));
    for _ in 0..10 {
        engine.run_timers();
    }
    assert_eq!(laid_over(&host, "1449").unwrap()["username"], "user449", "the last batch arrived");
    assert!(laid_over(&host, "7").is_none(), "no longer in the copy, and older than it: deleted");
    no_errors(&host);
}

#[test]
fn custom_profile_network_and_other_profiles_are_opt_in() {
    let (mut engine, host) = with(&["custom-profile"]);
    let _ = event(&mut engine, "READY", json!({"user":{"id":"1","username":"me"},"guilds":[{"id":"1543323763695820942"}]}));
    let _ = event(&mut engine, "MESSAGE_CREATE", profile_post("70", "7", r#"ecp1 {"username":"other"}"#));
    assert!(laid_over(&host, "7").is_none());
    engine.action("custom-profile", "refresh");
    assert!(host.api_calls().is_empty() && host.fetches().is_empty());
    set(&mut engine, "custom-profile", "bio", json!("hello"));
    engine.action("custom-profile", "share");
    assert!(host.api_calls().is_empty());
    assert!(host.copied().last().unwrap().starts_with("ecp1 "));
    host.answer("POST", endcord_runtime::PROFILES_ROUTE, ApiResponse { status: 201, body: json!({"id":"77"}) });
    set(&mut engine, "custom-profile", "allowDiscordApi", json!(true));
    engine.action("custom-profile", "share");
    assert_eq!(host.api_calls().len(), 1);
    assert_eq!(host.api_calls()[0].1.method, "POST");
}

#[test]
fn custom_profile_reads_the_profiles_channel_as_the_user() {
    let (mut engine, host) = with(&["custom-profile"]);
    let channel = "1575191153672986694";
    let page = json!([
        profile_post("600", "2", "just chatting"),
        profile_post("550", "7", r#"ecp1 {"username":"channel_seven"}"#),
        profile_post("520", "8", r#"ecp1 {"username":"newer_eight"}"#),
        profile_post("510", "9", r#"ecp1 {"username":"to be deleted later"}"#),
        profile_post("500", "8", r#"ecp1 {"username":"older_eight"}"#)
    ]);
    host.answer("GET", &format!("/channels/{channel}/messages?limit=100"), ApiResponse { status: 200, body: page });
    set(&mut engine, "custom-profile", "showOthers", json!(true));
    set(&mut engine, "custom-profile", "allowDiscordApi", json!(true));
    for _ in 0..8 {
        engine.run_jobs();
        engine.run_timers();
    }
    let calls = host.api_calls();
    assert_eq!(calls.last().unwrap().1.method, "GET");
    assert_eq!(calls.last().unwrap().1.path, format!("/channels/{channel}/messages?limit=100"));
    assert_eq!(laid_over(&host, "7").unwrap()["username"], "channel_seven");
    assert_eq!(laid_over(&host, "8").unwrap()["username"], "newer_eight", "the newest message from an author wins");
    assert_eq!(laid_over(&host, "9").unwrap()["username"], "to be deleted later");

    // A complete read without author 9 and with a newer channel message means their profile went away
    host.answer(
        "GET",
        &format!("/channels/{channel}/messages?limit=100"),
        ApiResponse {
            status: 200,
            body: json!([
                profile_post("700", "2", "newer chatter"),
                profile_post("550", "7", r#"ecp1 {"username":"channel_seven"}"#),
                profile_post("520", "8", r#"ecp1 {"username":"newer_eight"}"#)
            ]),
        },
    );
    engine.action("custom-profile", "refresh");
    for _ in 0..8 {
        engine.run_jobs();
        engine.run_timers();
    }
    assert!(laid_over(&host, "9").is_none(), "gone from the channel");
    assert_eq!(laid_over(&host, "7").unwrap()["username"], "channel_seven");
    no_errors(&host);
}

#[test]
fn custom_profile_pages_through_the_profiles_channel() {
    let (mut engine, host) = with(&["custom-profile"]);
    let channel = "1575191153672986694";
    let mut first: Vec<Value> = (0..100).map(|index| profile_post(&(2000 - index).to_string(), "2", &format!("chatter {index}"))).collect();
    first[1]["author"]["id"] = json!("7");
    first[1]["content"] = json!(r#"ecp1 {"username":"first_page"}"#);
    let second = json!([profile_post("1000", "2", "older chatter"), profile_post("900", "8", r#"ecp1 {"username":"second_page"}"#)]);
    host.answer("GET", &format!("/channels/{channel}/messages?limit=100"), ApiResponse { status: 200, body: Value::Array(first) });
    host.answer("GET", &format!("/channels/{channel}/messages?limit=100&before=1901"), ApiResponse { status: 200, body: second });
    set(&mut engine, "custom-profile", "showOthers", json!(true));
    set(&mut engine, "custom-profile", "allowDiscordApi", json!(true));
    std::thread::sleep(std::time::Duration::from_millis(650));
    for _ in 0..12 {
        engine.run_jobs();
        engine.run_timers();
    }
    let paths: Vec<String> = host.api_calls().into_iter().map(|(_, request)| request.path).collect();
    assert_eq!(paths, vec![format!("/channels/{channel}/messages?limit=100"), format!("/channels/{channel}/messages?limit=100&before=1901")]);
    assert_eq!(laid_over(&host, "7").unwrap()["username"], "first_page");
    assert_eq!(laid_over(&host, "8").unwrap()["username"], "second_page");
    no_errors(&host);
}

#[test]
fn custom_profile_falls_back_to_the_mirror_when_the_channel_cannot_be_read() {
    let (mut engine, host) = with(&["custom-profile"]);
    set(&mut engine, "custom-profile", "mirror", json!("https://raw.githubusercontent.com/Endcord/Endcord/profiles-mirror/profiles.json"));
    set(&mut engine, "custom-profile", "showOthers", json!(true));
    set(&mut engine, "custom-profile", "allowDiscordApi", json!(true));
    for _ in 0..8 {
        engine.run_jobs();
        engine.run_timers();
    }
    let (_, _, url) = host.fetches().last().expect("the mirror is tried when the channel read fails").clone();
    assert!(url.contains("profiles-mirror/profiles.json"), "{url}");
    mirror(
        &mut engine,
        &host,
        json!({
            "version": 1, "channel": "1575191153672986694", "newest": "100",
            "profiles": [{ "author": "7", "message": "90", "content": r#"ecp1 {"username":"from_mirror"}"# }]
        }),
    );
    assert_eq!(laid_over(&host, "7").unwrap()["username"], "from_mirror");
    no_errors(&host);
}

#[test]
fn your_own_share_deleted_is_no_longer_counted_as_shared() {
    let (mut engine, host) = with(&["custom-profile"]);
    _ = event(&mut engine, "READY", json!({ "user": { "id": "1", "username": "me" }, "guilds": [{ "id": "1543323763695820942" }] }));
    set(&mut engine, "custom-profile", "bio", json!("hi"));
    let shared = engine.command_text("/shareprofile", r#"{"channel_id":"1575191153672986694"}"#).unwrap();
    _ = event(&mut engine, "MESSAGE_CREATE", profile_post("90", "1", &shared));
    set(&mut engine, "custom-profile", "bio", json!(""));
    _ = event(&mut engine, "MESSAGE_DELETE", json!({ "id": "90", "channel_id": "1575191153672986694" }));
    engine.action("custom-profile", "saved");
    assert_eq!(host.toasts().last().unwrap().1, "Saved.", "reset and taken back: nothing more to do");
    no_errors(&host);
}

#[test]
fn channel_details_uses_observed_state_without_requesting_data() {
    let (mut engine, host) = with(&["channel-details"]);
    let _ = event(&mut engine, "READY", json!({"guilds": [{"id":"200", "name":"Server", "channels":[{"id":"7", "name":"general", "type":0}]}]}));
    let key = host.menu_items()[0].1.clone();
    engine.action_data("channel-details", &key, r#"{"id":"42","channelId":"7"}"#);
    assert_eq!(host.toasts().last().unwrap().1, "general\nText\nServer\nID: 7");
    engine.action_data("channel-details", &key, r#"{"id":"42","channelId":"8"}"#);
    assert_eq!(host.toasts().last().unwrap().1, "Channel details haven't been observed yet.");
    assert!(host.api_calls().is_empty());
    no_errors(&host);
}

#[test]
fn copy_ids_adds_message_menu_rows_and_copies_them() {
    let (mut engine, host) = with(&["copy-ids"]);
    let items = host.menu_items();
    assert_eq!(items.len(), 2);
    let key_of = |label: &str| items.iter().find(|(_, _, text)| text == label).unwrap().1.clone();
    engine.action_data("copy-ids", &key_of("Copy Message ID"), r#"{"id":"42","channelId":"7"}"#);
    engine.action_data("copy-ids", &key_of("Copy Channel ID"), r#"{"id":"42","channelId":"7"}"#);
    assert_eq!(host.copied(), ["42", "7"]);
    engine.stop("copy-ids").unwrap();
    assert!(host.menu_items().is_empty(), "stopping the plugin takes the rows away");
    no_errors(&host);
}
