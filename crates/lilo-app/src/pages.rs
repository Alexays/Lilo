//! Pages the window makes ready before it shows them, files it opens and the report of a page that hangs.
use super::{Host, Id, Result, page, surfaces::detached, web_url};
use lilo_core::{chrome, outside::outside};
use lilo_store::{
    import::host,
    tabs::{Field, Section},
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    fmt::Write as _,
    time::{Duration, Instant},
};
use stitch_sdk::{ViewConfig, ViewHandle, ViewState, ViewVisibility, window::FileDialogOptions};

/// How long an origin stays warm before another hover or boot preconnects it again.
const PRECONNECT_COOLDOWN: Duration = Duration::from_secs(30);
/// Upper bound on tracked warmed origins per window.
const WARMED_CAP: usize = 32;
/// Most unique `https://` favorite/pinned origins warmed shortly after a window paints.
const COLD_WARM_ORIGINS: usize = 6;

/// The command bar's top hit, loading for the blank tab it would replace or for a new `Cmd+T` tab.
struct Preload {
    tab: Option<Id>,
    space: Option<Id>,
    url: String,
    page: page::Hosted,
}

#[derive(Default)]
pub(super) struct Early {
    preload: RefCell<Option<Preload>>,
    /// The tab whose page runs out of sight, which its surface takes over or `rest` freezes.
    awake: Cell<Option<Id>>,
    /// Recently preconnected origins, rate-limited and bounded so repeated hovers cost nothing.
    warmed: RefCell<HashMap<String, Instant>>,
}

impl Early {
    pub fn clear(&self) {
        self.preload.take();
        self.awake.take();
        self.warmed.borrow_mut().clear();
    }

    /// Records `origin` as warmed at `now` and returns whether a fresh preconnect should run.
    fn should_warm(&self, origin: &str, now: Instant) -> bool {
        let mut warmed = self.warmed.borrow_mut();
        if warmed
            .get(origin)
            .is_some_and(|at| now.saturating_duration_since(*at) < PRECONNECT_COOLDOWN)
        {
            return false;
        }
        if warmed.len() >= WARMED_CAP {
            warmed.retain(|_, at| now.saturating_duration_since(*at) < PRECONNECT_COOLDOWN);
            if warmed.len() >= WARMED_CAP
                && let Some(oldest) = warmed
                    .iter()
                    .min_by_key(|&(_, at)| *at)
                    .map(|(k, _)| k.clone())
            {
                warmed.remove(&oldest);
            }
        }
        warmed.insert(origin.to_owned(), now);
        true
    }
}

/// Normalized `http(s)://host[:port]` origin for `preconnect`, stripping credentials, path, and query.
fn origin_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = if scheme.eq_ignore_ascii_case("https") {
        "https"
    } else if scheme.eq_ignore_ascii_case("http") {
        "http"
    } else {
        return None;
    };
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, hp)| hp);
    if host_port.is_empty()
        || host_port
            .bytes()
            .any(|b| b <= b' ' || b == b'\\' || b == 0x7f)
    {
        return None;
    }
    Some(format!("{scheme}://{}", host_port.to_ascii_lowercase()))
}

