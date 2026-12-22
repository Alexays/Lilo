//! Screen shares as the window has them: the choice of a screen or a window, and the shared tabs, which run out of sight.
use super::{
    App, Host, Result, Value, addons, chrome, parse_id, tabs::item, tools::back, words::say,
};
use lilo_core::chrome::share::{self, News, Pick};
use stitch_sdk::{
    DisplaySource, SourceEntry, SourcesError, ViewVisibility,
    window::{Dialog, MenuItem, ScreenSources, Shell, WindowApp},
};

/// How far below the window's top the sources are listed.
const TOP: f64 = 96.;
/// The setting that says the system asked the user for the right to record the screen.
const ASKED: &str = "screenRecordingAsked";

pub(super) fn listen() {
    // Told inside the engine's delivery, where no tab can change place.
    share::on_news(|news| {
        WindowApp::post(move || {
            let Some(app) = addons::app() else { return };
            let done = match news {
                News::Changed => app.run_shared(),
                News::Forward(id) => app.front().map_or(Ok(()), |host| host.go_to_tab(id)),
            };
            done.unwrap_or_else(Host::alert);
        });
    });
}

/// The menu of what there is to share: the screens, then the windows. Each command is a place in `found`.
fn menu(found: &[SourceEntry], windows_only: bool) -> Vec<MenuItem> {
    let (mut screens, mut windows) = (Vec::new(), Vec::new());
    for (at, entry) in found.iter().enumerate() {
        if matches!(entry.source, DisplaySource::Screen(_)) {
            let name = say("Screen %d").replace("%d", &(screens.len() + 1).to_string());
            screens.push(item(&name, at.to_string()));
        } else {
            let title = entry.title.trim();
            let name = if title.is_empty() || title == entry.app {
                entry.app.clone()
            } else {
                format!("{}: {title}", entry.app)
            };
            windows.push(item(&name, at.to_string()));
        }
    }
    if windows_only {
        return windows;
    }
    if !screens.is_empty() && !windows.is_empty() {
        screens.push(MenuItem::Separator);
    }
    screens.extend(windows);
    screens
}

impl App {
    /// A shared tab runs out of sight, or its share would stand still; it freezes there again once the share is over.
    pub fn run_shared(&self) -> Result<()> {
        let shared = share::shared();
        let mut running = self.sharing.borrow_mut();
        let Some(host) = self
            .front()
            .filter(|_| !shared.is_empty() || !running.is_empty())
        else {
            return Ok(());
        };
        let mut known = std::mem::take(&mut *running);
        known.extend(&shared);
        known.sort_unstable();
        known.dedup();
        for id in known {
            let shares = shared.contains(&id);
            let hidden = chrome::displaying(id).is_none();
            if hidden {
                let next = if shares {
                    ViewVisibility::Visible
                } else {
                    ViewVisibility::Frozen
                };
                host.set_visibility(id, next)?;
            }
            // One on screen that is no longer shared freezes when it leaves it.
            if shares || !hidden {
                running.push(id);
            }
        }
        Ok(())
    }
}

impl Host {
    /// Runs a command of screen shares; false for another.
    pub(super) fn share_action(&self, action: &str, payload: &Value<'_>) -> Result<bool> {
        match action {
            "tabShare.resolve" => {
                if let Some((pick, sound)) = share::resolve(&self.core(), self.id, payload) {
                    let window = self.id;
                    ScreenSources::default().list(move |found| {
                        back(window, move |host| host.offer_sources(pick, sound, found));
                    });
                }
            }
            "stopTabShare" => {
                let token = payload.get("token").and_then(Value::as_str);
                if let Some(tab) = token.and_then(parse_id) {
                    share::stop(tab)?;
                }
            }
            "shareTabInstead" => {
                let id = |key| payload.get(key).and_then(Value::as_str).and_then(parse_id);
                if let (Some(call), Some(tab)) = (id("token"), id("tabId"))
                    && let Some(profile) = self.app.profile_of(call)
                {
                    share::switch(&profile.core, call, tab)?;
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn offer_sources(
        &self,
        pick: Pick,
        sound: bool,
        found: std::result::Result<Vec<SourceEntry>, SourcesError>,
    ) -> Result<()> {
        let found = match found {
            Ok(found) => found,
            Err(SourcesError::Denied) => {
                // The system asks once, in a dialog of its own; later refusals are Lilo's to explain.
                let settings = &self.app.profiles.home.settings;
                if settings.get(ASKED, |asked| asked.is_none()) {
                    settings.set(ASKED, Some("true"));
                    ScreenSources::request();
                    return Ok(());
                }
                let title = say("Lilo may not record the screen.");
                let why = say("Allow Lilo in System Settings, then share again.");
                if Dialog::confirm(&title, &why, &say("Open System Settings"), &say("Cancel"))? {
                    Shell::open_external(
                        "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_ScreenCapture",
                    )?;
                }
                return Ok(());
            }
            Err(SourcesError::Unavailable) => return Ok(()),
        };
        let items = menu(&found, pick.windows_only());
        let (width, _) = self.window.content_size();
        let chosen = self.window.popup_menu(&items, width / 2., TOP)?;
        let chosen = chosen.and_then(|at| found.get(at.parse::<usize>().ok()?));
        if let Some(entry) = chosen {
            pick.share(entry.source, sound);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stitch_sdk::window::MenuAction;

    #[test]
    fn the_screens_come_before_the_windows_unless_the_page_leaves_them_out() {
        let entry = |source, title: &str, app: &str| SourceEntry {
            source,
            title: title.into(),
            app: app.into(),
        };
        let found = [
            entry(DisplaySource::Window(9), "Plan", "Editor"),
            entry(DisplaySource::Screen(1), "", ""),
            entry(DisplaySource::Window(8), "", "Player"),
        ];
        let rows = |windows_only| {
            let row = |item: &MenuItem| match item {
                MenuItem::Item {
                    title,
                    action: MenuAction::Command(at),
                    ..
                } => format!("{title}={at}"),
                _ => "-".to_owned(),
            };
            menu(&found, windows_only)
                .iter()
                .map(row)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            rows(false),
            ["Screen 1=1", "-", "Editor: Plan=0", "Player=2"]
        );
        assert_eq!(rows(true), ["Editor: Plan=0", "Player=2"]);
    }
}
