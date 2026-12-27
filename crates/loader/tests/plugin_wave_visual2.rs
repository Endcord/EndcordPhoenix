use std::sync::Arc;

use endcord_runtime::{Area, Engine, Level, Options, StandIn};
use serde_json::{Value, json};

const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAAEUlEQVR4nGP4z8Dwn+E/AwMAD/kC/ngnZtwAAAAASUVORK5CYII=";
const GIF: &str = "R0lGODlhAgABAIEAAAD/AP8AAAAAAAAAACH5BAEAAAAALAAAAAACAAEAAAgFAAMACAgAOw==";
const WEBP: &str = "UklGRhwAAABXRUJQVlA4TBAAAAAvAQAAEA8Q8x/zH4yM6H8A";
const JPEG: &str = "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAgGBgcGBQgHBwcJCQgKDBQNDAsLDBkSEw8UHRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/wAALCAABAAIBAREA/8QAFAABAAAAAAAAAAAAAAAAAAAAAf/EABQQAQAAAAAAAAAAAAAAAAAAAAD/2gAIAQEAAD8AH//Z";

fn with(id: &str, source: &str) -> (Engine, Arc<StandIn>) {
    let host = StandIn::new();
    let mut engine = Engine::new(host.clone(), Options::default()).unwrap();
    engine.load(id, source).unwrap();
    engine.start(id).unwrap();
    (engine, host)
}

