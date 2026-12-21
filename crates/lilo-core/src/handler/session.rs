//! Keep Stitch's history opaque. A tab that never opened during this run keeps its file.
mod checkpoint;
use super::{Core, tabs::format_id};
use crate::page;
pub(crate) use checkpoint::Checkpoint;
use lilo_store::tabs::{Field, Id};
use std::io;
mod view;

impl Core {
    pub fn forget_history(&self, space: Id, id: Id) -> io::Result<()> {
        self.states().set(&format_id(space), &format_id(id), None)
    }

    /// The window is closing. Only committed history can override the last requested URL.
    pub fn save_session(&self) -> io::Result<()> {
        self.save_pages(None)
    }

    /// Ends the live pages of `space`, or of the whole profile, with their history on disk.
    pub(super) fn save_pages(&self, space: Option<Id>) -> io::Result<()> {
        self.edit_tabs(|tabs, _| {
            let mut result = Ok(());
            let owns = |id| {
                let node = tabs.node(id);
                node.is_some_and(|node| space.is_none_or(|space| node.space == space))
            };
            for (id, (_owner, live)) in page::drain(owns) {
                // A failed write must not skip the remaining tabs or their teardown.
                let saved = live
                    .view
                    .state()
                    .map_err(io::Error::other)
                    .and_then(|state| self.save_tab(tabs, id, &live, &state, Checkpoint::Shutdown));
                result = result.and(saved).map(|_| ());
            }
            result
        })
    }
}
