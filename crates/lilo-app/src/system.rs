//! What the system says of the app and asks of it: the default browser, its hints on looks and power, the Dock's menu,
//! the keys heard outside pages, and the other apps.
use super::{App, Cell, Host, Rc, Value, WindowApp, chrome, json, onboarding::INVITED, words::say};
use lilo_core::outside::outside;
use lilo_store::settings::Settings;
use stitch_sdk::window::{KeyEvent, META, MenuItem, RunningApp, Shell, SystemHints};

/// Hears a key before the menus and the pages, and says whether it takes it.
pub(super) type Keys = Rc<dyn Fn(&KeyEvent) -> bool>;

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

pub fn follow(runtime: &WindowApp) {
    runtime.on_system_hints(|now| {
        for event in hints(now) {
            chrome::broadcast(event.as_bytes());
        }
    });
    runtime.on_dock_menu(dock);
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

    pub(super) fn name_apps(&self, action: &str, payload: &Value<'_>) {
        let event = if action == "getRunningApps" {
            running(&Shell::running_apps())
        } else {
            let ids = payload.get("ids").and_then(Value::as_array);
            names(ids.unwrap_or_default(), Shell::app_name)
        };
        chrome::send(self.id, &event);
    }

    pub(super) fn default_browser(&self, action: &str) {
        let status = default_browser(
            &self.app.profiles.home.settings,
            outside().is_default_browser(),
        );
        chrome::send(self.id, status.as_bytes());
        if action == "setDefaultBrowser" {
            let app = Rc::downgrade(&self.app);
            let window = self.id;
            let asked = outside().make_default_browser(Box::new(move |done| {
                if let Some(app) = app.upgrade() {
                    let status = default_browser(&app.profiles.home.settings, done);
                    chrome::broadcast(status.as_bytes());
                }
                answer(window, done);
            }));
            if asked.is_err() {
                answer(self.id, false);
            }
        }
    }
}

fn answer(window: u64, done: bool) {
    let message = if done {
        "Lilo is now your default browser"
    } else {
        "Lilo was not set as the default browser"
    };
    completed(window, "setDefaultBrowser", message, done);
}

/// Tells `window` how an action of the settings or the diagnostics ended.
pub(super) fn completed(window: u64, action: &str, message: &str, done: bool) {
    let level = if done { "info" } else { "error" };
    let mut out = format!(
        r#"{{"event":"settingsActionCompleted","action":"{action}","level":"{level}","message":"#
    )
    .into_bytes();
    json::string(&mut out, &say(message));
    out.push(b'}');
    chrome::send(window, &out);
}

/// `runningApps`, without the system's own.
fn running(apps: &[RunningApp]) -> Vec<u8> {
    let mut out = br#"{"event":"runningApps","apps":["#.to_vec();
    for app in apps.iter().filter(|app| !app.id.starts_with("com.apple.")) {
        if !out.ends_with(b"[") {
            out.push(b',');
        }
        out.extend_from_slice(br#"{"bundleId":"#);
        json::string(&mut out, &app.id);
        out.extend_from_slice(br#","name":"#);
        json::string(&mut out, &app.name);
        out.push(b'}');
    }
    out.extend_from_slice(b"]}");
    out
}

/// `appNames`. Every id gets an answer, its own for an app not installed, so that the interface asks once.
fn names(ids: &[Value<'_>], name: impl Fn(&str) -> Option<String>) -> Vec<u8> {
    let mut out = br#"{"event":"appNames","names":{"#.to_vec();
    for id in ids.iter().filter_map(Value::as_str) {
        if !out.ends_with(b"{") {
            out.push(b',');
        }
        json::string(&mut out, id);
        out.push(b':');
        json::string(&mut out, name(id).as_deref().unwrap_or(id));
    }
    out.extend_from_slice(b"}}");
    out
}

impl App {
    pub fn show_theme(&self) {
        if let Some(runtime) = self.runtime() {
            let dark = |theme: Option<&str>| match theme {
                Some("dark") => Some(true),
                Some("light") => Some(false),
                _ => None,
            };
            runtime.set_appearance(self.profiles.home.settings.get("theme", dark));
        }
    }

    /// Gives the app's keys to `handler`. Without one only ⌘ is heard, which shows where a hovered link would open.
    pub fn hear_keys(self: &Rc<Self>, handler: Option<Keys>) {
        let handler = handler.unwrap_or_else(|| {
            let app = Rc::downgrade(self);
            let last = Cell::new(None);
            Rc::new(move |event| {
                if app.upgrade().is_some_and(|app| app.hold_to_quit(event)) {
                    return true;
                }
                let modifiers = match event {
                    KeyEvent::Down(key) | KeyEvent::Up(key) => key.modifiers,
                    KeyEvent::Modifiers(modifiers) => *modifiers,
                };
                let down = modifiers & META != 0;
                if last.replace(Some(down)) != Some(down)
                    && let Some(front) = app.upgrade().and_then(|app| app.front())
                {
                    let event = format!(r#"{{"event":"commandKeyChanged","down":{down}}}"#);
                    chrome::send(front.id, event.as_bytes());
                }
                false
            })
        });
        self.keys.replace(Some(handler));
    }

    /// Whether the app's keys take `event`, which then reaches no menu and no page.
    pub fn press(&self, event: &KeyEvent) -> bool {
        // The handler can put another in its place.
        let keys = self.keys.borrow().clone();
        keys.is_some_and(|keys| keys(event))
    }

    /// The keys of New Little Window open one from any app, unless the settings say no.
    pub fn hear_anywhere(self: &Rc<Self>) {
        // Its keys are free again before they are asked for.
        drop(self.hot_key.take());
        let settings = &self.profiles.home.settings;
        if settings.get("littleWindowHotKey", |on| on == Some("false")) {
            return;
        }
        let keys = self.shortcuts.borrow().first("littleWindow.new");
        if let Some((runtime, keys)) = self.runtime().zip(keys) {
            let app = Rc::downgrade(self);
            let heard = runtime.on_hot_key(&keys, move || {
                if let Some(app) = app.upgrade().filter(|app| !app.closed.get()) {
                    app.open_little(None).unwrap_or_else(Host::alert);
                }
            });
            // Refused, the menu's shortcut still works in Lilo.
            self.hot_key.replace(heard.ok());
        }
    }
}

impl super::Browser {
    /// Whether every app gives Lilo the keys that open a Little window.
    pub fn hears_anywhere(&self) -> bool {
        self.app.hot_key.borrow().is_some()
    }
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
    fn running_apps_and_app_names_reach_the_interface() {
        let app = |name: &str, id: &str| RunningApp {
            name: name.into(),
            id: id.into(),
            icon: Vec::new(),
        };
        let apps = [
            app("Finder", "com.apple.finder"),
            app("One \"1\"", "com.example.one"),
            app("Two", "com.example.two"),
        ];
        let event = json::parse(&running(&apps)).unwrap().into_owned();
        let apps = event.get("apps").and_then(Value::as_array).unwrap();
        let ids: Vec<_> = apps
            .iter()
            .map(|app| app.get("bundleId").unwrap().as_str())
            .collect();
        assert_eq!(ids, [Some("com.example.one"), Some("com.example.two")]);

        let ids = json::parse(r#"["com.example.one","com.example.gone"]"#).unwrap();
        let known = |id: &str| (id == "com.example.one").then(|| "One".to_owned());
        let event = names(ids.as_array().unwrap(), known);
        assert_eq!(
            String::from_utf8(event).unwrap(),
            r#"{"event":"appNames","names":{"com.example.one":"One","com.example.gone":"com.example.gone"}}"#
        );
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
