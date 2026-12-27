//! The built-ins that act on what Discord sends: filters, pings, notifications. Each runs in the engine against the
//! stand-in client with payloads shaped like Discord's.

use std::sync::Arc;

use endcord_common::BUILTIN;
use endcord_runtime::{Area, Engine, Host, Level, Options, Outcome, StandIn};
use serde_json::{Value, json};

fn with(id: &str) -> (Engine, Arc<StandIn>) {
    let host = StandIn::new();
    host.sign_in(r#"{"id":"1","username":"me","global_name":"Me"}"#);
    let mut engine = Engine::new(host.clone(), Options::default()).unwrap();
    let source = BUILTIN.iter().find(|builtin| builtin.id == id).unwrap_or_else(|| panic!("{id} is built in")).source;
    engine.load(id, source).unwrap_or_else(|error| panic!("{id}: {error}"));
    engine.start(id).unwrap_or_else(|error| panic!("{id}: {error}"));
    (engine, host)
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

fn friend() -> Value {
    json!({ "id": "2", "username": "friend", "global_name": "Friend" })
}

fn message(channel: &str, guild: Option<&str>, author: Value, content: &str) -> Value {
    let mut message = json!({
        "id": "900", "channel_id": channel, "content": content, "type": 0, "flags": 0,
        "timestamp": "2026-12-09T10:00:00.000000+00:00", "author": author,
        "mentions": [], "mention_roles": [], "mention_everyone": false, "attachments": [], "embeds": []
    });
    if let Some(guild) = guild {
        message["guild_id"] = json!(guild);
    }
    message
}

/// A server with a #general (100) that the friend is in, and a DM with the friend (400)
fn session(engine: &mut Engine) {
    event(
        engine,
        "READY",
        json!({
            "user": { "id": "1", "username": "me" }, "users": [friend()],
            "guilds": [], "sessions": [{ "session_id": "all", "status": "online" }],
            "private_channels": [{ "id": "400", "type": 1, "recipient_ids": ["2"] }],
            "relationships": [{ "id": "2", "type": 1, "user": friend() }]
        }),
    );
    event(
        engine,
        "GUILD_CREATE",
        json!({
            "id": "200", "properties": { "name": "Guild" },
            "channels": [{ "id": "100", "name": "general", "type": 0 }],
            "roles": [{ "id": "300", "name": "Member" }],
            "members": [{ "user": friend() }], "voice_states": []
        }),
    );
}

fn no_errors(host: &StandIn) {
    let errors: Vec<_> = host.logs().into_iter().filter(|line| line.level == Level::Error).collect();
    assert!(errors.is_empty(), "{errors:#?}");
}

#[test]
fn messages_from_blocked_and_ignored_people_never_arrive() {
    let (mut engine, host) = with("no-blocked-messages");
    event(
        &mut engine,
        "READY",
        json!({ "relationships": [{ "id": "3", "type": 2 }, { "id": "4", "type": 1, "user_ignored": true }, { "id": "2", "type": 1 }] }),
    );
    let from = |id: &str| message("100", Some("200"), json!({ "id": id, "username": "x" }), "hi");
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", from("3")), Outcome::Drop, "blocked");
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", from("4")), Outcome::Drop, "ignored");
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", from("2")), Outcome::Pass, "a friend");
    set(&mut engine, "no-blocked-messages", "applyToIgnoredUsers", json!(false));
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", from("4")), Outcome::Pass, "ignored people show with the option off");
    event(&mut engine, "RELATIONSHIP_REMOVE", json!({ "id": "3", "type": 2 }));
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", from("3")), Outcome::Pass, "unblocked");
    event(&mut engine, "RELATIONSHIP_ADD", json!({ "id": "5", "type": 2, "user": { "id": "5" } }));
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", from("5")), Outcome::Drop, "blocked just now");
    no_errors(&host);
}

#[test]
fn messages_with_blocked_words_are_dropped_or_taken_away() {
    let (mut engine, host) = with("block-keywords");
    let say = |content: &str| message("100", Some("200"), friend(), content);
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", say("anything")), Outcome::Pass, "nothing blocked yet");
    set(&mut engine, "block-keywords", "blockedWords", json!("spoiler, ending"));
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", say("big SPOILER here")), Outcome::Drop);
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", say("spoilers are fine")), Outcome::Pass, "whole words only");
    let mut embedded = say("look");
    embedded["embeds"] = json!([{ "title": "The ending explained" }]);
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", embedded), Outcome::Drop, "a preview's title counts");
    match event(&mut engine, "MESSAGE_UPDATE", say("edited: the ending")) {
        Outcome::Retype { event, payload } => {
            assert_eq!(event, "MESSAGE_DELETE");
            assert_eq!(serde_json::from_str::<Value>(&payload).unwrap(), json!({ "id": "900", "channel_id": "100", "guild_id": "200" }));
        }
        other => panic!("an edit with a blocked word goes away, got {other:?}"),
    }
    set(&mut engine, "block-keywords", "caseSensitive", json!(true));
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", say("SPOILER")), Outcome::Pass, "case sensitive");
    set(&mut engine, "block-keywords", "useRegex", json!(true));
    set(&mut engine, "block-keywords", "blockedWords", json!("a{2,3}b, [x,y]z"));
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", say("caab")), Outcome::Drop, "a comma inside {{}} stays in the expression");
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", say(",z")), Outcome::Drop, "a comma inside [] stays in the expression");
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", say("ab")), Outcome::Pass);
    no_errors(&host);
}

#[test]
fn bare_ids_become_mentions() {
    let (mut engine, host) = with("id-translater");
    let (user, channel, role) = ("123456789012345678", "223456789012345678", "323456789012345678");
    event(&mut engine, "READY", json!({ "user": { "id": "1" }, "users": [{ "id": user, "username": "someone" }], "guilds": [], "private_channels": [] }));
    event(
        &mut engine,
        "GUILD_CREATE",
        json!({ "id": "200", "channels": [{ "id": channel, "name": "c" }, { "id": "100", "name": "general" }], "roles": [{ "id": role }], "members": [] }),
    );
    let text = format!("ask {user} in {channel} or ping {role}, not 423456789012345678 or https://x.com/{user}");
    let out = changed(event(&mut engine, "MESSAGE_CREATE", message("100", Some("200"), friend(), &text)));
    assert_eq!(out["content"], format!("ask <@{user}> in <#{channel}> or ping <@&{role}>, not 423456789012345678 or https://x.com/{user}"));
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", message("100", Some("200"), json!({ "id": "1" }), &text)), Outcome::Pass, "your own messages stay");
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", message("100", Some("200"), friend(), &format!("<@2> {user}"))), Outcome::Pass, "already a mention");
    set(&mut engine, "id-translater", "translateMessageIds", json!(true));
    let out = changed(event(&mut engine, "MESSAGE_CREATE", message("100", Some("200"), friend(), "see 423456789012345678")));
    assert_eq!(out["content"], "see https://discord.com/channels/200/100/423456789012345678");
    no_errors(&host);
}

#[test]
fn your_edits_arrive_without_their_edit_time() {
    let (mut engine, host) = with("silent-edit");
    let mut mine = message("100", Some("200"), json!({ "id": "1" }), "fixed");
    mine["edited_timestamp"] = json!("2026-12-09T10:01:00.000000+00:00");
    assert_eq!(changed(event(&mut engine, "MESSAGE_UPDATE", mine.clone()))["edited_timestamp"], Value::Null);
    mine["author"] = friend();
    assert_eq!(event(&mut engine, "MESSAGE_UPDATE", mine), Outcome::Pass, "someone else's edit keeps its label");
    no_errors(&host);
}

#[test]
fn the_likely_spammer_mark_comes_off() {
    let (mut engine, host) = with("i-love-spam");
    let spam = message("100", Some("200"), json!({ "id": "7", "username": "s", "public_flags": (1 << 20) | 64 }), "buy");
    assert_eq!(changed(event(&mut engine, "MESSAGE_CREATE", spam))["author"]["public_flags"], 64);
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", message("100", Some("200"), friend(), "hi")), Outcome::Pass);
    no_errors(&host);
}

#[test]
fn replies_ping_you_as_you_choose() {
    let (mut engine, host) = with("reply-ping-control");
    let me = json!({ "id": "1", "username": "me" });
    let reply = |author: Value, pinged: bool| {
        let mut message = message("100", Some("200"), author, "reply");
        message["referenced_message"] = json!({ "id": "800", "author": { "id": "1" } });
        if pinged {
            message["mentions"] = json!([{ "id": "1", "username": "me" }]);
        }
        message
    };
    assert_eq!(changed(event(&mut engine, "MESSAGE_CREATE", reply(friend(), true)))["mentions"], json!([]), "never, by default");
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", reply(friend(), false)), Outcome::Pass);
    set(&mut engine, "reply-ping-control", "alwaysPingOnReply", json!(true));
    assert_eq!(changed(event(&mut engine, "MESSAGE_CREATE", reply(friend(), false)))["mentions"][0]["id"], "1", "always");
    set(&mut engine, "reply-ping-control", "replyPingBlacklist", json!("5, 2"));
    assert_eq!(changed(event(&mut engine, "MESSAGE_CREATE", reply(friend(), true)))["mentions"], json!([]), "listed: never");
    set(&mut engine, "reply-ping-control", "alwaysPingOnReply", json!(false));
    set(&mut engine, "reply-ping-control", "replyPingBlacklist", json!(""));
    set(&mut engine, "reply-ping-control", "replyPingWhitelist", json!("2"));
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", reply(friend(), true)), Outcome::Pass, "listed: always");
    let mut not_to_me = reply(friend(), true);
    not_to_me["referenced_message"]["author"]["id"] = json!("3");
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", not_to_me), Outcome::Pass, "a reply to someone else");
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", reply(me, true)), Outcome::Pass, "your own reply");
    no_errors(&host);
}

#[test]
fn silenced_people_dont_ping() {
    let (mut engine, host) = with("silence-users");
    let mut ping = message("100", Some("200"), friend(), "@everyone look");
    ping["mention_everyone"] = json!(true);
    ping["mentions"] = json!([{ "id": "1" }]);
    ping["mention_roles"] = json!(["300"]);
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", ping.clone()), Outcome::Pass, "nobody silenced yet");
    set(&mut engine, "silence-users", "mutedUserIds", json!("9, 2"));
    let out = changed(event(&mut engine, "MESSAGE_CREATE", ping.clone()));
    assert_eq!((out["mention_everyone"].clone(), out["mentions"].clone(), out["mention_roles"].clone()), (json!(false), json!([]), json!([])));
    assert_eq!(out["content"], "@everyone look", "the message itself stays");
    ping["author"]["id"] = json!("3");
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", ping), Outcome::Pass);
    no_errors(&host);
}

#[test]
fn only_the_first_unread_dm_pings() {
    let (mut engine, host) = with("one-ping-per-dm");
    event(&mut engine, "READY", json!({ "private_channels": [{ "id": "400", "type": 1 }, { "id": "401", "type": 3 }] }));
    let dm = |channel: &str| message(channel, None, friend(), "hey");
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", dm("400")), Outcome::Pass, "the first pings");
    assert_eq!(changed(event(&mut engine, "MESSAGE_CREATE", dm("400")))["flags"], 1 << 12, "the next arrives silent");
    event(&mut engine, "MESSAGE_ACK", json!({ "channel_id": "400", "message_id": "900" }));
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", dm("400")), Outcome::Pass, "read: pings again");
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", message("100", Some("200"), friend(), "x")), Outcome::Pass, "servers aren't touched");
    set(&mut engine, "one-ping-per-dm", "channelToAffect", json!("user_dm"));
    event(&mut engine, "MESSAGE_CREATE", dm("401"));
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", dm("401")), Outcome::Pass, "group DMs left alone");
    set(&mut engine, "one-ping-per-dm", "allowMentions", json!(true));
    let mut mention = dm("400");
    mention["mentions"] = json!([{ "id": "1" }]);
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", mention), Outcome::Pass, "a mention may ping");
    no_errors(&host);
}

#[test]
fn chosen_people_send_notifications_with_where() {
    let (mut engine, host) = with("message-notifier");
    session(&mut engine);
    host.set_current_channel("999");
    event(&mut engine, "MESSAGE_CREATE", message("100", Some("200"), friend(), "hi"));
    assert!(host.toasts().is_empty(), "nobody chosen yet");
    set(&mut engine, "message-notifier", "users", json!("5,2"));
    event(&mut engine, "MESSAGE_CREATE", message("100", Some("200"), friend(), "hi"));
    event(&mut engine, "MESSAGE_CREATE", message("400", None, friend(), "hi"));
    let toasts: Vec<_> = host.toasts().into_iter().map(|(_, text)| text).collect();
    assert_eq!(toasts, ["Friend sent a message in Guild#general", "Friend sent a message in their dms"]);
    host.set_current_channel("100");
    event(&mut engine, "MESSAGE_CREATE", message("100", Some("200"), friend(), "hi"));
    assert_eq!(host.toasts().len(), 2, "not in the channel you're in");
    no_errors(&host);
}

#[test]
fn listed_people_typing_or_joining_your_call_sound_the_alarm() {
    let (mut engine, host) = with("anti-snitch");
    session(&mut engine);
    host.set_current_channel("100");
    event(&mut engine, "TYPING_START", json!({ "channel_id": "100", "user_id": "2", "timestamp": 1 }));
    assert!(host.sounds().is_empty(), "nobody listed yet");
    set(&mut engine, "anti-snitch", "users", json!("2"));
    event(&mut engine, "TYPING_START", json!({ "channel_id": "101", "user_id": "2", "timestamp": 1 }));
    assert!(host.sounds().is_empty(), "another channel");
    event(&mut engine, "TYPING_START", json!({ "channel_id": "100", "user_id": "2", "timestamp": 1 }));
    assert_eq!(host.sounds().len(), 1);
    assert!(host.toasts().last().unwrap().1.contains("2 (Friend) is typing"));
    event(&mut engine, "VOICE_STATE_UPDATE", json!({ "user_id": "2", "channel_id": "500", "guild_id": "200" }));
    assert_eq!(host.sounds().len(), 1, "not your call");
    event(&mut engine, "VOICE_STATE_UPDATE", json!({ "user_id": "2", "channel_id": null, "guild_id": "200" }));
    event(&mut engine, "VOICE_STATE_UPDATE", json!({ "user_id": "1", "channel_id": "500", "guild_id": "200" }));
    event(&mut engine, "VOICE_STATE_UPDATE", json!({ "user_id": "2", "channel_id": "500", "guild_id": "200" }));
    assert_eq!(host.sounds().len(), 2, "joined your call");
    event(&mut engine, "VOICE_STATE_UPDATE", json!({ "user_id": "2", "channel_id": "500", "guild_id": "200", "self_mute": true }));
    assert_eq!(host.sounds().len(), 2, "a mute isn't a join");
    set(&mut engine, "anti-snitch", "typingAlerts", json!(false));
    event(&mut engine, "TYPING_START", json!({ "channel_id": "100", "user_id": "2", "timestamp": 1 }));
    assert_eq!(host.sounds().len(), 2);
    no_errors(&host);
}

#[test]
fn cameras_turning_on_and_off_in_your_call_chime() {
    let (mut engine, host) = with("webcam-start-notifier");
    let state = |user: &str, channel: Option<&str>, video: bool| json!({ "user_id": user, "channel_id": channel, "guild_id": "200", "self_video": video });
    event(&mut engine, "VOICE_STATE_UPDATE", state("2", Some("500"), true));
    assert!(host.sounds().is_empty(), "you aren't in a call");
    event(&mut engine, "VOICE_STATE_UPDATE", state("1", Some("500"), false));
    event(&mut engine, "VOICE_STATE_UPDATE", state("2", Some("500"), false));
    assert!(host.sounds().is_empty(), "joining isn't turning a camera on");
    event(&mut engine, "VOICE_STATE_UPDATE", state("2", Some("500"), true));
    event(&mut engine, "VOICE_STATE_UPDATE", state("2", Some("500"), true));
    event(&mut engine, "VOICE_STATE_UPDATE", state("2", Some("500"), false));
    let sounds = host.sounds();
    assert_eq!(sounds.len(), 2);
    assert!(sounds[0].ends_with("/start.mp3") && sounds[1].ends_with("/stop.mp3"));
    event(&mut engine, "VOICE_STATE_UPDATE", state("3", Some("501"), false));
    event(&mut engine, "VOICE_STATE_UPDATE", state("3", Some("501"), true));
    assert_eq!(host.sounds().len(), 2, "another channel");
    set(&mut engine, "webcam-start-notifier", "playInServer", json!(false));
    event(&mut engine, "VOICE_STATE_UPDATE", state("2", Some("500"), true));
    assert_eq!(host.sounds().len(), 2, "off for servers");
    no_errors(&host);
}

#[test]
fn hop_on_opens_the_link_once_a_minute() {
    let (mut engine, host) = with("hop-on");
    event(&mut engine, "READY", json!({ "relationships": [{ "id": "3", "type": 2 }] }));
    host.set_current_channel("100");
    event(&mut engine, "MESSAGE_CREATE", message("101", Some("200"), friend(), "hop on fn"));
    assert!(host.opened().is_empty(), "another channel");
    event(&mut engine, "MESSAGE_CREATE", message("100", Some("200"), json!({ "id": "3" }), "hop on fn"));
    assert!(host.opened().is_empty(), "someone blocked");
    event(&mut engine, "MESSAGE_CREATE", message("100", Some("200"), json!({ "id": "1" }), "hop on fn"));
    assert!(host.opened().is_empty(), "you");
    event(&mut engine, "MESSAGE_CREATE", message("100", Some("200"), friend(), "HOP ON FORTNITE"));
    assert_eq!(host.opened().len(), 1);
    assert!(host.opened()[0].starts_with("com.epicgames.launcher://"));
    event(&mut engine, "MESSAGE_CREATE", message("100", Some("200"), friend(), "hop on fn"));
    assert_eq!(host.opened().len(), 1, "once a minute");
    set(&mut engine, "hop-on", "regex", json!("(unclosed"));
    event(&mut engine, "MESSAGE_CREATE", message("100", Some("200"), friend(), "(unclosed"));
    assert!(host.logs().iter().any(|line| line.message.contains("valid regular expression")));
    no_errors(&host);
}

#[test]
fn chosen_people_and_places_notify_through_do_not_disturb() {
    let (mut engine, host) = with("bypass-status");
    session(&mut engine);
    set(&mut engine, "bypass-status", "users", json!("2"));
    event(&mut engine, "MESSAGE_CREATE", message("400", None, friend(), "hi"));
    assert!(host.toasts().is_empty(), "you aren't on Do Not Disturb");
    event(&mut engine, "SESSIONS_REPLACE", json!([{ "session_id": "all", "status": "dnd" }]));
    event(&mut engine, "MESSAGE_CREATE", message("400", None, friend(), "hi <#100>"));
    assert_eq!(host.toasts().last().unwrap().1, "Friend: hi #general");
    event(&mut engine, "MESSAGE_CREATE", message("100", Some("200"), friend(), "in a server"));
    assert_eq!(host.toasts().len(), 1, "a listed person outside DMs needs the option");
    set(&mut engine, "bypass-status", "allowOutsideOfDms", json!(true));
    event(&mut engine, "MESSAGE_CREATE", message("100", Some("200"), friend(), "in a server"));
    assert_eq!(host.toasts().last().unwrap().1, "Friend (Guild#general): in a server");
    set(&mut engine, "bypass-status", "users", json!(""));
    set(&mut engine, "bypass-status", "guilds", json!("200"));
    event(&mut engine, "MESSAGE_CREATE", message("100", Some("200"), friend(), "no ping"));
    assert_eq!(host.toasts().len(), 2, "a server needs a ping");
    let mut ping = message("100", Some("200"), friend(), "<@1> look");
    ping["mentions"] = json!([{ "id": "1" }]);
    event(&mut engine, "MESSAGE_CREATE", ping);
    assert_eq!(host.toasts().last().unwrap().1, "Friend (Guild#general): @me look");
    no_errors(&host);
}

#[test]
fn dms_arrive_silent_while_you_stream() {
    let (mut engine, host) = with("no-dm-while-streaming");
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", message("400", None, friend(), "hi")), Outcome::Pass, "not streaming");
    event(&mut engine, "VOICE_STATE_UPDATE", json!({ "user_id": "1", "channel_id": "500", "guild_id": "200", "self_stream": true }));
    assert_eq!(changed(event(&mut engine, "MESSAGE_CREATE", message("400", None, friend(), "hi")))["flags"], 1 << 12);
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", message("100", Some("200"), friend(), "hi")), Outcome::Pass, "servers aren't touched");
    event(&mut engine, "VOICE_STATE_UPDATE", json!({ "user_id": "2", "channel_id": "500", "guild_id": "200", "self_stream": false }));
    assert!(host.toasts().is_empty(), "someone else's stream");
    event(&mut engine, "VOICE_STATE_UPDATE", json!({ "user_id": "1", "channel_id": "500", "guild_id": "200", "self_stream": false }));
    assert_eq!(host.toasts().last().unwrap().1, "1 DM came in while you streamed.");
    assert_eq!(event(&mut engine, "MESSAGE_CREATE", message("400", None, friend(), "hi")), Outcome::Pass);
    no_errors(&host);
}

#[test]
fn the_people_watching_your_stream_are_told() {
    let (mut engine, host) = with("whos-watching");
    session(&mut engine);
    engine.action("whos-watching", "copy");
    assert_eq!(host.copied().last().unwrap(), "Nobody is watching your stream.");
    event(&mut engine, "STREAM_CREATE", json!({ "stream_key": "guild:200:500:2", "viewer_ids": ["1"] }));
    assert!(host.toasts().iter().all(|(_, text)| !text.contains("watching your stream (")), "someone else's stream");
    event(&mut engine, "STREAM_CREATE", json!({ "stream_key": "guild:200:500:1", "viewer_ids": [] }));
    event(&mut engine, "STREAM_UPDATE", json!({ "stream_key": "guild:200:500:1", "viewer_ids": ["2"] }));
    assert_eq!(host.toasts().last().unwrap().1, "Friend started watching your stream (1 watching)");
    engine.action("whos-watching", "copy");
    assert_eq!(host.copied().last().unwrap(), "Watching your stream: Friend");
    event(&mut engine, "STREAM_UPDATE", json!({ "stream_key": "guild:200:500:1", "viewer_ids": [] }));
    assert_eq!(host.toasts().last().unwrap().1, "Friend stopped watching your stream (0 watching)");
    no_errors(&host);
}

#[test]
fn keywords_notify_and_are_logged() {
    let (mut engine, host) = with("keyword-notify");
    session(&mut engine);
    set(&mut engine, "keyword-notify", "keywords", json!("deploy, release"));
    event(&mut engine, "MESSAGE_CREATE", message("100", Some("200"), friend(), "time to Deploy now"));
    assert_eq!(host.toasts().last().unwrap().1, "Friend in Guild#general: time to Deploy now");
    event(&mut engine, "MESSAGE_CREATE", message("100", Some("200"), friend(), "deployment"));
    assert_eq!(host.toasts().len(), 1, "whole words");
    event(&mut engine, "MESSAGE_CREATE", message("100", Some("200"), json!({ "id": "8", "username": "bot", "bot": true }), "release"));
    assert_eq!(host.toasts().len(), 1, "bots are ignored");
    let mut embedded = message("100", Some("200"), friend(), "");
    embedded["embeds"] = json!([{ "title": "New release" }]);
    event(&mut engine, "MESSAGE_CREATE", embedded);
    assert_eq!(host.toasts().len(), 2, "a preview counts");
    set(&mut engine, "keyword-notify", "blacklist", json!("100"));
    event(&mut engine, "MESSAGE_CREATE", message("100", Some("200"), friend(), "deploy"));
    assert_eq!(host.toasts().len(), 2, "not in a left-out channel");
    engine.action("keyword-notify", "copy");
    let log = host.copied().last().unwrap().clone();
    assert_eq!(log.lines().count(), 2);
    assert!(log.contains("Friend: time to Deploy now (https://discord.com/channels/200/100/900)"));
    engine.action("keyword-notify", "clear");
    engine.action("keyword-notify", "copy");
    assert_eq!(host.copied().last().unwrap(), "");
    set(&mut engine, "keyword-notify", "blacklist", json!(""));
    set(&mut engine, "keyword-notify", "regex", json!(true));
    set(&mut engine, "keyword-notify", "keywords", json!("v\\d+\\.\\d+"));
    event(&mut engine, "MESSAGE_CREATE", message("100", Some("200"), friend(), "out now: v2.4"));
    assert_eq!(host.toasts().iter().filter(|(_, text)| text.contains("v2.4")).count(), 1);
    no_errors(&host);
}

#[test]
fn keyword_log_expires_and_can_be_disabled_without_losing_notifications() {
    let (mut engine, host) = with("keyword-notify");
    let id = "keyword-notify";
    engine.stop(id).unwrap();
    host.write(id, Area::Data, r#"{"log":[{"at":"2000-01-01T00:00:00Z","content":"old private text"},{"at":"bad","content":"invalid date"}]}"#);
    engine.start(id).unwrap();
    assert_eq!(host.stored(id, Area::Data).as_deref(), Some("{}"));
    set(&mut engine, id, "keywords", json!("deploy"));
    event(&mut engine, "MESSAGE_CREATE", message("100", None, friend(), "deploy"));
    assert!(host.stored(id, Area::Data).unwrap().contains("deploy"));
    set(&mut engine, id, "retentionDays", json!(0));
    assert_eq!(host.stored(id, Area::Data).as_deref(), Some("{}"));
    event(&mut engine, "MESSAGE_CREATE", message("100", None, friend(), "deploy"));
    assert_eq!(host.toasts().iter().filter(|(_, text)| text.contains("deploy")).count(), 2);
    assert_eq!(host.stored(id, Area::Data).as_deref(), Some("{}"));
    engine.action(id, "copy");
    assert_eq!(host.copied().last().unwrap(), "");
    no_errors(&host);
}

#[test]
fn moyai_booms_once_per_moyai_in_your_channel() {
    let (mut engine, host) = with("moyai");
    event(&mut engine, "READY", json!({ "user": { "id": "1", "username": "me" }, "relationships": [{ "id": "3", "type": 2 }] }));
    host.set_current_channel("100");
    event(&mut engine, "MESSAGE_CREATE", message("101", None, friend(), "🗿"));
    event(&mut engine, "MESSAGE_CREATE", message("100", None, json!({ "id": "3", "username": "blocked" }), "🗿"));
    event(&mut engine, "MESSAGE_CREATE", message("100", None, json!({ "id": "4", "username": "bot", "bot": true }), "🗿"));
    std::thread::sleep(std::time::Duration::from_millis(50));
    engine.run_timers();
    assert!(host.sounds().is_empty(), "another channel, a blocked user and a bot");

    event(&mut engine, "MESSAGE_CREATE", message("100", None, friend(), "🗿 look 🗿 <:moyai_hd:123456789012345678>"));
    std::thread::sleep(std::time::Duration::from_millis(700));
    engine.run_timers();
    assert_eq!(host.sounds().len(), 3, "two moyai and a custom one");
    assert!(host.sounds()[0].ends_with("moyai.mp3"));

    event(&mut engine, "MESSAGE_REACTION_ADD", json!({ "channel_id": "100", "user_id": "2", "message_author_id": "1", "emoji": { "name": "🗿" } }));
    event(&mut engine, "VOICE_CHANNEL_EFFECT_SEND", json!({ "channel_id": "500", "user_id": "2", "emoji": { "name": "moai" } }));
    assert_eq!(host.sounds().len(), 5);
    no_errors(&host);
}

#[test]
fn ping_notifications_tell_you_about_mentions_and_dms_unless_muted() {
    let (mut engine, host) = with("ping-notifications");
    event(
        &mut engine,
        "READY",
        json!({
            "user": { "id": "1", "username": "me" }, "sessions": [{ "session_id": "all", "status": "online" }],
            "guilds": [{ "id": "200", "channels": [{ "id": "100", "name": "general", "type": 0 }, { "id": "110", "name": "muted", "type": 0 }, { "id": "120", "name": "under", "type": 0, "parent_id": "130" }] }],
            "private_channels": [{ "id": "400", "type": 1 }],
            "relationships": [{ "id": "2", "type": 1 }, { "id": "3", "type": 2 }],
            "user_guild_settings": { "entries": [{ "guild_id": "200", "muted": false, "channel_overrides": [{ "channel_id": "110", "muted": true }, { "channel_id": "130", "muted": true }] }] }
        }),
    );
    let mut ping = message("100", Some("200"), friend(), "hey <@1> look");
    ping["mentions"] = json!([{ "id": "1", "username": "me" }]);
    event(&mut engine, "MESSAGE_CREATE", ping.clone());
    assert_eq!(host.toasts().last().unwrap().1, "Friend in general: hey @me look");

    let toasts = host.toasts().len();
    ping["channel_id"] = json!("110");
    event(&mut engine, "MESSAGE_CREATE", ping.clone());
    ping["channel_id"] = json!("120");
    event(&mut engine, "MESSAGE_CREATE", ping.clone());
    event(&mut engine, "MESSAGE_CREATE", message("100", Some("200"), friend(), "no ping"));
    event(&mut engine, "MESSAGE_CREATE", message("400", None, json!({ "id": "3", "username": "blocked" }), "hi"));
    assert_eq!(host.toasts().len(), toasts, "a muted channel, a muted category, no mention, a blocked user");

    event(&mut engine, "MESSAGE_CREATE", message("400", None, friend(), "in a dm"));
    assert_eq!(host.toasts().last().unwrap().1, "Friend in DM: in a dm");
    host.set_current_channel("400");
    event(&mut engine, "MESSAGE_CREATE", message("400", None, friend(), "while you're here"));
    assert_eq!(host.toasts().len(), toasts + 1, "not the channel you're in");
    event(&mut engine, "SESSIONS_REPLACE", json!([{ "session_id": "all", "status": "dnd" }]));
    event(&mut engine, "MESSAGE_CREATE", message("401", None, friend(), "dnd"));
    assert_eq!(host.toasts().len(), toasts + 1, "nothing on Do Not Disturb");
    no_errors(&host);
}

#[test]
fn a_timed_mute_ends_on_its_own() {
    let (mut engine, host) = with("ping-notifications");
    let soon = "2000-01-01T00:00:00+00:00";
    event(
        &mut engine,
        "READY",
        json!({
            "user": { "id": "1", "username": "me" },
            "guilds": [{ "id": "200", "channels": [{ "id": "100", "name": "general", "type": 0 }] }],
            "user_guild_settings": { "entries": [{ "guild_id": "200", "muted": true, "mute_config": { "end_time": soon } }] }
        }),
    );
    let mut ping = message("100", Some("200"), friend(), "hey <@1>");
    ping["mentions"] = json!([{ "id": "1", "username": "me" }]);
    event(&mut engine, "MESSAGE_CREATE", ping);
    assert_eq!(host.toasts().last().unwrap().1, "Friend in general: hey @me", "the mute ended in 2000");
    no_errors(&host);
}

#[test]
fn voice_join_messages_tell_you_when_a_friend_joins_a_call() {
    let (mut engine, host) = with("voice-join-messages");
    event(
        &mut engine,
        "READY",
        json!({
            "user": { "id": "1", "username": "me" },
            "users": [friend(), { "id": "3", "username": "other" }],
            "relationships": [{ "id": "2", "type": 1 }],
            "guilds": [{ "id": "200", "channels": [{ "id": "500", "name": "talk", "type": 2 }], "voice_states": [{ "user_id": "3", "channel_id": "500" }] }]
        }),
    );
    event(&mut engine, "VOICE_STATE_UPDATE", json!({ "user_id": "2", "channel_id": "500", "guild_id": "200" }));
    assert_eq!(host.toasts().last().unwrap().1, "Friend joined #talk with other");
    let count = host.toasts().len();
    event(&mut engine, "VOICE_STATE_UPDATE", json!({ "user_id": "2", "channel_id": "500", "guild_id": "200" }));
    event(&mut engine, "VOICE_STATE_UPDATE", json!({ "user_id": "3", "channel_id": null, "guild_id": "200" }));
    event(&mut engine, "VOICE_STATE_UPDATE", json!({ "user_id": "3", "channel_id": "500", "guild_id": "200" }));
    assert_eq!(host.toasts().len(), count, "a state that didn't move, a leave, and someone who isn't a friend");
    event(&mut engine, "VOICE_STATE_UPDATE", json!({ "user_id": "2", "channel_id": null, "guild_id": "200" }));
    set(&mut engine, "voice-join-messages", "friendDirectMessagesShowMemberCount", json!(true));
    event(&mut engine, "VOICE_STATE_UPDATE", json!({ "user_id": "2", "channel_id": "500", "guild_id": "200" }));
    assert_eq!(host.toasts().last().unwrap().1, "Friend joined #talk with 1 other: other");
    no_errors(&host);
}

#[test]
fn voice_join_messages_skip_hidden_channels_and_learn_late_voice_states() {
    let (mut engine, host) = with("voice-join-messages");
    let hidden = json!({ "id": "501", "name": "secret", "type": 2, "permission_overwrites": [{ "id": "200", "type": 0, "allow": "0", "deny": "1024" }] });
    event(
        &mut engine,
        "READY",
        json!({
            "user": { "id": "1", "username": "me" }, "users": [friend()],
            "relationships": [{ "id": "2", "type": 1 }],
            "guilds": [{ "id": "200", "channels": [{ "id": "500", "name": "talk", "type": 2 }, hidden] }]
        }),
    );
    event(&mut engine, "READY_SUPPLEMENTAL", json!({ "guilds": [{ "id": "200", "voice_states": [{ "user_id": "2", "channel_id": "500" }] }] }));
    event(&mut engine, "VOICE_STATE_UPDATE", json!({ "user_id": "2", "channel_id": "501", "guild_id": "200" }));
    assert!(host.toasts().is_empty(), "already in voice before, so a move; and the channel is hidden anyway");
    event(&mut engine, "VOICE_STATE_UPDATE", json!({ "user_id": "2", "channel_id": null, "guild_id": "200" }));
    event(&mut engine, "VOICE_STATE_UPDATE", json!({ "user_id": "2", "channel_id": "501", "guild_id": "200" }));
    assert!(host.toasts().is_empty(), "a channel @everyone can't see isn't announced");
    no_errors(&host);
}
