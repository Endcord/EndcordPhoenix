#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Endcord's control panel. A local page — served to 127.0.0.1 only — to turn plugins on and off, edit their settings,
//! and watch what the loader found, hooked and runs. It only reads and writes the files under Endcord's home, so it
//! works whether or not Discord is running.
//!
//! On Windows the page opens in its own WebView2 window with a tray icon and a Ctrl+Shift+E shortcut. `--browser` opens
//! the default browser instead, and `--no-open` serves without any UI, which is what a background start uses.

mod api;
mod server;
mod updater;
#[cfg(windows)]
mod window;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use endcord_common::{Config, Paths};

const HELP: &str = "endcord — Endcord's control panel

usage: endcord [--home <dir>] [--port <n>] [--page <page>] [--no-open] [--hidden] [--browser]

Serves a local page to turn plugins on and off, edit their settings, and watch
what the loader found, hooked and runs. Binds 127.0.0.1 only.

  --no-open   serve without opening a window or browser
  --hidden    open the window in the tray instead of on screen
  --browser   open the page in the default browser instead of the panel window
  --page      show this page: overview, plugins, packs, themes, updates,
              notifications, log or settings (Discord's Endcord entries use it)";

fn main() -> ExitCode {
    let mut home: Option<PathBuf> = None;
    let mut ports = vec![8787u16, 8788, 8789, 0];
    let mut open = true;
    let mut hidden = false;
    let mut browser = false;
    let mut page: Option<String> = None;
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
            "--hidden" => hidden = true,
            "--browser" => browser = true,
            "--page" => match args.next() {
                Some(name) if endcord_common::request::page_named(&name).is_some() => page = Some(name),
                _ => {
                    eprintln!("--page needs one of: {}", endcord_common::request::PAGES.join(", "));
                    return ExitCode::from(2);
                }
            },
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

    // A page request is written before anything else, so a panel that is already running picks it up on its next poll
    // and a new one opens on it.
    if let Some(page) = &page {
        let paths = home.clone().map(Paths::at).unwrap_or_else(Paths::discover);
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or(0);
        _ = endcord_common::request::request_page(&paths, page, at);
        hidden = false;
    }

    #[cfg(windows)]
    if open && !browser && window::exists() {
        // A second start would serve a second copy of the same page on another port. Bring the open panel forward
        // instead; a hidden start leaves it where it is.
        if !hidden {
            window::show_existing();
        }
        return ExitCode::SUCCESS;
    }

    let paths = home.map(Paths::at).unwrap_or_else(Paths::discover);
    _ = Config::seed_if_missing(&paths);
    // A new release can add built-in plugins; put them in the existing config, off, so the panel lists them.
    let mut config = Config::load(&paths);
    if config.sync_builtins() {
        _ = config.save(&paths);
    }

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

    let paths = Arc::new(paths);
    let handler_paths = Arc::clone(&paths);
    let handler: Arc<server::Handler> = Arc::new(move |request| api::handle(&handler_paths, request));
    let serving = std::thread::spawn(move || server::serve(listener, handler));

    if open {
        #[cfg(windows)]
        {
            if browser {
                open_browser(&url);
            } else {
                match window::run(&url, &paths.root, hidden) {
                    Ok(()) => return ExitCode::SUCCESS,
                    Err(problem) => {
                        eprintln!("the panel window couldn't open: {problem}");
                        eprintln!("falling back to the default browser");
                        open_browser(&url);
                    }
                }
            }
        }
        #[cfg(not(windows))]
        {
            let _ = browser;
            open_browser(&url);
        }
    }

    _ = serving.join();
    ExitCode::SUCCESS
}

#[cfg(windows)]
fn open_browser(url: &str) {
    _ = std::process::Command::new("cmd").args(["/C", "start", "", url]).spawn();
}

#[cfg(not(windows))]
fn open_browser(_url: &str) {}
