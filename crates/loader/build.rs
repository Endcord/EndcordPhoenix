//! Makes the access gate an optional, self-contained folder. The whole gate lives in `src/gate`: when that folder is
//! present, this sets `cfg(gate)` so the loader compiles the gate in and opens it; delete the folder and the loader
//! still builds — and runs — without the gate. Nothing else turns it on or off.

use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=src/gate");
    println!("cargo:rerun-if-changed=src/gate/mod.rs");
    println!("cargo:rustc-check-cfg=cfg(gate)");
    if Path::new("src/gate/mod.rs").exists() {
        println!("cargo:rustc-cfg=gate");
    }
}
