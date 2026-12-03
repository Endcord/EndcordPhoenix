//! Endcord's control panel. A local page — served to 127.0.0.1 only — to turn plugins on and off, edit their settings,
//! and watch what the loader found, hooked and runs. It only reads and writes the files under Endcord's home, so it
//! works whether or not Discord is running.

mod api;
mod server;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use endcord_common::{Config, Paths};

const HELP: &str = "endcord — Endcord's control panel

usage: endcord [--home <dir>] [--port <n>] [--no-open]

Serves a local page to turn plugins on and off, edit their settings, and watch
what the loader found, hooked and runs. Binds 127.0.0.1 only.";

fn main() -> ExitCode {
    let mut home: Option<PathBuf> = None;
    let mut ports = vec![8787u16, 8788, 8789, 0];
    let mut open = true;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--home" => home = args.next().map(PathBuf::from),
            "--port" => match args.next().and_then(|port| port.parse::<u16>().ok()) {
                Some(port) => ports = vec![port],
                None => {
                    eprintln!("--port needs a number");
                    return ExitCode::from(2);
                }
            },
            "--no-open" => open = false,
            "--help" | "-h" => {
                println!("{HELP}");
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("unknown argument {other}");
                return ExitCode::from(2);
            }
        }
    }

    let paths = home.map(Paths::at).unwrap_or_else(Paths::discover);
    _ = Config::seed_if_missing(&paths);

    let listener = match server::bind(&ports) {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("couldn't start the control panel: {error}");
            return ExitCode::from(1);
        }
    };
    let url = format!("http://{}/", listener.local_addr().map(|address| address.to_string()).unwrap_or_else(|_| "127.0.0.1:8787".into()));
    println!("Endcord control panel: {url}");
    println!("reading {}", paths.root.display());
    if open {
        open_browser(&url);
    }

    let paths = Arc::new(paths);
    let handler: Arc<server::Handler> = Arc::new(move |request| api::handle(&paths, request));
    server::serve(listener, handler);
    ExitCode::SUCCESS
}

#[cfg(windows)]
fn open_browser(url: &str) {
    _ = std::process::Command::new("cmd").args(["/C", "start", "", url]).spawn();
}

#[cfg(not(windows))]
fn open_browser(_url: &str) {}
