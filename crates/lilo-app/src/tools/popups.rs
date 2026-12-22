//! What pages open and close: links for a new tab, `window.open` and `window.close`, files to save.
use crate::{Host, Id, Result, Surface, addons, page, windows::App};
use lilo_core::page::{Asked, Place};
use std::rc::Rc;
use stitch_sdk::{ViewConfig, ViewHandle, window::WindowApp};

/// The window that shows `view`, or could show its `tab`. A page in no tab is its Peek or an extension's.
fn window_of(app: &App, view: ViewHandle, tab: Option<Id>) -> Option<Rc<Host>> {
    app.windows().into_iter().find(|window| {
        tab.map_or_else(
            || {
                [&window.peek, &window.extension]
                    .map(Surface::view)
                    .contains(&Some(view))
            },
            |tab| window.core().tab_space(window.id, tab).is_some(),
        )
    })
}

/// Hears the pages' requests, answered after the event that brings them: a tab opens a page of its own.
pub(crate) fn listen() {
    page::on_open(|asked| {
        WindowApp::post(move || {
            let Some(app) = addons::app() else { return };
            // One still out of sight opens nothing.
            let opened = if let Some(window) = window_of(&app, asked.view, asked.tab) {
                window.open_asked(asked)
            } else if let Some(little) = app.little_on(asked.view) {
                little.open_asked(asked)
            } else {
                Ok(())
            };
            opened.unwrap_or_else(Host::alert);
        });
    });
    page::on_close(|view, tab| {
        WindowApp::post(move || {
            let Some(app) = addons::app() else { return };
            let closed = if let Some(window) = window_of(&app, view, tab) {
                window.close_page(view, tab)
            } else if let Some(little) = app.little_on(view) {
                little.close()
            } else {
                Ok(())
            };
            closed.unwrap_or_else(Host::alert);
        });
    });
}

impl Host {
    fn close_page(&self, view: ViewHandle, tab: Option<Id>) -> Result<()> {
        if let Some(tab) = tab {
            self.close_tabs([tab])?;
            return self.app.settle();
        }
        if self.peek.view() == Some(view) {
            self.dismiss(&self.peek, Self::PEEK_CLOSED, Some(self.page()))
        } else {
            self.dismiss(&self.extension, Self::EXTENSION_CLOSED, Some(self.page()))
        }
    }

    /// Opens it beside the tab that asks, or where it asks to be. Without the user's action, only a site allowed to opens one.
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
        if asked.place == Place::Popup {
            return self.open_popup(asked);
        }
        if asked.place == Place::Peek {
            return self.open_peek(&asked.url, asked.reply.take_raw());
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
