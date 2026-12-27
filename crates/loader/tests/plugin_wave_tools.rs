use std::sync::Arc;

use endcord_runtime::{Area, Engine, Level, Options, Outcome, StandIn};
use serde_json::{Value, json};

fn with(id: &str, source: &str) -> (Engine, Arc<StandIn>) {
    let host = StandIn::new();
    let mut engine = Engine::new(host.clone(), Options::default()).unwrap();
    engine.load(id, source).unwrap();
    engine.start(id).unwrap();
    (engine, host)
}

fn command(engine: &mut Engine, text: &str) {
    assert_eq!(engine.command_text(text, r#"{"channelId":"7"}"#).as_deref(), Some(""), "handled locally");
}

fn toast(host: &StandIn) -> String {
    host.toasts().last().unwrap().1.clone()
}

fn no_side_effects(id: &str, host: &StandIn) {
    assert!(host.logs().iter().all(|line| line.level != Level::Error));
    assert!(host.fetches().is_empty() && host.api_calls().is_empty());
    assert!(host.stored(id, Area::Data).is_none());
}

#[test]
fn json_format_preserves_lexemes_even_for_large_numbers_and_duplicate_keys() {
    let id = "json-format";
    let (mut engine, host) = with(id, include_str!("../../../plugins/json-format.js"));
    let input = r#"{"n":9007199254740993123,"n":1.2300e+2,"s":"a \"b\"  c","nested":[{},[]]}"#;
    command(&mut engine, &format!("/jsonformat {input}"));
    assert_eq!(
        host.copied()[0],
        r#"{
  "n": 9007199254740993123,
  "n": 1.2300e+2,
  "s": "a \"b\"  c",
  "nested": [
    {},
    []
  ]
}"#
    );
    command(&mut engine, &format!("/jsonminify {}", host.copied()[0]));
    assert_eq!(host.copied()[1], input);
    command(&mut engine, "/jsonformat true");
    assert_eq!(host.copied()[2], "true");
    for invalid in ["/jsonformat {", "/jsonformat 01", "/jsonformat {a:1}", "/jsonminify [1,]", "/jsonformat"] {
        command(&mut engine, invalid);
        assert!(toast(&host).contains("Invalid JSON"));
    }
    command(&mut engine, &format!("/jsonformat {}0{}", "[".repeat(65), "]".repeat(65)));
    assert_eq!(host.copied().len(), 3);
    no_side_effects(id, &host);
}

#[test]
fn url_codec_copies_components_not_requests_or_links() {
    let id = "url-codec";
    let (mut engine, host) = with(id, include_str!("../../../plugins/url-codec.js"));
    command(&mut engine, "/urlencode café +/?'😀");
    command(&mut engine, "/urldecode caf%C3%A9%20%2B%2F%3F%27%F0%9F%98%80");
    command(&mut engine, "/urldecode a+b");
    for invalid in ["/urldecode %", "/urldecode %ff", "/urldecode %00", "/urlencode"] {
        command(&mut engine, invalid);
        assert!(toast(&host).contains("Invalid"));
    }
    assert_eq!(host.copied(), ["caf%C3%A9%20%2B%2F%3F%27%F0%9F%98%80", "café +/?'😀", "a+b"]);
    no_side_effects(id, &host);
}

#[test]
fn unicode_inspector_exposes_invisible_and_astral_code_points() {
    let id = "unicode-inspect";
    let (mut engine, host) = with(id, include_str!("../../../plugins/unicode-inspect.js"));
    command(&mut engine, "/unicodeinspect A\u{200b}😀e\u{301}");
    assert_eq!(host.copied(), ["5 code points, 6 UTF-16 units, 11 UTF-8 bytes\nU+0041 U+200B U+1F600 U+0065 U+0301"]);
    command(&mut engine, &format!("/unicodeinspect {}", "a".repeat(257)));
    command(&mut engine, "/unicodeinspect");
    assert_eq!(host.copied().len(), 1);
    no_side_effects(id, &host);
}

#[test]
fn contrast_classifies_opaque_colors_and_rejects_bad_inputs() {
    let id = "color-contrast";
    let (mut engine, host) = with(id, include_str!("../../../plugins/color-contrast.js"));
    for (input, expected) in [
        ("/contrast #fff #000", "21.00:1 - AAA normal text"),
        ("/contrast #767676 #ffffff", "4.54:1 - AA normal text"),
        ("/contrast #777 #fff", "4.48:1 - AA large text only"),
        ("/contrast #123456 #123456", "1.00:1 - Below AA for text"),
        ("/contrast #ffff #fff", "Give two opaque 3- or 6-digit hex colors."),
        ("/contrast #fff", "Give two opaque 3- or 6-digit hex colors."),
    ] {
        command(&mut engine, input);
        assert_eq!(toast(&host), expected);
    }
    engine.set_setting(id, "foreground", r##""#767676""##).unwrap();
    engine.set_setting(id, "background", r##""#ffffff""##).unwrap();
    engine.action(id, "check");
    assert_eq!(toast(&host), "4.54:1 - AA normal text");
    assert!(host.copied().is_empty());
    no_side_effects(id, &host);
}

#[test]
fn markdown_escape_is_local_and_does_not_claim_to_disable_mentions() {
    let id = "markdown-escape";
    let (mut engine, host) = with(id, include_str!("../../../plugins/markdown-escape.js"));
    command(&mut engine, r#"/markdownescape **hello** [link](https://site.test) \ @everyone"#);
    assert_eq!(host.copied(), [r#"\*\*hello\*\* \[link\]\(https://site\.test\) \\ @everyone"#]);
    assert!(toast(&host).contains("not a mention blocker"));
    command(&mut engine, "/markdownescape");
    assert_eq!(host.copied().len(), 1);
    no_side_effects(id, &host);
}

#[test]
fn csv_table_accepts_quoted_commas_newlines_and_escaped_quotes() {
    let id = "csv-table";
    let (mut engine, host) = with(id, include_str!("../../../plugins/csv-table.js"));
    command(&mut engine, "/csvtable name,notes\r\n\"Doe, Jane\",\"a|b\n\"\"c\"\"\"");
    assert_eq!(host.copied(), ["| name | notes |\n| --- | --- |\n| Doe, Jane | a\\|b<br>\"c\" |"]);
    command(&mut engine, "/csvtable a,<script>&*b*");
    assert_eq!(
        host.copied()[1],
        r#"| a | &lt;script&gt;&amp;\*b\* |
| --- | --- |"#
    );
    for invalid in ["/csvtable a,b\n1", "/csvtable a,b\n\"unterminated,x", "/csvtable \"a\"x,b", "/csvtable"] {
        command(&mut engine, invalid);
        assert!(toast(&host).contains("rectangular CSV"));
    }
    command(&mut engine, &format!("/csvtable {}", vec!["x"; 33].join("\n")));
    assert_eq!(host.copied().len(), 2);
    no_side_effects(id, &host);
}

#[test]
fn image_probe_uses_the_bounded_static_image_decoders() {
    let id = "image-probe";
    let (mut engine, host) = with(id, include_str!("../../../plugins/image-probe.js"));
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAAEUlEQVR4nGP4z8Dwn+E/AwMAD/kC/ngnZtwAAAAASUVORK5CYII=";
    let gif = "R0lGODlhAgABAIEAAAD/AP8AAAAAAAAAACH5BAEAAAAALAAAAAACAAEAAAgFAAMACAgAOw==";
    let webp = "UklGRhwAAABXRUJQVlA4TBAAAAAvAQAAEA8Q8x/zH4yM6H8A";
    let jpeg = "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAgGBgcGBQgHBwcJCQgKDBQNDAsLDBkSEw8UHRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/wAALCAABAAIBAREA/8QAFAABAAAAAAAAAAAAAAAAAAAAAf/EABQQAQAAAAAAAAAAAAAAAAAAAAD/2gAIAQEAAD8AH//Z";
    for (format, image, expected) in [
        ("png", png, "PNG 2x1, 74 encoded bytes, 1 non-opaque pixel"),
        ("gif", gif, "GIF 2x1, 52 encoded bytes, 1 non-opaque pixel"),
        ("webp", webp, "WEBP 2x1, 36 encoded bytes, 1 non-opaque pixel"),
        ("jpeg", jpeg, "JPEG 2x1, 159 encoded bytes, 0 non-opaque pixels"),
    ] {
        command(&mut engine, &format!("/imageprobe data:image/{format};base64,{image}"));
        assert_eq!(toast(&host), expected);
    }
    for invalid in ["/imageprobe AAAA", "/imageprobe %bad", "/imageprobe"] {
        command(&mut engine, invalid);
        assert!(toast(&host).contains("valid static PNG"));
    }
    command(&mut engine, &format!("/imageprobe data:image/jpeg;base64,{png}"));
    assert!(toast(&host).contains("valid static PNG"));
    assert!(host.copied().is_empty());
    no_side_effects(id, &host);
}

#[test]
fn attachment_facts_remember_metadata_only_and_expire_on_deletion_or_reset() {
    let id = "attachment-facts";
    let (mut engine, host) = with(id, include_str!("../../../plugins/attachment-facts.js"));
    let key = host.menu_items().into_iter().find(|(owner, _, _)| owner == id).unwrap().1;
    let event = |engine: &mut Engine, kind: &str, data: Value| {
        assert_eq!(engine.gateway(kind, &data.to_string()), Outcome::Pass);
    };
    let inspect = |engine: &mut Engine, channel: &str, mid: &str| {
        engine.action_data(id, &key, &json!({"id":mid,"channelId":channel}).to_string());
        toast(&host)
    };
    event(
        &mut engine,
        "MESSAGE_CREATE",
        json!({"channel_id":"7","id":"42","guild_id":"2","content":"do not persist","attachments":[
            {"size":1024,"width":100,"height":200,"url":"https://example.test/?secret=foo","filename":"private.jpg"},
            {"size":2048}
        ]}),
    );
    assert_eq!(inspect(&mut engine, "7", "42"), "2 reported attachments\nTotal: 3072 bytes\nReported dimensions: 100x200");
    assert!(inspect(&mut engine, "8", "42").contains("haven't been observed"));
    event(&mut engine, "MESSAGE_UPDATE", json!({"channel_id":"7","id":"42","content":"partial edit"}));
    assert!(inspect(&mut engine, "7", "42").contains("3072 bytes"));
    event(&mut engine, "MESSAGE_UPDATE", json!({"channel_id":"7","id":"42","attachments":[{"size":12},{}]}));
    assert_eq!(inspect(&mut engine, "7", "42"), "2 reported attachments\nKnown sizes: 12 bytes");
    event(&mut engine, "MESSAGE_DELETE_BULK", json!({"channel_id":"7","ids":["42"]}));
    assert!(inspect(&mut engine, "7", "42").contains("haven't been observed"));
    event(&mut engine, "MESSAGE_CREATE", json!({"channel_id":"7","id":"42","guild_id":"2","attachments":[]}));
    assert_eq!(inspect(&mut engine, "7", "42"), "No reported attachments.");
    event(&mut engine, "GUILD_DELETE", json!({"id":"2"}));
    assert!(inspect(&mut engine, "7", "42").contains("haven't been observed"));
    event(&mut engine, "MESSAGE_CREATE", json!({"channel_id":"7","id":"42","attachments":[]}));
    for mid in 100..612 {
        event(&mut engine, "MESSAGE_CREATE", json!({"channel_id":"7","id":mid.to_string(),"attachments":[]}));
    }
    assert!(inspect(&mut engine, "7", "42").contains("haven't been observed"));
    assert_eq!(inspect(&mut engine, "7", "611"), "No reported attachments.");
    event(&mut engine, "READY", json!({}));
    assert!(inspect(&mut engine, "7", "611").contains("haven't been observed"));
    assert!(host.toasts().iter().all(|(_, text)| !text.contains("private.jpg") && !text.contains("secret=") && !text.contains("do not persist")));
    engine.stop(id).unwrap();
    assert!(host.menu_items().is_empty());
    no_side_effects(id, &host);
}
