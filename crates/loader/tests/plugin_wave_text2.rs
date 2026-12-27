use std::sync::Arc;

use endcord_runtime::{Engine, Level, Options, StandIn};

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

fn check(host: &StandIn, expected: &[&str]) {
    assert_eq!(host.copied(), expected);
    assert!(host.logs().iter().all(|line| line.level != Level::Error));
    assert!(host.api_calls().is_empty());
    assert!(host.fetches().is_empty());
}

#[test]
fn encode_base64_uses_utf8() {
    let (mut engine, host) = with("encode-base64", include_str!("../../../plugins/encode-base64.js"));
    command(&mut engine, "/encodebase64 héllo 😀");
    command(&mut engine, "/encodebase64 %");
    command(&mut engine, "/encodebase64");
    command(&mut engine, &format!("/encodebase64 {}", "x".repeat(2001)));
    check(&host, &["aMOpbGxvIPCfmIA=", "JQ=="]);
}

#[test]
fn hexadecimal_roundtrip_rejects_malformed_and_non_utf8() {
    let (mut engine, host) = with("hex-codec", include_str!("../../../plugins/hex-codec.js"));
    command(&mut engine, "/hexencode hé 😀");
    command(&mut engine, "/hexdecode 68 C3 A9 20 F0 9F 98 80");
    for input in ["/hexdecode odd", "/hexdecode 123", "/hexdecode ff", "/hexdecode 00", "/hexencode"] {
        command(&mut engine, input);
    }
    command(&mut engine, &format!("/hexencode {}", "x".repeat(2001)));
    check(&host, &["68c3a920f09f9880", "hé 😀"]);
}

#[test]
fn dedupe_retains_order_case_and_empty_lines() {
    let (mut engine, host) = with("line-dedupe", include_str!("../../../plugins/line-dedupe.js"));
    command(&mut engine, "/dedupelines apple\r\nPear\n\napple\npear\n\n");
    command(&mut engine, "/dedupelines");
    command(&mut engine, &format!("/dedupelines {}", "x".repeat(12001)));
    check(&host, &["apple\nPear\n\npear"]);
}

#[test]
fn sorting_is_deterministic_in_both_directions() {
    let (mut engine, host) = with("line-sort", include_str!("../../../plugins/line-sort.js"));
    command(&mut engine, "/sortlines z\nA\na\nz");
    command(&mut engine, "/sortlinesdesc z\nA\na\nz");
    command(&mut engine, "/sortlinesdesc");
    command(&mut engine, &format!("/sortlines {}", "x".repeat(12001)));
    check(&host, &["A\na\nz\nz", "z\nz\na\nA"]);
}

#[test]
fn unix_time_is_utc_and_rejects_invalid_calendar_dates() {
    let (mut engine, host) = with("unix-time", include_str!("../../../plugins/unix-time.js"));
    for input in [
        "/unixtime s -1",
        "/unixtime ms 1",
        "/epochms 1970-01-01T00:00:00.001Z",
        "/epochms 2024-02-29T00:00:00Z",
        "/epochms 2023-02-29T00:00:00Z",
        "/epochms 2024-01-01T24:00:00Z",
        "/epochms 2024-01-01T00:00:00+02:00",
        "/unixtime",
        "/unixtime s 999999999999999",
        "/unixtime 1",
    ] {
        command(&mut engine, input);
    }
    check(&host, &["1969-12-31T23:59:59.000Z", "1970-01-01T00:00:00.001Z", "1", "1709164800000"]);
}

#[test]
fn json_keys_copies_only_top_level_keys() {
    let (mut engine, host) = with("json-keys", include_str!("../../../plugins/json-keys.js"));
    command(&mut engine, r#"/jsonkeys {"hello":1,"nested":{"secret":2},"__proto__":3}"#);
    command(&mut engine, "/jsonkeys {}");
    for input in ["/jsonkeys null", "/jsonkeys [1,2]", "/jsonkeys 1", "/jsonkeys {", "/jsonkeys"] {
        command(&mut engine, input);
    }
    command(&mut engine, &format!("/jsonkeys {}", "x".repeat(4001)));
    check(&host, &[r#"["hello","nested","__proto__"]"#, "[]"]);
}

#[test]
fn query_pairs_preserve_duplicates_and_decode_percent_escapes() {
    let (mut engine, host) = with("query-inspector", include_str!("../../../plugins/query-inspector.js"));
    command(&mut engine, "/queryinspect ?a=1&a=2&space=hello+world&flag&x=%26%3D");
    command(&mut engine, "/queryinspect ?");
    for input in ["/queryinspect %GZ", "/queryinspect a=%ff", "/queryinspect https://example.com?a=b", "/queryinspect a=b#c", "/queryinspect"] {
        command(&mut engine, input);
    }
    command(&mut engine, &format!("/queryinspect {}", "a&".repeat(257)));
    check(&host, &[r#"[["a","1"],["a","2"],["space","hello world"],["flag",""],["x","&="]]"#, "[]"]);
}

#[test]
fn numbers_are_aligned_and_blank_lines_are_numbered() {
    let (mut engine, host) = with("line-number", include_str!("../../../plugins/line-number.js"));
    command(&mut engine, "/numberlines a\n\nc\nd\ne\nf\ng\nh\ni\nj");
    command(&mut engine, "/numberlines");
    command(&mut engine, &format!("/numberlines {}", "a\n".repeat(1001)));
    check(&host, &[" 1 | a\n 2 | \n 3 | c\n 4 | d\n 5 | e\n 6 | f\n 7 | g\n 8 | h\n 9 | i\n10 | j"]);
}

#[test]
fn quote_and_unquote_keep_existing_levels() {
    let (mut engine, host) = with("markdown-quote", include_str!("../../../plugins/markdown-quote.js"));
    command(&mut engine, "/quotelines a\n\n> b");
    command(&mut engine, "/unquotelines > a\n>\n> > b");
    command(&mut engine, "/quotelines");
    command(&mut engine, &format!("/unquotelines {}", "x".repeat(5001)));
    check(&host, &["> a\n>\n> > b", "a\n\n> b"]);
}

#[test]
fn diff_finds_insertions_deletions_and_context_with_limits() {
    let (mut engine, host) = with("line-diff", include_str!("../../../plugins/line-diff.js"));
    command(&mut engine, "/linediff a\nb\nc\n===\na\nx\nc\nd");
    command(&mut engine, "/linediff same\n===\nsame");
    command(&mut engine, "/linediff");
    command(&mut engine, "/linediff a\n===\nb\n===\nc");
    command(&mut engine, &format!("/linediff {}===\na", "a\n".repeat(101)));
    check(&host, &["  a\n- b\n+ x\n  c\n+ d", "  same"]);
}
