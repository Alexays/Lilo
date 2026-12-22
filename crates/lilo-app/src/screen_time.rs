//! The web pages on screen, told to the system's Screen Time, which covers those the user's limits block.
use super::{App, Host, Id, Rc, Result, addons, chrome, page};
use stitch_sdk::window::UsagePage;

pub(super) fn listen() {
    page::on_address(|tab| {
        if let Some(app) = addons::app() {
            app.tell_screen_time(tab);
        }
    });
}

/// `private` keeps the limits and records nothing.
fn told(url: &str, private: bool) -> Option<UsagePage> {
    let web = url.starts_with("https://") || url.starts_with("http://");
    web.then(|| UsagePage {
        url: url.to_owned(),
        private,
    })
}

impl App {
    /// `tab` went to another address, or an agent took it or left it.
    pub fn tell_screen_time(&self, tab: Id) {
        if let Some(window) = chrome::displaying(tab)
            && let Some(host) = self.windows().iter().find(|host| host.id == window)
        {
            host.tell_screen_time();
        }
    }
}

impl Host {
    /// Tells the page of each pane. The browsing of an agent is not the user's. From the source tree nothing is told:
    /// the pages of tests never reach the user's record.
    pub(super) fn tell_screen_time(&self) {
        if !self.app.package.shipped {
            return;
        }
        let private = self.private_space().is_some();
        for (name, tab) in self.panes.shown() {
            let state = page::view(tab).and_then(|view| view.state().ok());
            let private = private || self.app.drives(tab);
            let page = state.and_then(|state| told(state.url(), private));
            // Refused for a malformed address, and where the system has no such record.
            let _ = self.window.report_usage(self.child, name, page.as_ref());
        }
    }

    /// A page the system covers goes silent.
    pub(super) fn follow_limits(self: &Rc<Self>) {
        let host = Rc::downgrade(self);
        self.window.on_usage_blocked(move |name, blocked| {
            if blocked && let Some(host) = host.upgrade() {
                host.silence(name).unwrap_or_else(Self::alert);
            }
        });
    }

    fn silence(&self, name: &str) -> Result<()> {
        let mut shown = self.panes.shown();
        if let Some((_, tab)) = shown.find(|&(pane, _)| pane == name) {
            self.core().pause_media(tab)?;
        }
        Ok(())
    }
}

#[test]
fn only_web_pages_are_told_and_a_private_one_says_so() {
    let page = told("https://example.com/a", true).unwrap();
    assert!(page.private);
    assert_eq!(page.url, "https://example.com/a");
    assert!(!told("http://example.com/", false).unwrap().private);
    for own in ["", "about:blank", "file:///tmp/a.html"] {
        assert_eq!(told(own, false), None);
    }
}
