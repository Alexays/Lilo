//! Keep Stitch's history opaque. A tab that never opened during this run keeps its file.
mod checkpoint;
pub(crate) use checkpoint::Checkpoint;
mod closed;
use super::{Core, tabs::format_id};
use crate::page;
use lilo_store::tabs::{Field, Id};
use std::{io, sync::Arc};
use stitch_sdk::{ProfileHandle, ViewConfig, ViewHandle, ViewState};

impl Core {
    pub fn view_for(
        self: &Arc<Self>,
        id: Id,
        profile: ProfileHandle,
        state: impl FnOnce() -> ViewState,
    ) -> stitch_sdk::Result<Option<ViewHandle>> {
        if let Some(view) = page::view(id) {
            return Ok(Some(view));
        }
        let Some((space, url)) = self.with_tabs(|tabs| {
            let node = tabs.node(id)?;
            let url = node.tab()?.get(Field::Url).filter(|url| !url.is_empty())?;
            Some((format_id(node.space), url.to_owned()))
        }) else {
            return Ok(None);
        };
        let history = self
            .states()
            .read(&space, &format_id(id))
            .unwrap_or_default();
        let mut state = state();
        state.requests.permission = true;
        state.requests.geolocation = true;
        let config = ViewConfig::new(profile, &url, state);
        let restore = config.session_state_if_current(history.as_deref().unwrap_or_default());
        let attached = !restore.session_state.is_empty();
        let view = match page::Hosted::new(self, &restore) {
            Err(stitch_sdk::Error::Invalid) if attached => page::Hosted::new(self, &config)?,
            result => result?,
        };
        Ok(Some(page::attach(id, view)))
    }

    pub fn forget_history(&self, space: Id, id: Id) -> io::Result<()> {
        self.states().set(&format_id(space), &format_id(id), None)
    }

    /// The window is closing. Only committed history can override the last requested URL.
    pub fn save_session(&self) -> io::Result<()> {
        self.edit_tabs(|tabs, _| {
            let mut result = Ok(());
            for (id, (_owner, live)) in page::drain() {
                // A failed write must not skip the remaining tabs or their teardown.
                let saved = live
                    .view
                    .state()
                    .map_err(io::Error::other)
                    .and_then(|state| self.save_tab(tabs, id, &live, &state, Checkpoint::Shutdown));
                result = result.and(saved);
            }
            result
        })
    }
}
