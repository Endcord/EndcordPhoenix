//! Puts WebView2Loader.dll next to the panel executable. The webview2-com crate links against it but only copies the
//! import library into its own output directory, so a plain `cargo run` would otherwise fail at startup with a missing
//! DLL. The file in `vendor/` is Microsoft's redistributable loader, taken from the webview2-com-sys package.

fn main() {
    println!("cargo:rerun-if-changed=vendor/WebView2Loader.dll");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let Some(out) = std::env::var_os("OUT_DIR").map(std::path::PathBuf::from) else { return };
    // OUT_DIR lives under target/<profile>/build/..., and the executable sits in <profile>, one level above `build`.
    // Walking to the `build` directory instead of counting levels survives both the usual
    // `build/<package>-<hash>/out` layout and the nested `build/<package>/<hash>/out` one.
    let Some(build) = out.ancestors().find(|path| path.file_name().is_some_and(|name| name == "build")) else { return };
    let Some(profile) = build.parent() else { return };
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("vendor").join("WebView2Loader.dll");
    if !source.is_file() {
        println!("cargo:warning=WebView2Loader.dll is missing from crates/app/vendor, the panel will fall back to the browser");
        return;
    }
    let destination = profile.join("WebView2Loader.dll");
    if let Err(error) = std::fs::copy(&source, &destination) {
        println!("cargo:warning=couldn't copy WebView2Loader.dll to {}: {error}", destination.display());
    }
}
