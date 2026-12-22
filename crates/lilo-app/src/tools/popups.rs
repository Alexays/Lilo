//! The tabs pages open: links for a new tab, `window.open` and files to save.
use crate::{Host, Result, addons, page};
use lilo_core::page::{Asked, Place};
use std::rc::Rc;
use stitch_sdk::{ViewConfig, window::WindowApp};

/// Hears the pages' requests, answered after the event that brings them: a tab opens a page of its own.
pub(crate) fn listen() {
    page::on_open(|asked| {
        WindowApp::post(move || {
            let Some(app) = addons::app() else { return };
            // A page in no tab is a window's Peek, else one still out of sight, which opens nothing.
            let window = app.windows().into_iter().find(|window| {
                asked.tab.map_or_else(
                    || window.peek.view() == Some(asked.view),
                    |tab| window.core().tab_space(window.id, tab).is_some(),
                )
            });
            if let Some(window) = window {
                window.open_asked(asked).unwrap_or_else(Host::alert);
            }
        });
    });
}

impl Host {
    /// Opens it beside the tab that asks. Without the user's action, only a site allowed to opens one.
    fn open_asked(self: &Rc<Self>, asked: Asked) -> Result<()> {
        let Some(opener) = asked.tab.or_else(|| self.active()) else {
            return Ok(());
        };
        let private = self.private_space();
        let core = self.core();
        if !asked.user {
            let Ok(state) = asked.view.state() else {
                return Ok(());
            };
            if !core.may_open_windows(private, state.url()) {
                core.block_popup(opener, true);
                return Ok(());
            }
        }
        let (profile, mut state) = self.view_context(private)?;
        if asked.place == Place::Disk {
            profile.download(&asked.url)?;
            return Ok(());
        }
        let last = self.tools.opened.get();
        let last = last.and_then(|(from, last)| (from == opener).then_some(last));
        let id = core.new_tab_beside([last, Some(opener)], &asked.url)?;
        self.tools.opened.set(Some((opener, id)));
        state.requests.permission = true;
        state.requests.geolocation = true;
        let config = ViewConfig::new(profile, &asked.url, state).opener(asked.reply.take_raw());
        page::attach(id, page::Hosted::new(&core, &config)?);
        if asked.place == Place::Behind {
            self.recent.note_background(id);
            return Ok(());
        }
        self.select(id)
    }
}
