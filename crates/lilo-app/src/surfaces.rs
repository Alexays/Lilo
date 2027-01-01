//! Geometry and hit testing belong to the UI page. Stitch moves a handle between
//! named surfaces in one embed call, with no intermediate detached frame.
mod panes;
use super::{GLANCE_ENDED, Host, Result};
use lilo_core::{chrome, handler::media, page};
use lilo_store::tabs::{Id, Node};
pub(super) use panes::Panes;
use std::cell::Cell;
use stitch_sdk::json::Value;
use stitch_sdk::{ViewConfig, ViewHandle, ViewKind, ViewState, ViewVisibility};

pub(super) struct Surface {
    name: &'static str,
    shown: Cell<Option<ViewHandle>>,
    owned: Cell<Option<page::Hosted>>,
}

impl Surface {
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            shown: Cell::new(None),
            owned: Cell::new(None),
        }
    }

    pub const fn view(&self) -> Option<ViewHandle> {
        self.shown.get()
    }

    /// Loads `url` in it, for the page whose request is `opener` when one asks (0 for none).
    pub(super) fn open(&self, host: &Host, url: &str, kind: ViewKind, opener: u64) -> Result<bool> {
        let private = host.private_space();
        let (profile, state) = host.view_context(private)?;
        let config = ViewConfig::new(profile, url, state)
            .kind(kind)
            .opener(opener);
        let owner = page::Owner {
            window: host.id,
            private,
        };
        let view = page::Hosted::owned(&host.core(), &config, Some(owner), None)?;
        let old = self.replace(host, Some(view.handle()))?;
        self.owned.set(Some(view));
        Ok(old.is_none())
    }

    pub(super) fn replace(
        &self,
        host: &Host,
        next: Option<ViewHandle>,
    ) -> Result<Option<ViewHandle>> {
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

    /// Keeps `page` for as long as it is shown.
    pub fn own(&self, page: page::Hosted) {
        self.owned.set(Some(page));
    }

    pub fn clear(&self) {
        self.shown.take();
        self.owned.take();
    }
}

/// What a page of `window` is while no surface shows it: detachment restores it without overwriting the page's zoom.
#[expect(clippy::cast_possible_truncation, reason = "window geometry in points")]
pub(super) fn detached(window: &stitch_sdk::window::Window) -> ViewState {
    let (w, h) = window.content_size();
    let mut state = ViewState::new(w as f32, h as f32, window.backing_scale() as f32);
    state.visibility = ViewVisibility::Frozen;
    state
}

impl Host {
    pub(super) fn view_context(
        &self,
        space: Option<Id>,
    ) -> stitch_sdk::Result<(stitch_sdk::ProfileHandle, ViewState)> {
        Ok((self.session(space)?, detached(&self.window)))
    }

    pub(super) fn glance(&self, id: Option<Id>) -> Result<()> {
        let next = self.view_for(id)?;
        self.glance.replace(self, next)?;
        let id = next.and(id);
        if let Some(old) = self.glanced.replace(id)
            && Some(old) != id
            && !self
                .core()
                .with_tabs(|tabs| tabs.node(old).is_some_and(Node::open_tab))
        {
            page::detach(old);
        }
        Ok(())
    }

    pub(super) fn end_glance(&self) -> Result<()> {
        if self
            .panes
            .slots
            .iter()
            .any(|slot| self.glance.transferred_to(slot))
        {
            self.glanced.set(None);
        } else {
            self.glance(None)?;
        }
        chrome::send(self.id, GLANCE_ENDED);
        Ok(())
    }

    pub(super) fn view_for(&self, id: Option<Id>) -> Result<Option<ViewHandle>> {
        let Some(id) = id else { return Ok(None) };
        if let Some(view) = self.own_view(id)? {
            return Ok(Some(view));
        }
        Ok(self.core().view_for(id, |space| self.view_context(space))?)
    }

    pub(super) fn downloads(&self, action: &str, payload: &Value<'_>) {
        let private = self.private_space();
        if let Some(msg) = self.core().download_command(private, action, payload) {
            chrome::send(self.id, &msg);
        }
    }

    pub(super) fn permissions(&self, action: &str, payload: &Value<'_>) {
        let private = self.private_space();
        let msg = self.core().site_permissions(private, action, payload);
        chrome::send(self.id, &msg);
    }

    pub(super) fn focus(&self, slot: &Surface) -> stitch_sdk::Result<()> {
        slot.view().map_or(Ok(()), |_| {
            self.window.focus_embedded(self.child, slot.name)
        })
    }

    pub(super) fn shell_changed(&self, open: bool) -> Result<()> {
        if open {
            self.panes.mount(self, false)?;
            self.shell_open.set(true);
        } else if self.shell_open.replace(false) {
            self.show()?;
        }
        Ok(())
    }

    pub(super) fn open_peek(&self, url: &str, opener: u64) -> Result<()> {
        if self.peek.open(self, url, ViewKind::Tab, opener)? {
            chrome::send(self.id, br#"{"event":"peekChanged","visible":true}"#);
        }
        Ok(())
    }

    pub(super) fn promote_peek(&self) -> Result<()> {
        let Some(view) = self.peek.view() else {
            return Ok(());
        };
        if self.keep_changes()? {
            return Ok(());
        }
        let id = self.core().new_tab(self.id, view.state()?.url(), false)?;
        self.adopt_peek(id)
    }

    /// The page of the Peek becomes that of the tab `id`.
    pub(super) fn adopt_peek(&self, id: Id) -> Result<()> {
        if self.shell_open.get() {
            self.peek.replace(self, None)?;
            chrome::send(self.id, Self::PEEK_CLOSED);
        }
        let Some(page) = self.peek.owned.take() else {
            return Ok(());
        };
        page.adopt(&self.core(), id)?;
        self.show()
    }

    /// Hands the chrome the lists of the shown profile when it changes.
    pub(super) fn announce(&self) {
        let private = self.private_space();
        let listed = (self.core().profile_id(), private);
        let before = self.listed.replace(listed);
        if before != listed {
            self.list_addons();
            self.downloads("requestDownloadsSnapshot", &Value::Null);
            self.permissions("getSitePermissions", &Value::Null);
            media::tell(None);
        }
    }

    pub(super) fn show(&self) -> Result<()> {
        if self.app.profiles.migration_pending() {
            return Ok(());
        }
        self.announce();
        if self.shell_open.get() {
            chrome::send(self.id, Self::CLOSE_SHELL);
            self.rest();
            return Ok(());
        }
        let previous = self.page().view();
        self.panes.mount(self, true)?;
        self.rest();
        if self.glanced.get().is_some() {
            self.end_glance()?;
        }
        if self.peek.transferred_to(self.page()) {
            chrome::send(self.id, Self::PEEK_CLOSED);
        } else if previous.is_none() || previous != self.page().view() {
            self.dismiss(&self.peek, Self::PEEK_CLOSED, None)?;
        }
        self.tell_device();
        Ok(())
    }

    pub(super) const EXTENSION_CLOSED: &[u8] = br#"{"event":"extensionSurfaceChanged"}"#;
    pub(super) const PEEK_CLOSED: &[u8] = br#"{"event":"peekChanged","visible":false}"#;

    pub(super) fn dismiss(&self, slot: &Surface, msg: &[u8], next: Option<&Surface>) -> Result<()> {
        if slot.replace(self, None)?.is_some() {
            chrome::send(self.id, msg);
            slot.clear();
            next.map_or(Ok(()), |slot| self.focus(slot))?;
        }
        Ok(())
    }
}
