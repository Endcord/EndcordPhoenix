//! Asking the control panel to show a page. The Endcord entries in Discord's settings sidebar open the panel at the
//! matching page; the click writes `panel-request.json` and starts `endcord.exe --page <page>`. A panel that is already
//! running brings its window forward, and the page reads the request on its next poll and switches to it. A request is
//! acted on once: the page remembers the time of the last one it followed.

use std::fs;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{Paths, write_atomic};

/// The pages a request may name: the panel's own tabs
pub const PAGES: &[&str] = &["overview", "plugins", "packs", "themes", "updates", "notifications", "log", "settings"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelRequest {
    pub page: String,
    /// Unix milliseconds: tells a new request from one already followed
    pub at: u64,
}

impl Paths {
    pub fn panel_request(&self) -> PathBuf {
        self.root.join("panel-request.json")
    }
}

/// The page a sidebar entry or a `--page` argument names, when it is one the panel has. Accepts a few aliases the
/// in-client entries use ("endcord" is the overview, "updater" the updates page).
pub fn page_named(name: &str) -> Option<&'static str> {
    let name = name.trim().to_ascii_lowercase();
    let name = match name.as_str() {
        "endcord" | "home" => "overview",
        "updater" | "update" => "updates",
        "theme" => "themes",
        "plugin" => "plugins",
        other => other,
    };
    PAGES.iter().copied().find(|page| *page == name)
}

/// Writes a request for `page`. A page the panel doesn't have is refused before anything is written.
pub fn request_page(paths: &Paths, page: &str, at: u64) -> io::Result<PanelRequest> {
    let Some(page) = page_named(page) else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a panel page"));
    };
    let request = PanelRequest { page: page.to_owned(), at };
    write_atomic(&paths.panel_request(), &serde_json::to_vec(&request).map_err(io::Error::other)?)?;
    Ok(request)
}

/// The last request, when there is a valid one
pub fn last_request(paths: &Paths) -> Option<PanelRequest> {
    let request: PanelRequest = serde_json::from_slice(&fs::read(paths.panel_request()).ok()?).ok()?;
    page_named(&request.page).is_some().then_some(request)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> Paths {
        let root = std::env::temp_dir().join(format!("endcord-request-{name}-{}", std::process::id()));
        _ = fs::remove_dir_all(&root);
        Paths::at(root)
    }

    #[test]
    fn aliases_map_to_panel_pages() {
        assert_eq!(page_named("Endcord"), Some("overview"));
        assert_eq!(page_named("Updater"), Some("updates"));
        assert_eq!(page_named("plugins"), Some("plugins"));
        assert_eq!(page_named("Themes"), Some("themes"));
        assert_eq!(page_named("../x"), None);
    }

    #[test]
    fn a_request_round_trips_and_a_bad_page_writes_nothing() {
        let paths = scratch("round");
        assert!(request_page(&paths, "nowhere", 1).is_err());
        assert!(!paths.panel_request().exists());
        request_page(&paths, "Updater", 42).unwrap();
        assert_eq!(last_request(&paths), Some(PanelRequest { page: "updates".into(), at: 42 }));
        fs::write(paths.panel_request(), br#"{"page":"evil","at":1}"#).unwrap();
        assert_eq!(last_request(&paths), None, "a hand-written bad page is ignored");
        _ = fs::remove_dir_all(&paths.root);
    }
}
