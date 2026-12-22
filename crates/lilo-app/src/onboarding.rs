//! What Lilo says of itself at launch: the onboarding of an empty folder, the news of a version, and that the last run
//! did not end well.
use super::{Host, Result, Value, chrome, json};
use lilo_core::handler::app::AppCore;
use lilo_store::settings::Settings;
use std::cell::Cell;

const COMPLETED: &str = "onboardingCompleted";
const STEP: &str = "onboardingStep";
pub(super) const INVITED: &str = "didPromptDefaultBrowser";
/// "false" while Lilo runs.
const CLEAN: &str = "sessionCleanShutdown";
/// The newest version whose news were shown.
const NEWS: &str = "whatsNewVersion";

pub(super) struct Launch {
    crashed: Cell<bool>,
    /// Whether this run looked for news to show by itself.
    looked: Cell<bool>,
}

/// The app's version, from the file its builds take it from.
pub(super) fn version() -> &'static str {
    include_str!("../../../Xcode/Configs/Base.xcconfig")
        .lines()
        .find_map(|line| line.strip_prefix("MARKETING_VERSION = "))
        .expect("the app has a version")
}

fn parts(version: &str) -> Option<Vec<u32>> {
    version.split('.').map(|part| part.parse().ok()).collect()
}

fn newer(version: &str, settings: &Settings) -> bool {
    let shown = settings.get(NEWS, |shown| shown.and_then(parts));
    parts(version).is_some_and(|version| shown.is_none_or(|shown| version > shown))
}

impl Launch {
    /// A folder without a space is new: it gets the onboarding, and its version is no news.
    pub fn new(home: &AppCore) -> Self {
        let settings = &home.settings;
        if settings.get(COMPLETED, |done| done.is_none()) {
            let fresh = home.index().spaces().is_empty();
            settings.set(COMPLETED, Some(if fresh { "false" } else { "true" }));
            if fresh {
                settings.set(NEWS, Some(version()));
            }
        }
        let crashed = settings.get(CLEAN, |clean| clean == Some("false"));
        settings.set(CLEAN, Some("false"));
        Self {
            crashed: Cell::new(crashed),
            looked: Cell::default(),
        }
    }

    pub fn end(home: &AppCore) {
        home.settings.set(CLEAN, Some("true"));
    }

    /// What the first interface to be up hears after a crash.
    pub fn recovery(&self) -> Option<&'static [u8]> {
        let crashed = self.crashed.take();
        crashed.then_some(br#"{"event":"crashRecoveryDetected"}"#)
    }

    /// The event that shows the news: asked from the menu, or once a run, for a version not seen yet, by the window in
    /// `front`.
    fn news(&self, settings: &Settings, action: &str, front: bool) -> Option<String> {
        let version = version();
        let automatic = action == "requestWhatsNew";
        if automatic && !(front && !self.looked.replace(true) && newer(version, settings)) {
            return None;
        }
        Some(format!(
            r#"{{"event":"openWhatsNew","version":"{version}","automatic":{automatic}}}"#
        ))
    }
}

/// Runs an onboarding command, and returns its reply.
fn onboard(settings: &Settings, action: &str, payload: &Value<'_>) -> Option<Vec<u8>> {
    match action {
        "setOnboardingStep" => {
            if let Some(step) = payload.get("step").and_then(Value::as_i64) {
                settings.set(STEP, Some(&step.to_string()));
            }
        }
        "completeOnboarding" => {
            settings.set(COMPLETED, Some("true"));
            settings.set(STEP, None);
            // The onboarding has its own step for the default browser.
            settings.set(INVITED, Some("true"));
        }
        "dismissDefaultBrowserInvite" => settings.set(INVITED, Some("true")),
        _ => {
            let show = settings.get(COMPLETED, |done| done == Some("false"));
            let step: u32 = settings.get(STEP, |step| step?.parse().ok()).unwrap_or(0);
            let mut out = format!(
                r#"{{"event":"onboardingState","show":{show},"step":{step},"highRefreshDisplay":true,"usage":"#
            )
            .into_bytes();
            settings.get("onboardingUsage", |usage| {
                json::string(&mut out, usage.unwrap_or("browse"));
            });
            out.push(b'}');
            return Some(out);
        }
    }
    None
}

impl Host {
    pub(super) fn onboard(&self, action: &str, payload: &Value<'_>) {
        if let Some(state) = onboard(&self.app.profiles.home.settings, action, payload) {
            chrome::send(self.id, &state);
        }
    }

