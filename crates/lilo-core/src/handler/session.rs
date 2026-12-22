//! Keep Stitch's history opaque. A tab that never opened during this run keeps its file.
mod checkpoint;
use super::{Core, now_ms, runtime::GracePeriods, tabs::format_id};
use crate::page;
pub(crate) use checkpoint::Checkpoint;
use lilo_store::tabs::{Field, Id, Node, Tabs};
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
        self.end_pages(|node, _| space.is_none_or(|space| node.space == space))
    }

    /// Ends the pages of hidden `tabs`, which load again from their history once shown.
    pub fn sleep(&self, tabs: &[Id]) -> io::Result<()> {
        let ended = self.end_pages(|_, id| tabs.contains(&id));
        for &tab in tabs {
            // What a terminal runs goes on without its page.
            let terminal =
                |tabs: &Tabs| Some(tabs.node(tab)?.tab()?.get(Field::Kind)? == "terminal");
            if self.with_tabs(terminal) != Some(true) {
                self.patch_runtime(tab, |out| self.runtime().update(tab, None, out));
            }
        }
        ended
    }

    /// The hidden pages that may sleep, with when each left the screen.
    pub fn drowsy(&self) -> Vec<(i64, Id)> {
        self.with_tabs(|tabs| {
            let runtime = self.runtime();
            let now = now_ms() as f64;
            let grace = GracePeriods::default();
            let mut drowsy = page::hidden();
            drowsy.retain(|&(_, id)| {
                let regular = |space| tabs.space(space).is_some_and(|s| !s.props.private);
                let kept = |node: &Node| {
                    let tab = node.tab();
                    tab.is_some_and(|tab| tab.get(Field::NeverSleep).is_some())
                };
                tabs.node(id)
                    .is_some_and(|node| regular(node.space) && !kept(node))
                    && runtime
                        .get(id)
                        .is_none_or(|r| !r.is_protected(false, None, now, &grace, false))
                    && page::any(id).is_some_and(|view| {
                        let state = view.state();
                        state.is_ok_and(|s| !s.loading() && s.activity() == 0)
                    })
            });
            drowsy
        })
    }

    fn end_pages(&self, ends: impl Fn(&Node, Id) -> bool) -> io::Result<()> {
        // They go once the tabs are free again: what a page did is told as it ends.
        let mut ended = Vec::new();
        let saved = self.edit_tabs(|tabs, _| {
            let mut result = Ok(());
            let owns = |id| tabs.node(id).is_some_and(|node| ends(node, id));
            for (id, (owner, live)) in page::drain(owns) {
                ended.push(owner);
                // A failed write must not skip the remaining tabs or their teardown.
                let saved = live
                    .view
                    .state()
                    .map_err(io::Error::other)
                    .and_then(|state| self.save_tab(tabs, id, &live, &state, Checkpoint::Shutdown));
                result = result.and(saved).map(|_| ());
            }
            result
        });
        drop(ended);
        saved
    }
}
