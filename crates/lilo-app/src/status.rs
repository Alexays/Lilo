//! The item of the menu bar, there only while Lilo stays open for agents without a window, or while what works keeps
//! the machine awake.
use super::{
    App, Host, Id, Rc,
    tabs::{item, message, placeholder},
    terminal,
    words::say,
};
use lilo_core::{
    agents::permissions,
    handler::{agents::shown, media, tabs::format_id},
    outside::outside,
};
use std::{
    cell::{Cell, RefCell},
    time::Duration,
};
use stitch_sdk::window::{ActivationPolicy, MenuAction, MenuIcon, MenuItem, StatusItem, WindowApp};

/// How long the item outlives what it tells, so that commands that follow each other do not make it blink.
const LINGER: Duration = Duration::from_millis(1500);

#[derive(Default)]
pub(super) struct Status {
    item: RefCell<Option<StatusItem>>,
    /// The last window closed, and agents may still come.
    background: Cell<bool>,
    ending: Cell<bool>,
}

/// `awake` lists the tabs and the agents at work, none when nothing holds the machine awake.
fn menu(background: bool, awake: Option<Vec<MenuItem>>) -> Vec<MenuItem> {
    let mut menu = Vec::new();
    if background {
        menu.push(placeholder("Open for agents"));
        menu.push(item(&say("Show Lilo"), "showLilo".into()));
    }
    if let Some(rows) = awake {
        if background {
            menu.push(MenuItem::Separator);
        }
        menu.push(placeholder("Staying awake"));
        menu.extend(rows);
        menu.push(MenuItem::Separator);
        let mut sleep = item(&say("Let sleep"), "letSleep".into());
        if let MenuItem::Item { tooltip, .. } = &mut sleep {
            *tooltip = Some(say("Until the next command starts"));
        }
        menu.push(sleep);
    }
    if background {
        menu.push(MenuItem::Separator);
        menu.push(MenuItem::new(&say("Quit Lilo"), MenuAction::Quit, None));
    }
    menu
}

impl App {
    /// Shows the item, or takes it away, as what is on now asks for.
    pub fn show_status(&self) {
        let status = &self.status;
        let background = status.background.get();
        if !background && !self.terminals.holds_awake() {
            if status.item.borrow().is_some() && !status.ending.replace(true) {
                let _ = WindowApp::after(LINGER, || {
                    if let Some(app) = terminal::app() {
                        app.status.ending.set(false);
                        if !app.status.background.get() && !app.terminals.holds_awake() {
                            app.status.item.take();
                        }
                    }
                });
            }
            return;
        }
        let icon = if background { "sparkles" } else { "moon.zzz" };
        let icon = MenuIcon::Symbol(icon.into());
        if let Some(item) = &*status.item.borrow() {
            return item.set_icon(Some(&icon));
        }
        let open = || terminal::app().map_or_else(Vec::new, |app| app.status_menu());
        let choose = |command: &str| {
            if let Some(app) = terminal::app() {
                app.choose_status(command);
            }
        };
        let item = outside().show_status(&icon, Box::new(open), Box::new(choose));
        status.item.replace(item.ok());
    }

    pub fn end_status(&self) {
        self.status.item.take();
    }

    fn status_menu(&self) -> Vec<MenuItem> {
        let awake = self.terminals.holds_awake().then(|| {
            let working = self.terminals.working().into_iter();
            working.filter_map(|id| self.working_row(id)).collect()
        });
        menu(self.status.background.get(), awake)
    }

    /// What a private space runs is not named outside its window.
    fn working_row(&self, id: Id) -> Option<MenuItem> {
        let (profile, space, _) = self.holder(id)?;
        if self.profiles.owns(space) {
            return None;
        }
        if let Some((_, title)) = profile.core.with_tabs(|tabs| shown(tabs, id)) {
            let reveal = message("revealTerminal", &[("tabId", &format_id(id))]);
            return Some(item(&title, reveal));
        }
        let task = profile.core.folder_in(id, space)?;
        Some(item(
            &task,
            message("switchSpace", &[("id", &format_id(space))]),
        ))
    }

    fn choose_status(&self, command: &str) {
        if command != "letSleep" {
            self.show_lilo();
        }
        if command != "showLilo" {
            self.choose(command);
        }
    }

    /// Brings the front window back, and Lilo to the Dock.
    pub fn show_lilo(&self) {
        self.leave_background();
        if let Some(front) = self.front() {
            front.window.focus();
        }
    }

    pub const fn in_background(&self) -> bool {
        self.status.background.get()
    }

    /// Whether closing the last window leaves Lilo running, for the agents that come.
    pub fn stays_for_agents(&self) -> bool {
        let settings = &self.profiles.home.settings;
        let on = |key| settings.get(key, |on| on == Some("true"));
        on(permissions::ENABLED) && on("agentBackgroundHost")
    }

    /// Hides `window`, the last one, and leaves the Dock. What the user's own tabs play stops as on a real close.
    pub fn enter_background(self: &Rc<Self>, window: &Host) {
        window.window.hide();
        for tab in media::active() {
            if !self.drives(tab)
                && let Some((profile, ..)) = self.holder(tab)
            {
                let _ = profile.core.pause_media(tab);
            }
        }
        if !self.status.background.replace(true) {
            if let Some(runtime) = self.runtime() {
                outside().set_activation_policy(&runtime, ActivationPolicy::Accessory);
            }
            self.show_status();
        }
    }

    /// Back in the Dock, as a window shows again.
    pub fn leave_background(&self) {
        if self.status.background.replace(false) {
            if let Some(runtime) = self.runtime() {
                outside().set_activation_policy(&runtime, ActivationPolicy::Regular);
            }
            self.show_status();
        }
    }
}

#[test]
fn the_menu_tells_why_lilo_is_there() {
    let titles = |menu: Vec<MenuItem>| {
        let title = |item| match item {
            MenuItem::Item { title, .. } => title,
            _ => "-".to_owned(),
        };
        menu.into_iter().map(title).collect::<Vec<_>>().join("|")
    };
    let row = || Some(vec![item("make", String::new())]);
    assert_eq!(
        titles(menu(true, None)),
        "Open for agents|Show Lilo|-|Quit Lilo"
    );
    assert_eq!(titles(menu(false, row())), "Staying awake|make|-|Let sleep");
    assert_eq!(
        titles(menu(true, row())),
        "Open for agents|Show Lilo|-|Staying awake|make|-|Let sleep|-|Quit Lilo"
    );
}
