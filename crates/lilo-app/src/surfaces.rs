//! Geometry and hit testing belong to the UI page. Stitch moves a handle between
//! named surfaces in one embed call, with no intermediate detached frame.
use super::{GLANCE_ENDED, Host, Result, WINDOW};
use lilo_core::{chrome, page};
use lilo_store::tabs::{Id, Node};
use std::cell::Cell;
use stitch_sdk::{ViewConfig, ViewHandle, ViewKind, ViewState, ViewVisibility};

pub(super) struct Surface {
    name: &'static str,
    shown: Cell<Option<ViewHandle>>,
}

impl Surface {
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            shown: Cell::new(None),
        }
    }

    pub const fn view(&self) -> Option<ViewHandle> {
        self.shown.get()
    }

    pub(super) fn open(&self, host: &Host, url: &str, kind: ViewKind) -> Result<bool> {
        let view = ViewHandle::create(
            &ViewConfig::new(host.profile.handle(), url, host.view_state()).kind(kind),
        )?;
        let old = self.replace(host, Some(view)).inspect_err(|_| {
            let _ = view.destroy();
        })?;
        old.map_or(Ok(()), ViewHandle::destroy)?;
        Ok(old.is_none())
    }

    fn replace(&self, host: &Host, next: Option<ViewHandle>) -> Result<Option<ViewHandle>> {
        match next {
            _ if next == self.view() => return Ok(None),
            Some(view) => host.window.embed_view(host.child, self.name, &view)?,
            None => host.window.unembed_view(host.child, self.name)?,
        }
        Ok(self.shown.replace(next))
    }

    fn transferred_to(&self, target: &Self) -> bool {
        self.view() == target.view() && self.shown.take().is_some()
    }

    pub fn destroy(&self) -> stitch_sdk::Result<()> {
        self.shown
            .take()
            .map_or(Ok(()), ViewHandle::destroy_for_window_close)
    }
}

impl Host {
    #[expect(clippy::cast_possible_truncation, reason = "window geometry in points")]
    fn view_state(&self) -> ViewState {
        let (w, h) = self.window.content_size();
        let scale = self.window.backing_scale() as f32;
        // Detachment restores this fallback without overwriting the page's zoom.
        let mut state = ViewState::new(w as f32, h as f32, scale);
        state.visibility = ViewVisibility::Frozen;
        state
    }

    pub(super) fn glance(&self, id: Option<Id>) -> Result<()> {
        let next = self.view_for(id)?;
        self.glance.replace(self, next)?;
        let id = next.and(id);
        if let Some(old) = self.glanced.replace(id)
            && Some(old) != id
            && !self
                .core
                .with_tabs(|tabs| tabs.node(old).is_some_and(Node::open_tab))
            && let Some(view) = page::detach(old)
        {
            view.destroy()?;
        }
        Ok(())
    }

    pub(super) fn end_glance(&self) -> Result<()> {
        if self.glance.transferred_to(&self.page) {
            self.glanced.set(None);
        } else {
            self.glance(None)?;
        }
        chrome::send(WINDOW, GLANCE_ENDED);
        Ok(())
    }

    fn view_for(&self, id: Option<Id>) -> stitch_sdk::Result<Option<ViewHandle>> {
        let Some(id) = id else { return Ok(None) };
        self.core
            .view_for(id, self.profile.handle(), || self.view_state())
    }

    pub(super) fn focus(&self, slot: &Surface) -> stitch_sdk::Result<()> {
        slot.view().map_or(Ok(()), |_| {
            self.window.focus_embedded(self.child, slot.name)
        })
    }

    pub(super) fn shell_changed(&self, open: bool) -> Result<()> {
        if open {
            self.page.replace(self, None)?;
            self.shell_open.set(true);
        } else if self.shell_open.replace(false) {
            self.show()?;
        }
        Ok(())
    }

    pub(super) fn promote_peek(&self) -> Result<()> {
        let Some(view) = self.peek.view() else {
            return Ok(());
        };
        let id = self.core.new_tab(WINDOW, view.state()?.url(), false)?;
        if self.shell_open.get() {
            self.peek.replace(self, None)?;
            chrome::send(WINDOW, Self::PEEK_CLOSED);
        }
        page::attach(id, view);
        self.show()
    }

    pub(super) fn show(&self) -> Result<()> {
        if self.shell_open.get() {
            chrome::send(WINDOW, Self::CLOSE_SHELL);
            return Ok(());
        }
        let previous = self.page.view();
        self.page.replace(self, self.view_for(self.active())?)?;
        if self.page.view() != previous {
            self.focus(&self.page)?;
        }
        if self.glanced.get().is_some() {
            self.end_glance()?;
        }
        if self.peek.transferred_to(&self.page) {
            chrome::send(WINDOW, Self::PEEK_CLOSED);
        } else if previous.is_none() || previous != self.page.view() {
            self.dismiss(&self.peek, Self::PEEK_CLOSED, None)?;
        }
        Ok(())
    }

    pub(super) const EXTENSION_CLOSED: &[u8] = br#"{"event":"extensionSurfaceChanged"}"#;
    pub(super) const PEEK_CLOSED: &[u8] = br#"{"event":"peekChanged","visible":false}"#;

    pub(super) fn dismiss(&self, slot: &Surface, msg: &[u8], next: Option<&Surface>) -> Result<()> {
        if let Some(old) = slot.replace(self, None)? {
            chrome::send(WINDOW, msg);
            old.destroy()?;
            next.map_or(Ok(()), |slot| self.focus(slot))?;
        }
        Ok(())
    }
}
