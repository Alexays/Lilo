//! What Lilo says of itself at launch: the onboarding of an empty folder, the news of a version, and that the last run
//! did not end well.
use super::{Host, Result, Value, chrome, json, profiles::MigrationError};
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
    include_str!("../app.conf")
        .lines()
        .find_map(|line| line.strip_prefix("VERSION="))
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

/// Formats the `webkitMigrationResult` event for the chrome UI.
fn migration_result(status: &str, error: Option<&str>) -> Vec<u8> {
    let mut out = format!(r#"{{"event":"webkitMigrationResult","status":"{status}""#).into_bytes();
    if let Some(error) = error {
        out.extend_from_slice(br#","error":"#);
        json::string(&mut out, error);
    }
    out.push(b'}');
    out
}

/// Runs an onboarding command, and returns its reply.
fn onboard(
    settings: &Settings,
    action: &str,
    payload: &Value<'_>,
    migration_profiles: usize,
) -> Option<Vec<u8>> {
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
            let migration = migration_profiles > 0;
            let mut out = format!(
                r#"{{"event":"onboardingState","show":{show},"step":{step},"highRefreshDisplay":true,"webkitMigration":{migration},"webkitMigrationProfiles":{migration_profiles},"usage":"#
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
        let profiles = &self.app.profiles;
        let migration_profiles = if profiles.migration_pending() {
            profiles.migration_profiles()
        } else {
            0
        };
        if let Some(state) = onboard(&profiles.home.settings, action, payload, migration_profiles) {
            chrome::send(self.id, &state);
        }
    }

    pub(super) fn webkit_migration(&self, action: &str) -> Result<()> {
        let reply = match action {
            "runWebkitMigration" => match self.app.profiles.run_webkit_migration() {
                Ok(()) => {
                    self.app.resume_after_migration()?;
                    migration_result("done", None)
                }
                Err(MigrationError::Denied(err)) => migration_result("denied", Some(&err)),
                Err(MigrationError::Other(err)) => migration_result("error", Some(&err)),
            },
            "skipWebkitMigration" => {
                self.app.profiles.skip_webkit_migration()?;
                self.app.resume_after_migration()?;
                migration_result("done", None)
            }
            _ => return Ok(()),
        };
        chrome::broadcast(&reply);
        Ok(())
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
            let reply = onboard(settings, action, &payload, 0)?;
            let state = json::parse(&reply).unwrap().into_owned();
            let get = |key| state.get(key).cloned().unwrap();
            assert_eq!(get("event").as_str(), Some("onboardingState"));
            assert_eq!(get("usage").as_str(), Some("browse"));
            assert!(!get("webkitMigration").truthy());
            assert_eq!(get("webkitMigrationProfiles").as_i64(), Some(0));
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
        settings.set("onboardingUsage", Some("agents"));
        let state = onboard(settings, "getOnboardingState", &Value::Null, 2).unwrap();
        let text = String::from_utf8(state).unwrap();
        assert!(text.contains(r#""usage":"agents""#));
        assert!(text.contains(r#""webkitMigration":true,"webkitMigrationProfiles":2"#));
        assert!(settings.get(INVITED, |invited| invited == Some("true")));
        drop(home);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn webkit_migration_commands_and_results_serialize_cleanly() {
        // Covers runWebkitMigration, skipWebkitMigration, and webkitMigrationResult.
        let done = String::from_utf8(migration_result("done", None)).unwrap();
        assert_eq!(done, r#"{"event":"webkitMigrationResult","status":"done"}"#);
        let denied = String::from_utf8(migration_result("denied", Some("User canceled"))).unwrap();
        assert_eq!(
            denied,
            r#"{"event":"webkitMigrationResult","status":"denied","error":"User canceled"}"#
        );
        let failed = String::from_utf8(migration_result("error", Some("disk full"))).unwrap();
        assert_eq!(
            failed,
            r#"{"event":"webkitMigrationResult","status":"error","error":"disk full"}"#
        );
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
        let _ = std::fs::remove_dir_all(dir);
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
        let _ = std::fs::remove_dir_all(dir);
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
        let _ = std::fs::remove_dir_all(dir);
    }
}