fn command(engine: &mut Engine, text: &str) {
    assert_eq!(engine.command_text(text, r#"{"channelId":"7"}"#).as_deref(), Some(""));
}

fn no_external(host: &StandIn) {
    assert!(host.logs().iter().all(|line| line.level != Level::Error));
    assert!(host.fetches().is_empty() && host.api_calls().is_empty());
}

fn inspect(uri: &str) -> Value {
    let (mut engine, host) = with(
        "verify-media",
        r#"
        export default definePlugin({
            apiVersion: 2, name: "Verifier", description: "Test", permissions: ["clipboard", "ui-actions"],
            start(ctx) {
                ctx.commands.register({
                    name: "verify", description: "Test", options: [{name:"data",description:"Image",type:"string"}],
                    execute({data}) {
                        const [header, encoded] = data.split(",");
                        const bytes = Uint8Array.from(atob(encoded), c => c.charCodeAt(0));
                        const img = header === "data:image/gif;base64" ? ctx.media.decodeGif(bytes) : ctx.media.decodePng(bytes);
                        ctx.ui.copy(JSON.stringify([img.width,img.height,...img.rgba]));
                        return "";
                    }
                });
            }
        });
        "#,
    );
    command(&mut engine, &format!("/verify {uri}"));
    serde_json::from_str(&host.copied()[0]).unwrap()
}

#[test]
fn format_conversion_decodes_actual_static_formats_and_rejects_mime_mismatch() {
    let (mut engine, host) = with("image-format", include_str!("../../../plugins/image-format.js"));
    for (format, input) in [("png", PNG), ("gif", GIF), ("webp", WEBP), ("jpeg", JPEG)] {
        command(&mut engine, &format!("/imageformat png data:image/{format};base64,{input}"));
        let latest = host.copied().pop().unwrap();
        assert!(latest.starts_with("data:image/png;base64,"));
        assert_eq!(&inspect(&latest).as_array().unwrap()[..2], &[json!(2), json!(1)]);
    }
    assert_eq!(host.copied().len(), 4);
    no_external(&host);
    let (mut engine, host) = with("image-format", include_str!("../../../plugins/image-format.js"));
    command(&mut engine, &format!("/imageformat gif {PNG}"));
    let latest = host.copied().pop().unwrap();
    assert!(latest.starts_with("data:image/gif;base64,"));
    let pixels = inspect(&latest);
    assert_eq!(pixels[5], 255);
    assert_eq!(pixels[9], 0);
    command(&mut engine, &format!("/imageformat png data:image/jpeg;base64,{PNG}"));
    command(&mut engine, "/imageformat jpeg AAAA");
    assert_eq!(host.copied().len(), 1);
    no_external(&host);
}

#[test]
fn resize_preserves_alpha_and_duplicates_nearest_pixels() {
    let (mut engine, host) = with("image-resize", include_str!("../../../plugins/image-resize.js"));
    command(&mut engine, &format!("/imageresize 4x1 {PNG}"));
    assert_eq!(inspect(&host.copied()[0]), json!([4, 1, 255, 0, 0, 255, 255, 0, 0, 255, 0, 255, 0, 0, 0, 255, 0, 0]));
    command(&mut engine, &format!("/imageresize 513x1 {PNG}"));
    command(&mut engine, "/imageresize 1x1 bad");
    assert_eq!(host.copied().len(), 1);
    no_external(&host);
}

#[test]
fn crop_selects_exact_rectangle() {
    let (mut engine, host) = with("image-crop", include_str!("../../../plugins/image-crop.js"));
    command(&mut engine, &format!("/imagecrop 1,0,1,1 {PNG}"));
    assert_eq!(inspect(&host.copied()[0]), json!([1, 1, 0, 255, 0, 0]));
    command(&mut engine, &format!("/imagecrop 1,0,2,1 {PNG}"));
    assert_eq!(host.copied().len(), 1);
    no_external(&host);
}

#[test]
fn transform_changes_orientation_and_dimensions() {
    let (mut engine, host) = with("image-transform", include_str!("../../../plugins/image-transform.js"));
    for (mode, expected) in [
        ("cw", json!([1, 2, 255, 0, 0, 255, 0, 255, 0, 0])),
        ("ccw", json!([1, 2, 0, 255, 0, 0, 255, 0, 0, 255])),
        ("flip-x", json!([2, 1, 0, 255, 0, 0, 255, 0, 0, 255])),
        ("flip-y", json!([2, 1, 255, 0, 0, 255, 0, 255, 0, 0])),
    ] {
        command(&mut engine, &format!("/imagetransform {mode} {PNG}"));
        assert_eq!(inspect(host.copied().last().unwrap()), expected);
    }
    command(&mut engine, &format!("/imagetransform invalid {PNG}"));
    assert_eq!(host.copied().len(), 4);
    no_external(&host);
}

#[test]
fn pixel_sampling_exposes_alpha_and_rejects_outside_image() {
    let (mut engine, host) = with("pixel-sample", include_str!("../../../plugins/pixel-sample.js"));
    command(&mut engine, &format!("/pixelsample 1,0 {PNG}"));
    command(&mut engine, &format!("/pixelsample 2,0 {PNG}"));
    assert_eq!(host.copied(), ["#00ff0000"]);
    no_external(&host);
}

#[test]
fn extracted_palette_excludes_fully_transparent_pixels() {
    let (mut engine, host) = with("image-palette", include_str!("../../../plugins/image-palette.js"));
    command(&mut engine, &format!("/imagepalette {PNG}"));
    command(&mut engine, "/imagepalette AAAA");
    assert_eq!(host.copied(), ["#ff0000"]);
    no_external(&host);
}

#[test]
fn color_conversion_and_blending_are_distinct() {
    let (mut engine, host) = with("color-convert", include_str!("../../../plugins/color-convert.js"));
    command(&mut engine, "/colorconvert #0f0");
    command(&mut engine, "/colorconvert 255,0,0");
    command(&mut engine, "/colorconvert 999,0,0");
    assert_eq!(host.copied(), ["#00ff00 | rgb(0, 255, 0) | hsl(120, 100%, 50%)", "#ff0000 | rgb(255, 0, 0) | hsl(0, 100%, 50%)"]);
    no_external(&host);

    let (mut engine, host) = with("color-blend", include_str!("../../../plugins/color-blend.js"));
    command(&mut engine, "/colorblend #000 #fff 50");
    command(&mut engine, "/colorblend #abc #fff 0");
    command(&mut engine, "/colorblend #000 #fff 101");
    assert_eq!(host.copied(), ["#808080", "#aabbcc"]);
    no_external(&host);
}

#[test]
fn swatch_png_contains_the_requested_colors() {
    let (mut engine, host) = with("color-swatch", include_str!("../../../plugins/color-swatch.js"));
    command(&mut engine, "/colorswatch #f00 #00f");
    let pixels = inspect(&host.copied()[0]);
    let values = pixels.as_array().unwrap();
    assert_eq!(&values[..6], &[json!(64), json!(32), json!(255), json!(0), json!(0), json!(255)]);
    assert_eq!(&values[130..134], &[json!(0), json!(0), json!(255), json!(255)]);
    command(&mut engine, "/colorswatch #aaa invalid");
    assert_eq!(host.copied().len(), 1);
    no_external(&host);
}

#[test]
fn palette_library_validates_imports_and_has_local_persistence() {
    let (mut engine, host) = with("palette-library", include_str!("../../../plugins/palette-library.js"));
    command(&mut engine, "/palettes add Ocean #0000FF #ffffff");
    command(&mut engine, r##"/palettes import [{"name":"warm","colors":["#ff0000"]}]"##);
    let before = host.stored("palette-library", Area::Data);
    assert!(before.is_some());
    command(&mut engine, r##"/palettes import [{"name":"ocean","colors":["#000000"]}]"##);
    command(&mut engine, r##"/palettes import [{"name":"bad","colors":["https://example.test"]}]"##);
    assert_eq!(host.stored("palette-library", Area::Data), before);
    engine.stop("palette-library").unwrap();
    engine.start("palette-library").unwrap();
    command(&mut engine, "/palettes copy ocean");
    command(&mut engine, "/palettes export");
    assert_eq!(host.copied()[0], "#0000ff #ffffff");
    assert_eq!(
        serde_json::from_str::<Value>(&host.copied()[1]).unwrap(),
        json!([{"name":"ocean","colors":["#0000ff","#ffffff"]},{"name":"warm","colors":["#ff0000"]}])
    );
    command(&mut engine, "/palettes remove ocean");
    command(&mut engine, "/palettes copy ocean");
    assert_eq!(host.copied().len(), 2);
    no_external(&host);
}

#[test]
fn pixel_processing_stays_within_a_bounded_workload() {
    const BIG: &str = "iVBORw0KGgoAAAANSUhEUgAAAIEAAACACAYAAAAs/Ar1AAAAV0lEQVR42u3BMQEAAADCoPVPbQwfoAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAC+BgKPAAHdLaQVAAAAAElFTkSuQmCC";
    let (mut engine, host) = with("image-resize", include_str!("../../../plugins/image-resize.js"));
    command(&mut engine, &format!("/imageresize 128x128 {PNG}"));
    command(&mut engine, &format!("/imageresize 129x128 {PNG}"));
    assert_eq!(host.copied().len(), 1);
    no_external(&host);

    let (mut engine, host) = with("image-transform", include_str!("../../../plugins/image-transform.js"));
    command(&mut engine, &format!("/imagetransform cw {BIG}"));
    assert!(host.copied().is_empty());
    assert!(host.toasts().last().unwrap().1.contains("16384"));
    no_external(&host);

    let (mut engine, host) = with("image-palette", include_str!("../../../plugins/image-palette.js"));
    command(&mut engine, &format!("/imagepalette {BIG}"));
    assert!(host.copied().is_empty());
    assert!(host.toasts().last().unwrap().1.contains("16384"));
    no_external(&host);
}
