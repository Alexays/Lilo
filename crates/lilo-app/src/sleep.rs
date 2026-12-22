//! Hidden pages sleep past the number kept, and tabs left for long go to the archive. Both wait for a page to leave the
//! screen or for the time the next one is due: nothing runs in between.
use super::{App, Host, Id, Rc, Result, Value, chrome, words::say};
use lilo_core::handler::media;
use std::time::Duration;
use stitch_sdk::{json, window::WindowApp};

const MINUTE: i64 = 60_000;

/// The hidden pages kept awake, and for how long, by the `lifecyclePreset` setting.
fn kept(preset: Option<&str>) -> (usize, i64) {
    match preset {
        Some("aggressive") => (4, 10 * MINUTE),
        Some("conservative") => (24, i64::MAX),
        _ => (12, i64::MAX),
    }
}

impl App {
    /// Rests soon: once the switch that hid a page is over, and the launch.
    pub fn rest_soon(self: &Rc<Self>) -> Result<()> {
        if self.rests_soon.replace(true) {
            return Ok(());
        }
        let app = Rc::downgrade(self);
        let delay = Duration::from_secs(if self.started.get() { 1 } else { 5 });
        WindowApp::after(delay, move || {
            if let Some(app) = app.upgrade() {
                app.rests_soon.set(false);
                app.rest(None).unwrap_or_else(Host::alert);
            }
        })?;
        Ok(())
    }

    /// Puts hidden pages to sleep, all of them when `keep` is 0, and archives the tabs left for long.
    pub fn rest(self: &Rc<Self>, keep: Option<usize>) -> Result<()> {
        if self.closed.get() {
            return Ok(());
        }
        let now = super::tabs::now();
        let windows = self.windows();
        let glanced = windows.iter().filter_map(|w| w.glanced.get());
        let seen: Vec<Id> = glanced.chain(chrome::share::shared()).collect();
        let mut next = None;
        let mut drowsy = Vec::new();
        for (index, profile) in self.profiles.opened().iter().enumerate() {
            let (archived, due) = profile.core.archive_left(&seen)?;
            next = next.into_iter().chain(due).min();
            for (space, tabs) in archived {
                self.release(&tabs)?;
                for tab in tabs {
                    profile.core.forget_history(space, tab)?;
                }
                for window in self.showing(space) {
                    chrome::send(window.id, &window.core().archived_tabs(window.id));
                }
            }
            let pages = profile.core.drowsy().into_iter();
            drowsy.extend(pages.map(|(left, tab)| (left, index, tab)));
        }
        drowsy.retain(|(_, _, tab)| !seen.contains(tab));
        drowsy.sort_unstable_by(|a, b| b.cmp(a));
        let (kept, idle) = self.profiles.home.settings.get("lifecyclePreset", kept);
        let awake = |&(left, _, _): &(i64, usize, Id)| now - left < idle;
        let awake = drowsy.iter().take_while(|page| awake(page)).count();
        let asleep = drowsy.split_off(awake.min(keep.unwrap_or(kept)));
        for (index, profile) in self.profiles.opened().iter().enumerate() {
            let own = asleep.iter().filter(|&&(_, owner, _)| owner == index);
            let own: Vec<Id> = own.map(|&(_, _, tab)| tab).collect();
            if !own.is_empty() {
                profile.core.sleep(&own)?;
            }
        }
        let first = drowsy.last().filter(|_| idle < i64::MAX);
        let first = first.map(|(left, _, _)| left + idle);
        next.into_iter()
            .chain(first)
            .min()
            .map_or(Ok(()), |due| self.rest_by(due, now))
    }

    /// Rests again at `due`, unless it does before.
    fn rest_by(self: &Rc<Self>, due: i64, now: i64) -> Result<()> {
        if self.rests_at.get().is_some_and(|at| at <= due) {
            return Ok(());
        }
        self.rests_at.set(Some(due));
        let app = Rc::downgrade(self);
        let delay = Duration::from_millis(u64::try_from(due - now).unwrap_or_default());
        WindowApp::after(delay, move || {
            if let Some(app) = app.upgrade().filter(|app| app.rests_at.get() == Some(due)) {
                app.rests_at.set(None);
                app.rest(None).unwrap_or_else(Host::alert);
            }
        })?;
        Ok(())
    }
}

impl Host {
    pub(super) fn sleep_all(&self, action: &str) -> Result<()> {
        self.app.rest(Some(0))?;
        if action == "forceLifecycleTrim" {
            let mut event = br#"{"event":"settingsActionCompleted","action":"forceLifecycleTrim","level":"info","message":"#.to_vec();
            json::string(&mut event, &say("Memory trim completed"));
            event.push(b'}');
            chrome::send(self.id, &event);
        } else {
            self.list_processes();
        }
        Ok(())
    }

    pub(super) fn media(&self, action: &str, id: Option<Id>, payload: &Value<'_>) -> Result<()> {
        let Some(id) = id else {
            media::tell(Some(self.id));
            return Ok(());
        };
        let owner = self.app.profiles.opened();
        let owner = owner
            .iter()
            .find(|p| p.core.with_tabs(|tabs| tabs.node(id).is_some()));
        let Some(owner) = owner else { return Ok(()) };
        match action {
            "controlMedia" if payload.get("action").and_then(Value::as_str) == Some("pause") => {
                owner.core.pause_media(id)?;
            }
            "muteTab" | "unmuteTab" => owner.core.mute(id, action == "muteTab"),
            _ => {}
        }
        Ok(())
    }
}

#[test]
fn a_preset_no_longer_known_keeps_the_balanced_numbers() {
    assert_eq!(kept(None), kept(Some("balanced")));
    assert_eq!(kept(Some("gone")), kept(Some("balanced")));
    assert!(kept(Some("aggressive")).0 < kept(None).0);
}
