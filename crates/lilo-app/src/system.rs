//! What the system says of the app and asks of it: the default browser, its hints on looks and power, the Dock's menu.
use super::{App, Host, Rc, Result, WindowApp, chrome, onboarding::INVITED, words::say};
use lilo_store::settings::Settings;
use stitch_sdk::window::{MenuItem, Shell, SystemHints};

fn hints(hints: SystemHints) -> [String; 2] {
    let (constrained, reduce) = (hints.low_power, hints.reduce_transparency);
    [
        format!(r#"{{"event":"powerModeChanged","constrained":{constrained}}}"#),
        format!(r#"{{"event":"reduceTransparencyChanged","reduce":{reduce}}}"#),
    ]
}

/// The interface invites once to make Lilo the default browser.
fn default_browser(settings: &Settings, is_default: bool) -> String {
    let invites = !is_default && settings.get(INVITED, |invited| invited != Some("true"));
    format!(
        r#"{{"event":"defaultBrowserStatusLoaded","isDefault":{is_default},"shouldInvite":{invites}}}"#
    )
}

impl App {
    pub fn follow_system(self: &Rc<Self>, runtime: &WindowApp) {
        runtime.on_system_hints(|now| {
            for event in hints(now) {
                chrome::broadcast(event.as_bytes());
            }
        });
        runtime.on_dock_menu(dock);
    }
}

fn dock() -> Vec<MenuItem> {
    let item = |title, command: &str| super::tabs::item(&say(title), command.into());
    vec![
        item("New Tab", "newTab"),
        item("New Private Space", "newPrivateSpace"),
        item("New Window", "newWindow"),
        item("New Little Window", "newLittleWindow"),
    ]
}

impl Host {
    pub(super) fn tell_hints(&self) {
        for event in hints(WindowApp::system_hints()) {
            chrome::send(self.id, event.as_bytes());
        }
    }

    pub(super) fn default_browser(&self, action: &str) -> Result<()> {
        let status = default_browser(
            &self.app.profiles.home.settings,
            Shell::is_default_browser(),
        );
        chrome::send(self.id, status.as_bytes());
        if action == "setDefaultBrowser" {
            let app = Rc::downgrade(&self.app);
            let window = self.id;
            let asked = Shell::make_default_browser(move |done| {
                if let Some(app) = app.upgrade() {
                    let status = default_browser(&app.profiles.home.settings, done);
                    chrome::broadcast(status.as_bytes());
                }
                answer(window, done);
            });
            if asked.is_err() {
                answer(self.id, false);
            }
        }
        Ok(())
    }
}

fn answer(window: u64, done: bool) {
    let (message, level) = if done {
        ("Lilo is now your default browser", "info")
    } else {
        ("Lilo was not set as the default browser", "error")
    };
    let mut out =
        br#"{"event":"settingsActionCompleted","action":"setDefaultBrowser","message":"#.to_vec();
    super::json::string(&mut out, &say(message));
    out.extend_from_slice(format!(r#","level":"{level}"}}"#).as_bytes());
    chrome::send(window, &out);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_invite_to_be_the_default_browser_comes_once() {
        let (dir, shortcuts) = crate::shortcuts::tests::open("default-browser");
        let settings = &shortcuts.settings;
        let status = |is_default| default_browser(settings, is_default);
        assert!(status(false).starts_with(r#"{"event":"defaultBrowserStatusLoaded""#));
        assert!(status(false).contains(r#""shouldInvite":true"#));
        assert!(status(true).contains(r#""isDefault":true,"shouldInvite":false"#));
        settings.set(INVITED, Some("true"));
        assert!(status(false).contains(r#""isDefault":false,"shouldInvite":false"#));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_system_s_hints_reach_the_interface() {
        let [power, look] = hints(SystemHints {
            low_power: true,
            reduce_transparency: false,
        });
        assert_eq!(power, r#"{"event":"powerModeChanged","constrained":true}"#);
        assert_eq!(
            look,
            r#"{"event":"reduceTransparencyChanged","reduce":false}"#
        );
    }

    #[test]
    fn the_dock_s_menu_runs_commands_of_the_menu_bar() {
        use stitch_sdk::window::MenuAction;
        let run = |item: &MenuItem| match item {
            MenuItem::Item {
                action: MenuAction::Command(command),
                ..
            } => command.clone(),
            _ => String::new(),
        };
        let commands: Vec<_> = dock().iter().map(run).collect();
        for command in ["newTab", "newPrivateSpace", "newWindow", "newLittleWindow"] {
            assert!(commands.iter().any(|known| known == command), "{command}");
        }
    }
}