/// Deduplicated `https://` origins in priority order, capped at `limit`, for post-launch preconnect.
fn collect_warm_origins<'a>(urls: impl IntoIterator<Item = &'a str>, limit: usize) -> Vec<String> {
    let mut origins = Vec::with_capacity(limit);
    for url in urls {
        if origins.len() >= limit {
            break;
        }
        let Some(origin) = origin_of(url).filter(|origin| origin.starts_with("https://")) else {
            continue;
        };
        if !origins.iter().any(|known| known == &origin) {
            origins.push(origin);
        }
    }
    origins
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

    /// Preconnects up to `COLD_WARM_ORIGINS` unique `https://` origins from the active regular
    /// space's favorites and pinned tabs once the window is visually ready.
    pub(super) fn warm_origins(&self) {
        if self.app.profiles.migration_pending()
            || self.private_space().is_some()
            || !self
                .core()
                .settings
                .get("preloadTopHit", |value| value != Some("false"))
        {
            return;
        }
        let Some(space) = self.space() else { return };
        let origins = self.core().with_tabs(|tabs| {
            let (mut bookmarked, mut pinned) = (Vec::new(), Vec::new());
            tabs.walk(space, |id, node, _| {
                if !matches!(node.section, Section::Bookmarked | Section::Pinned)
                    || tabs.locked(id)
                    || page::view(id).is_some()
                {
                    return;
                }
                let Some(tab) = node.tab() else { return };
                if !matches!(tab.get(Field::Kind), None | Some("web")) {
                    return;
                }
                if let Some(url) = tab.get(Field::Url).filter(|url| !url.is_empty()) {
                    if node.section == Section::Bookmarked {
                        bookmarked.push(url.to_owned());
                    } else {
                        pinned.push(url.to_owned());
                    }
                }
            });
            collect_warm_origins(
                bookmarked.iter().chain(&pinned).map(String::as_str),
                COLD_WARM_ORIGINS,
            )
        });
        for origin in origins {
            let _ = self.warm_origin(None, &origin);
        }
    }

    /// Preconnects `url`'s origin in `private` (or the regular session), rate-limited per origin.
    pub(super) fn warm_origin(&self, private: Option<Id>, url: &str) -> Result<()> {
        let Some(origin) = origin_of(url) else {
            return Ok(());
        };
        if !self.early.should_warm(&origin, Instant::now()) {
            return Ok(());
        }
        self.session(private)?.preconnect(&origin)?;
        Ok(())
    }

    /// Loads `url` out of sight when the window is on a blank tab or opening a new `Cmd+T` tab,
    /// else only warms its origin. Any other call drops the page loaded before.
    pub(super) fn preload(&self, url: &str, for_new_tab: bool) -> Result<()> {
        let space = self.space();
        let target_tab = self.blank_tab();
        let early = &self.early.preload;
        if early.borrow().as_ref().is_some_and(|early| {
            early.url == url && early.space == space && early.tab == target_tab
        }) {
            return Ok(());
        }
        early.take();
        if !url.starts_with("http") {
            return Ok(());
        }
        let private = self.private_space();
        if target_tab.is_none() && !for_new_tab {
            return self.warm_origin(private, url);
        }
        let (profile, mut state) = self.view_context(private)?;
        state.visibility = ViewVisibility::Hidden;
        state.requests.permission = true;
        state.requests.geolocation = true;
        let page = page::Hosted::new(&self.core(), &ViewConfig::new(profile, url, state))?;
        early.replace(Some(Preload {
            tab: target_tab,
            space,
            url: url.to_owned(),
            page,
        }));
        Ok(())
    }

    /// The page loaded ahead for `tab` (or a new tab when `None`) when it goes to `url`.
    pub(super) fn take_preload(&self, tab: Option<Id>, url: &str) -> Option<page::Hosted> {
        let space = self.space();
        let early = self.early.preload.take();
        let early =
            early.filter(|early| early.tab == tab && early.space == space && early.url == url)?;
        if let Some(id) = tab {
            self.early.awake.set(Some(id));
        }
        Some(early.page)
    }

    /// Marks `tab` as running out of sight until its surface mounts it or `rest` freezes it.
    pub(super) fn keep_awake(&self, tab: Id) {
        self.early.awake.set(Some(tab));
    }

    /// Readies a hovered tab: wakes a loaded frozen view offscreen, or warms the origin of an
    /// unloaded tab or favorite. Passing `None` lets any prepared tab rest.
    pub(super) fn prepare_tab(&self, tab: Option<Id>) -> Result<()> {
        self.rest();
        let Some(id) = tab.filter(|&id| chrome::displaying(id).is_none()) else {
            return Ok(());
        };
        if page::view(id).is_some() {
            self.set_visibility(id, ViewVisibility::Visible)?;
            self.early.awake.set(Some(id));
            return Ok(());
        }
        let target = self.core().with_tabs(|tabs| {
            if tabs.locked(id) {
                return None;
            }
            let node = tabs.node(id)?;
            let tab = node.tab()?;
            let web = matches!(tab.get(Field::Kind), None | Some("web"));
            let url = tab.get(Field::Url).filter(|url| web && !url.is_empty())?;
            let private = tabs
                .space(node.space)
                .is_some_and(|space| space.props.private)
                .then_some(node.space);
            Some((private, url.to_owned()))
        });
        if let Some((private, url)) = target {
            let _ = self.warm_origin(private, &url);
        }
        Ok(())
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
        let (active, space) = (self.active(), self.space());
        let mut early = self.early.preload.borrow_mut();
        drop(early.take_if(|early| {
            early.space != space || early.tab.is_some_and(|tab| Some(tab) != active)
        }));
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

    #[test]
    fn origin_of_normalizes_http_and_strips_credentials_and_path() {
        assert_eq!(
            origin_of("HTTPS://user:pw@GitHub.COM:443/org/repo?x=1#top").as_deref(),
            Some("https://github.com:443")
        );
        assert_eq!(
            origin_of("http://Example.ORG/path").as_deref(),
            Some("http://example.org")
        );
        assert_eq!(origin_of("file:///tmp/a.html"), None);
        assert_eq!(origin_of("about:blank"), None);
        assert_eq!(origin_of("https://bad host/"), None);
    }

    #[test]
    fn early_warm_rate_limits_and_bounds_tracked_origins() {
        let early = Early::default();
        let t0 = Instant::now();
        assert!(early.should_warm("https://a.example", t0));
        assert!(!early.should_warm("https://a.example", t0 + Duration::from_secs(10)));
        assert!(early.should_warm("https://a.example", t0 + PRECONNECT_COOLDOWN));

        for i in 0..40 {
            early.should_warm(
                &format!("https://s{i}.example"),
                t0 + PRECONNECT_COOLDOWN + Duration::from_millis(i),
            );
        }
        assert!(early.warmed.borrow().len() <= WARMED_CAP);
    }

    #[test]
    fn collect_warm_origins_prefers_https_deduplicates_and_caps() {
        let urls = [
            "https://GitHub.com/org/a",
            "https://github.com/org/b",
            "http://insecure.example/",
            "file:///tmp/local.html",
            "https://two.example/x",
            "https://three.example/x",
            "https://four.example/x",
            "https://five.example/x",
            "https://six.example/x",
            "https://seven.example/x",
        ];
        assert_eq!(
            collect_warm_origins(urls, COLD_WARM_ORIGINS),
            vec![
                "https://github.com",
                "https://two.example",
                "https://three.example",
                "https://four.example",
                "https://five.example",
                "https://six.example",
            ]
        );
    }
}
