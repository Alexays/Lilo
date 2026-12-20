//! Geometry and hit testing belong to the UI page. Stitch moves a handle between
//! named surfaces in one embed call, with no intermediate detached frame.
use super::{Host, Result, WINDOW};
use lilo_core::chrome;
use lilo_store::tabs::Id;
use std::cell::Cell;
use stitch_sdk::{ViewConfig, ViewHandle, ViewKind, ViewState, ViewVisibility};

pub(super) struct Surface {
    pub name: &'static str,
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
        match self.replace(host, Some(view)) {
            Ok(Some(old)) => {
                old.destroy()?;
                Ok(false)
            }
            Ok(None) => Ok(true),
            Err(error) => {
                let _ = view.destroy();
                Err(error.into())
            }
        }
    }

    pub(super) fn replace(
        &self,
        host: &Host,
        next: Option<ViewHandle>,
    ) -> stitch_sdk::Result<Option<ViewHandle>> {
        if next == self.view() {
            return Ok(None);
        }
        if let Some(view) = next {
            host.window.embed_view(host.child, self.name, &view)?;
        } else {
            host.window.unembed_view(host.child, self.name)?;
        }
        Ok(self.shown.replace(next))
    }

    fn transferred_to(&self, target: &Self) -> bool {
        if self.view().is_some() && self.view() == target.view() {
            self.shown.take();
            return true;
        }
        false
    }

    pub fn destroy(&self) -> stitch_sdk::Result<()> {
        if let Some(view) = self.shown.take() {
            view.destroy_for_window_close()?;
        }
        Ok(())
    }
}

impl Host {
    #[expect(clippy::cast_possible_truncation, reason = "window geometry in points")]
    fn view_state(&self) -> ViewState {
        let (width, height) = self.window.content_size();
        ViewState::new(
            width as f32,
            height as f32,
            self.window.backing_scale() as f32,
        )
    }

    pub(super) fn bind(&self, slot: &Surface, id: Option<Id>) -> Result<()> {
        let next = match id {
            Some(id) => self
                .core
                .view_for(id, self.profile.handle(), || self.view_state())?,
            None => None,
        };
        if let Some(old) = slot.replace(self, next)? {
            let mut state = self.view_state();
            state.visibility = ViewVisibility::Frozen;
            old.set_state(state)?;
        }
        Ok(())
    }

    pub(super) fn show(&self) -> Result<()> {
        self.bind(&self.page, self.active())?;
        if self.glance.transferred_to(&self.page) {
            Self::end_glance();
        }
        if self.peek.transferred_to(&self.page) {
            Self::peek_changed(false);
        }
        Ok(())
    }

    fn peek_changed(visible: bool) {
        chrome::send(
            WINDOW,
            if visible {
                br#"{"event":"peekChanged","visible":true}"#
            } else {
                br#"{"event":"peekChanged","visible":false}"#
            },
        );
    }

    pub(super) fn peek_url(&self, url: &str) -> Result<()> {
        if self.peek.open(self, url, ViewKind::Tab)? {
            Self::peek_changed(true);
        }
        Ok(())
    }

    pub(super) fn close_peek(&self) -> Result<()> {
        if let Some(old) = self.peek.replace(self, None)? {
            Self::peek_changed(false);
            old.destroy()?;
            if self.page.view().is_some() {
                self.window.focus_embedded(self.child, self.page.name)?;
            }
        }
        Ok(())
    }
}
