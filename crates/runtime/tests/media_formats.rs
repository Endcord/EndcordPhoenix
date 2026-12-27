use endcord_runtime::{Area, Engine, Options, StandIn};
use serde_json::{Value, json};

#[test]
fn static_formats_and_drawing_share_the_media_budget() {
    let host = StandIn::new();
    let mut engine = Engine::new(host.clone(), Options::default()).unwrap();
    let jpeg = serde_json::to_string(include_bytes!("fixtures/media-rgb.jpg").as_slice()).unwrap();
    let mut webp = Vec::new();
    image_webp::WebPEncoder::new(&mut webp).encode(&[10, 20, 30, 200], 1, 1, image_webp::ColorType::Rgba8).unwrap();
    let webp = serde_json::to_string(&webp).unwrap();
    let source = format!(
        r#"
        export default definePlugin({{
            name: "Media test", description: "Static formats", authors: [], permissions: [],
            start(ctx) {{
                const input = {{width:8,height:8,rgba:new Uint8Array(8*8*4)}};
                const red = new Uint8Array([255,0,0,255]);
                input.rgba.set(red);
                const gif = ctx.media.encodeGif(input);
                const decoded = ctx.media.decodeGif(gif);
                ctx.storage.set("gif", [decoded.width, decoded.height, ...decoded.rgba.slice(0,4)]);
                try {{ ctx.media.fillRect(input, 0, 0, 1, 1, red); }}
                catch(e) {{ ctx.storage.set("limited", /limit reached/.test(e.message)); }}
                ctx.ui.onAction("draw", () => {{
                    const rect = ctx.media.fillRect(input, 1, 1, 1, 2, red);
                    const text = ctx.media.drawText(input, 0, 0, "A", 1, red);
                    ctx.storage.set("draw", [...rect.rgba.slice(36,40), input.rgba[36], text.rgba.some((byte,i)=>i>4&&byte>0)]);
                }});
                ctx.ui.onAction("decode", () => {{
                    const jpeg = ctx.media.decodeJpeg(new Uint8Array({jpeg}));
                    const webp = ctx.media.decodeWebp(new Uint8Array({webp}));
                    ctx.storage.set("decode", [jpeg.width,jpeg.height,webp.width,webp.height,...webp.rgba]);
                }});
                ctx.ui.onAction("invalid", () => {{
                    let refused = 0;
                    try {{ ctx.media.drawText(input, 1, 0, "A", 1, red); }} catch (_) {{ refused++; }}
                    try {{ ctx.media.fillRect(input, 0, 0, 1, 1, new Uint8Array(3)); }} catch (_) {{ refused++; }}
                    ctx.storage.set("refused", refused);
                }});
                ctx.ui.onAction("rate", () => {{
                    try {{ ctx.media.decodeGif(gif); }}
                    catch(e) {{ ctx.storage.set("rate", /limit reached/.test(e.message)); }}
                }});
            }}
        }});
        "#
    );
    engine.load("media-formats", &source).unwrap();
    engine.start("media-formats").unwrap();
    for action in ["draw", "decode", "invalid", "rate"] {
        engine.action("media-formats", action);
    }
    let stored: Value = serde_json::from_str(&host.stored("media-formats", Area::Data).unwrap()).unwrap();
    assert_eq!(stored["gif"], json!([8, 8, 255, 0, 0, 255]));
    assert_eq!(stored["limited"], true);
    assert_eq!(stored["draw"], json!([255, 0, 0, 255, 0, true]));
    assert_eq!(stored["decode"], json!([2, 1, 1, 1, 10, 20, 30, 200]));
    assert_eq!(stored["refused"], 2);
    assert_eq!(stored["rate"], true);
    assert!(host.logs().iter().all(|line| line.level != endcord_runtime::Level::Error));
    engine.stop("media-formats").unwrap();
}
