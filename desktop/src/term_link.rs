//! `omher://terminal/<link id>` links opened from outside (a browser or another app). The OS
//! hands the link to omher through the deep-link plugin (on Windows and Linux a second launch carries it, and the
//! single-instance plugin passes it to the running omher). omher only ever takes a link of exactly that shape: the id
//! is 10 characters of lowercase base32 and nothing else may follow it. A link that passes brings the main window to
//! the front and goes to the page as the bare id (event `term-link`); the page opens the TERMINALS session with that
//! id, or says it is not on this computer. Nothing is started, typed or read here.

use tauri::{AppHandle, Emitter, Manager, Runtime};

/// The link id in `url` when it is `omher://terminal/<id>` (one trailing slash allowed), else None.
pub fn link_id(url: &str) -> Option<String> {
    let rest = url.trim().strip_prefix("omher://terminal/")?;
    let id = rest.strip_suffix('/').unwrap_or(rest);
    let ok = id.len() == 10 && id.bytes().all(|b| b.is_ascii_lowercase() || (b'2'..=b'7').contains(&b));
    ok.then(|| id.to_string())
}

/// A TERMINALS session's link id alone, as [`link_id`] checks it: exactly 10 characters of lowercase base32.
pub fn is_link_id(id: &str) -> bool {
    link_id(&format!("omher://terminal/{id}")).as_deref() == Some(id)
}

#[derive(Default)]
pub struct TermLinks;

impl TermLinks {
    /// Return the ids of the links among `urls` that pass.
    pub fn push<'a>(&self, urls: impl IntoIterator<Item = &'a str>) -> Vec<String> {
        urls.into_iter().filter_map(link_id).collect()
    }
}

/// Links the OS handed over: the ones that pass are queued, sent to the page and bring the window forward.
pub fn arrived<R: Runtime>(app: &AppHandle<R>, urls: &[String]) {
    let Some(links) = app.try_state::<TermLinks>() else { return };
    let ids = links.push(urls.iter().map(String::as_str));
    if ids.is_empty() {
        return;
    }
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
    for id in ids {
        let _ = app.emit("term-link", id);
    }
}

#[cfg(test)]
mod tests {
    use super::{link_id, TermLinks};

    #[test]
    fn takes_only_a_terminal_link_with_a_well_formed_id() {
        assert_eq!(link_id("omher://terminal/abcdefgh23").as_deref(), Some("abcdefgh23"));
        assert_eq!(link_id(" omher://terminal/abcdefgh23/ ").as_deref(), Some("abcdefgh23"));
        for bad in [
            "omher://terminal/abcdefgh2",
            "omher://terminal/abcdefgh234",
            "omher://terminal/ABCDEFGH23",
            "omher://terminal/abcdefgh01",
            "omher://terminal/abcdefgh23?x=1",
            "omher://terminal/abcdefgh23#x",
            "omher://terminal/abcdefgh23/x",
            "omher://terminal/abcdefgh23//",
            "omher://terminal/../abcdefgh",
            "omher://terminal/abcdéfgh23",
            "omher://bot/abcdefgh23",
            "omher:terminal/abcdefgh23",
            "https://terminal/abcdefgh23",
            "file:///etc/passwd",
            "",
        ] {
            assert_eq!(link_id(bad), None, "{bad}");
        }
    }

    #[test]
    fn keeps_only_well_formed_links() {
        let q = TermLinks;
        assert_eq!(q.push(["omher://terminal/aaaaaaaaaa", "omher://evil/x", "omher://terminal/bbbbbbbbbb/"]), vec!["aaaaaaaaaa", "bbbbbbbbbb"]);
    }
}
