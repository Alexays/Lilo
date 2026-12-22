//! Pages the window makes ready before it shows them, files it opens and the report of a page that hangs.
use super::{Host, Id, Result, page, surfaces::detached, web_url};
use lilo_core::{chrome, outside::outside};
use lilo_store::{import::host, tabs::Field};
use std::{
    cell::{Cell, RefCell},
    fmt::Write as _,
};
use stitch_sdk::{ViewConfig, ViewHandle, ViewState, ViewVisibility, window::FileDialogOptions};

/// The command bar's top hit, loading for the blank tab it would replace.
struct Preload {
    tab: Id,
    url: String,
    page: page::Hosted,
}

#[derive(Default)]
pub(super) struct Early {
    preload: RefCell<Option<Preload>>,
    /// The tab whose page runs out of sight, which its surface takes over or `rest` freezes.
    awake: Cell<Option<Id>>,
}

impl Early {
    pub fn clear(&self) {
        self.preload.take();
        self.awake.take();
    }
}

/// `text` in a URL: every byte escaped but the unreserved ones and `kept`.
pub(super) fn escaped(text: &str, kept: u8) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) || byte == kept {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// The new issue's address. Only the page's origin goes in: a path or query can hold tokens.
fn report(version: &str, url: &str, extensions: &[&str]) -> String {
    let host = host(url).filter(|_| web_url(url));
    let origin = host.as_ref().map(|host| {
        let scheme = url.split("://").next().unwrap_or_default();
        format!("{scheme}://{host}")
    });
    let extensions = match extensions {
        [] => "none".to_owned(),
        names => names.join(", "),
    };
    let title = format!(
        "[Bug] {} keeps freezing",
        host.as_deref().unwrap_or("A page")
    );
    let actual = format!(
        "The page stopped responding twice in a row.\n\nURL: {}\nEnabled extensions: {extensions}",
        origin.unwrap_or_default()
    );
    let mut out =
        String::from("https://github.com/Alexays/Lilo/issues/new?template=bug_report.yml");
    for (key, value) in [
        ("title", &*title),
        ("lilo-version", version),
        ("actual", &*actual),
    ] {
        let _ = write!(out, "&{key}={}", escaped(value, b'-'));
    }
    out
}

impl Host {
    /// The active tab, when it waits for its first page.
    pub(super) fn blank_tab(&self) -> Option<Id> {
        let id = self.active()?;
        let core = self.core();
        let blank = core.with_tabs(|tabs| {
            let tab = tabs.node(id)?.tab()?;
            let web = matches!(tab.get(Field::Kind), None | Some("web"));
            Some(web && tab.get(Field::Url).is_none_or(str::is_empty))
        });
        blank.filter(|blank| *blank).map(|_| id)
    }

    /// Loads `url` out of sight when the window is on a blank tab, else only connects to its site. Any other call drops
    /// the page loaded before.
    pub(super) fn preload(&self, url: &str) -> Result<()> {
        let early = &self.early.preload;
        if early
            .borrow()
            .as_ref()
            .is_some_and(|early| early.url == url)
        {
            return Ok(());
        }
        early.take();
        if !url.starts_with("http") {
            return Ok(());
        }
        let (profile, mut state) = self.view_context(self.private_space())?;
        let Some(tab) = self.blank_tab() else {
            profile.preconnect(url)?;
            return Ok(());
        };
        state.visibility = ViewVisibility::Hidden;
        state.requests.permission = true;
        state.requests.geolocation = true;
        let page = page::Hosted::new(&self.core(), &ViewConfig::new(profile, url, state))?;
        let url = url.to_owned();
        early.replace(Some(Preload { tab, url, page }));
        Ok(())
    }

    /// The page loaded ahead for `tab` when it goes to `url`; it runs until it is on screen.
    pub(super) fn take_preload(&self, tab: Id, url: &str) -> Option<page::Hosted> {
        let early = self.early.preload.take();
        let early = early.filter(|early| early.tab == tab && early.url == url)?;
        self.early.awake.set(Some(tab));
        Some(early.page)
    }

    /// Wakes the page a slide to `space` ends on, so that it is laid out when it shows. Any call puts the last one back.
    pub(super) fn prepare_space(&self, space: Option<Id>) -> Result<()> {
        self.rest();
        let Some(space) = space.filter(|&space| Some(space) != self.space()) else {
            return Ok(());
        };
        let active = self
            .app
            .profiles
            .opened()
            .into_iter()
            .find_map(|profile| profile.core.with_tabs(|tabs| tabs.active(self.id, space)));
        // Another window showing the tab keeps its page.
        let active = active.filter(|&id| chrome::displaying(id).is_none());
        if let Some(id) = active {
            self.set_visibility(id, ViewVisibility::Visible)?;
            self.early.awake.set(Some(id));
        }
        Ok(())
    }

    /// Ends what was made ready and did not show; a page that did freezes again once it leaves the screen.
    pub(super) fn rest(&self) {
        if let Some(id) = self.early.awake.take() {
            // Its page can have ended meanwhile.
            let _ = self.set_visibility(id, ViewVisibility::Frozen);
        }
        let active = self.active();
        let mut early = self.early.preload.borrow_mut();
        drop(early.take_if(|early| Some(early.tab) != active));
    }

    /// What the page of `id` does while no surface shows it.
    pub(super) fn set_visibility(&self, id: Id, visibility: ViewVisibility) -> Result<()> {
        let ViewState {
            width,
            height,
            scale,
            ..
        } = detached(&self.window);
        page::tell(id, |state| {
            (state.width, state.height, state.scale) = (width, height, scale);
            state.visibility = visibility;
        })?;
        Ok(())
    }

    pub(super) fn open_files(&self) -> Result<()> {
        let options = FileDialogOptions {
            allows_multiple: true,
            ..FileDialogOptions::default()
        };
        for path in outside().open_file(&options)? {
            if let Some(path) = path.to_str() {
                self.new_tab(&format!("file://{}", escaped(path, b'/')), false)?;
            }
        }
        Ok(())
    }

    /// Opens a new issue about the shown page, filled in with what is known.
    pub(super) fn report_hang(&self) -> Result<()> {
        let state = self.page().view().map(ViewHandle::state).transpose()?;
        let profile = self.profile();
        let url = report(
            super::onboarding::version(),
            state.as_ref().map_or("", |state| state.url()),
            &profile.addons.borrow().names(),
        );
        self.new_tab(&outside().address(&url), false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_keeps_the_page_s_path_and_query_out() {
        let url = report(
            "1.2",
            "https://user:pw@app.example.com/a?token=secret",
            &["One", "Two & 3"],
        );
        assert!(url.contains("title=%5BBug%5D%20app.example.com%20keeps%20freezing"));
        assert!(url.contains("URL%3A%20https%3A%2F%2Fapp.example.com%0AEnabled"));
        assert!(url.contains("lilo-version=1.2&"));
        assert!(url.ends_with("One%2C%20Two%20%26%203"), "{url}");
        for private in ["secret", "token", "user", "pw"] {
            assert!(!url.contains(private), "{url}");
        }
        assert!(report("1.2", "", &[]).contains("A%20page%20keeps%20freezing"));
    }

    #[test]
    fn a_file_s_address_escapes_what_a_url_reads() {
        let path = "/a b/é#1?.html";
        assert_eq!(escaped(path, b'/'), "/a%20b/%C3%A9%231%3F.html");
    }
}