    pub(super) fn whats_new(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let settings = &self.app.profiles.home.settings;
        match action {
            "whatsNewPresented" => {
                let shown = payload.get("version").and_then(Value::as_str);
                if let Some(shown) = shown.filter(|shown| newer(shown, settings)) {
                    settings.set(NEWS, Some(shown));
                }
                self.window.focus_embedded(self.child, "")?;
            }
            "dismissWhatsNew" => self.focus(self.page())?,
            _ => {
                let front = self.app.front().is_some_and(|front| front.id == self.id);
                if let Some(event) = self.app.launch.news(settings, action, front) {
                    chrome::send(self.id, event.as_bytes());
                }
            }
        }
        Ok(())
    }

    /// Lilo has no updater of its own here: Settings says so.
    pub(super) fn updater_status(&self) {
        let version = version();
        let event = format!(
            r#"{{"event":"updaterStatus","version":"{version}","webKitVersion":"","webKitFork":false,"available":false,"automatic":false,"lastCheck":null}}"#
        );
        chrome::send(self.id, event.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lilo_core::handler::{Core, Opening};
    use std::{path::PathBuf, sync::Arc};

    fn folder(name: &str) -> (PathBuf, AppCore) {
        let dir = std::env::temp_dir().join(format!("lilo-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let home = AppCore::open(&dir).unwrap();
        (dir, home)
    }

    #[test]
    fn an_empty_folder_is_onboarded_from_the_step_it_left_until_it_completes() {
        let (dir, home) = folder("onboarding");
        let settings = &home.settings;
        let run = |action, payload: &str| {
            let payload = json::parse(payload).unwrap();
            let reply = onboard(settings, action, &payload)?;
            let state = json::parse(&reply).unwrap().into_owned();
            let get = |key| state.get(key).cloned().unwrap();
            assert_eq!(get("event").as_str(), Some("onboardingState"));
            assert_eq!(get("usage").as_str(), Some("browse"));
            Some((get("show").truthy(), get("step").as_i64().unwrap()))
        };
        let state = || run("getOnboardingState", "{}").unwrap();
        let _ = Launch::new(&home);
        assert_eq!(state(), (true, 0));
        assert_eq!(run("setOnboardingStep", r#"{"step":3}"#), None);
        let _ = Launch::new(&home);
        assert_eq!(state(), (true, 3));
        run("completeOnboarding", "{}");
        assert_eq!(state(), (false, 0));
        settings.set(INVITED, None);
        run("dismissDefaultBrowserInvite", "{}");
        assert!(settings.get(INVITED, |invited| invited == Some("true")));
        drop(home);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn news_show_once_a_run_to_who_had_an_older_version() {
        let (dir, home) = folder("news");
        let settings = &home.settings;
        let fresh = Launch::new(&home);
        assert_eq!(fresh.news(settings, "requestWhatsNew", true), None);
        let menu = fresh.news(settings, "showWhatsNew", true).unwrap();
        assert!(menu.contains("openWhatsNew") && menu.contains(r#""automatic":false"#));

        settings.set(NEWS, Some("0.9.9"));
        let launch = Launch::new(&home);
        assert_eq!(launch.news(settings, "requestWhatsNew", false), None);
        let news = launch.news(settings, "requestWhatsNew", true).unwrap();
        assert!(news.contains(r#""automatic":true"#) && news.contains(version()));
        assert_eq!(launch.news(settings, "requestWhatsNew", true), None);
        assert!(newer("0.10.0", settings) && !newer("0.9.10-beta", settings));
        drop(home);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_run_that_did_not_end_is_a_crash_reported_once() {
        let (dir, home) = folder("crash");
        assert_eq!(Launch::new(&home).recovery(), None);
        let after = Launch::new(&home);
        assert!(
            after
                .recovery()
                .unwrap()
                .ends_with(br#""crashRecoveryDetected"}"#)
        );
        assert_eq!(after.recovery(), None);
        Launch::end(&home);
        assert_eq!(Launch::new(&home).recovery(), None);
        drop(home);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_folder_with_a_space_was_onboarded() {
        let (dir, home) = folder("used");
        let home = Arc::new(home);
        let core = Core::open_profile(&home, home.first_profile(), |_| {}).unwrap();
        core.open_window(1, Opening::Last).unwrap();
        let _ = Launch::new(&home);
        assert!(home.settings.get(COMPLETED, |done| done == Some("true")));
        drop(core);
        lilo_store::drain();
        std::fs::remove_dir_all(dir).unwrap();
    }
}
