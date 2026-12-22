//! The window's close, minimize and zoom buttons: they show where the interface leaves them room.
use super::{Cell, Host, Value, chrome, ui};
use lilo_store::settings::Settings;

#[derive(Default)]
pub(super) struct Controls {
    /// Whether a panel needs the sidebar open.
    pub locked: Cell<bool>,
    /// Whether a hidden sidebar floats over the page.
    floating: Cell<bool>,
    /// What the interface was last told of the buttons.
    told: Cell<Option<bool>>,
}

/// Whether something holds the buttons: the sidebar, docked or floating over their corner, or the toolbar.
fn held(settings: &Settings, locked: bool, floating: bool) -> bool {
    ui::sidebar_visible(settings)
        || locked
        || floating && matches!(ui::layout(settings).0, "left" | "top")
        || ui::toolbar_hides(settings) && ui::toolbar_visible(settings)
}

impl Host {
    pub(super) fn align_controls(&self) {
        let settings = &self.app.profiles.home.settings;
        let compact = ui::layout(settings) == ("left", "tabs");
        self.window
            .set_control_position(15, if compact { 22 } else { 26 });
        let controls = &self.controls;
        let held = held(settings, controls.locked.get(), controls.floating.get());
        self.window.show_controls(held);
        let visible = held && !self.window.is_fullscreen();
        if controls.told.replace(Some(visible)) != Some(visible) {
            let event = format!(
                r#"{{"event":"windowChromeStateChanged","trafficLightsVisible":{visible}}}"#
            );
            chrome::send(self.id, event.as_bytes());
        }
    }

    /// `sidebarOverlayChanged`, or `setSidebarCollapseLocked`.
    pub(super) fn sidebar_changed(&self, action: &str, payload: &Value<'_>) {
        let on = |key| payload.get(key).is_some_and(Value::truthy);
        let controls = &self.controls;
        if action == "sidebarOverlayChanged" {
            controls.floating.set(on("visible"));
        } else {
            let locked = on("locked");
            // A panel shows a hidden sidebar for as long as it is open.
            if controls.locked.replace(locked) != locked
                && !ui::sidebar_visible(&self.app.profiles.home.settings)
            {
                controls.floating.set(false);
                let event = format!(r#"{{"event":"sidebarVisibilityChanged","visible":{locked}}}"#);
                chrome::send(self.id, event.as_bytes());
            }
        }
        self.align_controls();
    }
}

#[test]
fn window_chrome_state_changed_follows_what_holds_the_buttons() {
    let (dir, shortcuts) = crate::shortcuts::tests::open("controls");
    let settings = &shortcuts.settings;
    assert!(held(settings, false, false));
    settings.set("sidebarVisible", Some("false"));
    settings.set("toolbarVisible", Some("false"));
    assert!(!held(settings, false, false));
    assert!(held(settings, true, false));
    // sidebarOverlayChanged: it covers the buttons' corner from the left alone.
    assert!(held(settings, false, true));
    settings.set("tabPosition", Some("right"));
    assert!(!held(settings, false, true));
    lilo_store::drain();
    std::fs::remove_dir_all(dir).unwrap();
}
