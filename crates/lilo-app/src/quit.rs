//! Quitting: by a hold of the shortcut when the settings ask for one, and what is erased on the way out.
use super::{
    App, Host, chrome, json,
    shortcuts::{combo, display},
    words::say,
};
use std::{
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use stitch_sdk::{
    DataKinds,
    window::{KeyEvent, Quit, Shortcut, WindowApp},
};

const HOLD: Duration = Duration::from_secs(1);
/// A clear that takes longer goes on when its profile next opens.
const CLEAR: Duration = Duration::from_secs(5);

/// The keys of the quit shortcut, with the modifiers they were pressed with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Keys {
    #[default]
    Up,
    Held(u8, Instant),
    /// Held to the end: what they repeat asks for nothing more.
    Spent(u8),
}

impl Keys {
    fn hear(self, event: &KeyEvent, now: Instant, quits: impl Fn(&Shortcut) -> bool) -> Self {
        match (self, event) {
            (Self::Up, KeyEvent::Down(press)) if quits(press) => Self::Held(press.modifiers, now),
            (Self::Held(..) | Self::Spent(_), KeyEvent::Down(press)) if !quits(press) => Self::Up,
            (Self::Held(..) | Self::Spent(_), KeyEvent::Up(_)) => Self::Up,
            (Self::Held(held, _) | Self::Spent(held), KeyEvent::Modifiers(modifiers))
                if modifiers & held != held =>
            {
                Self::Up
            }
            _ => self,
        }
    }
}

impl App {
    /// Quits as the menu's item does.
    pub(super) fn quit(&self) {
        if self.may_quit(Quit::User)
            && let Some(runtime) = self.runtime()
        {
            runtime.stop();
        }
    }

    /// Whether `event` is the quit shortcut's, which then waits for the end of the hold.
    pub(super) fn hold_to_quit(self: &Rc<Self>, event: &KeyEvent) -> bool {
        let settings = &self.profiles.home.settings;
        let quits = |press: &Shortcut| {
            settings.get("holdToQuit", |on| on == Some("true"))
                && combo(press).is_some_and(|combo| {
                    let shortcuts = self.shortcuts.borrow();
                    shortcuts
                        .owner(&combo)
                        .is_some_and(|action| action.id == "app.quit")
                })
        };
        let keys = self.hold.get().hear(event, Instant::now(), quits);
        self.hold_changed(keys).unwrap_or_else(Host::alert);
        matches!(event, KeyEvent::Down(_)) && keys != Keys::Up
    }

    /// Another app gets the release of the keys once it has the focus.
    pub(super) fn end_hold(self: &Rc<Self>) {
        if matches!(self.hold.get(), Keys::Held(..)) {
            self.hold_changed(Keys::Up).unwrap_or_else(Host::alert);
        }
    }

    fn hold_changed(self: &Rc<Self>, keys: Keys) -> super::Result<()> {
        let before = self.hold.replace(keys);
        if before == keys {
            return Ok(());
        }
        if matches!(before, Keys::Held(..)) {
            chrome::broadcast(br#"{"event":"quitHeld","label":null}"#);
        }
        if let Keys::Held(modifiers, _) = keys {
            if let Some(front) = self.front() {
                let shortcuts = self.shortcuts.borrow();
                let shown = shortcuts.keys("app.quit").first();
                let shown = shown.map_or_else(String::new, |keys| display(keys));
                let mut event = br#"{"event":"quitHeld","label":"#.to_vec();
                json::string(&mut event, &say("Hold %@ to Quit").replace("%@", &shown));
                event.push(b'}');
                chrome::send(front.id, &event);
            }
            let app = Rc::downgrade(self);
            WindowApp::after(HOLD, move || {
                if let Some(app) = app.upgrade().filter(|app| app.hold.get() == keys) {
                    let ended = app.hold_changed(Keys::Spent(modifiers));
                    ended.unwrap_or_else(Host::alert);
                    app.quit();
                }
            })?;
        }
        Ok(())
    }

    /// Erases what sites keep in every profile, opened or not, if the settings ask for it. The pages are gone by then,
    /// so none writes again.
    pub(super) fn clear_on_quit(&self) -> super::Result<()> {
        if self.profiles.migration_pending() || self.profiles.ephemeral_only() {
            return Ok(());
        }
        let home = &self.profiles.home;
        if !home
            .settings
            .get("clearSiteDataOnQuit", |on| on == Some("true"))
        {
            return Ok(());
        }
        let mut result = Ok(());
        // Each clear holds it until it ends.
        let clearing = Arc::new(());
        for id in home.profiles() {
            let asked = self.profiles.load(id, false).and_then(|profile| {
                let Some(web) = profile.web_handle() else {
                    return Ok(());
                };
                let clearing = Arc::clone(&clearing);
                Ok(web.clear_data(DataKinds::ALL, None, 0, move |_| drop(clearing))?)
            });
            result = result.and(asked);
        }
        if let Some(runtime) = self.runtime() {
            runtime.run_until(CLEAR, || Arc::strong_count(&clearing) == 1);
        }
        result
    }
}

#[test]
fn only_the_quit_shortcut_held_to_the_end_quits() {
    use stitch_sdk::window::{META, SHIFT};
    let now = Instant::now();
    let press = |key: &str| {
        KeyEvent::Down(Shortcut {
            key: key.into(),
            modifiers: META,
            page_first: false,
        })
    };
    let hear = |keys: Keys, event| keys.hear(&event, now, |press| press.key == "q");
    let held = hear(Keys::Up, press("q"));
    assert_eq!(held, Keys::Held(META, now));
    assert_eq!(hear(Keys::Up, press("w")), Keys::Up);
    for keys in [held, Keys::Spent(META)] {
        assert_eq!(hear(keys, press("q")), keys, "a repeat begins nothing");
        assert_eq!(hear(keys, KeyEvent::Modifiers(META | SHIFT)), keys);
        assert_eq!(hear(keys, KeyEvent::Modifiers(SHIFT)), Keys::Up);
        assert_eq!(hear(keys, press("w")), Keys::Up);
        let KeyEvent::Down(key) = press("q") else {
            return;
        };
        assert_eq!(hear(keys, KeyEvent::Up(key)), Keys::Up);
    }
    // The next press is another hold: the timer of the first one knows it is not its own.
    let later = now + HOLD;
    assert_ne!(Keys::Up.hear(&press("q"), later, |_| true), held);
}
