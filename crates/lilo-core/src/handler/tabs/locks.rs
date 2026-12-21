use super::{Id, io};
use crate::handler::Core;
use lilo_store::tabs::{Node, Space, Tabs};

impl Core {
    /// Locks an unlocked folder again. The windows on one of its tabs take another, if there is one. Returns
    /// the tabs whose pages have to end.
    pub fn lock_folder(&self, window: u64, id: Id) -> io::Result<Vec<Id>> {
        self.edit_tabs(|tabs, now| {
            let space = tabs.shown_space(window).filter(|&space| {
                let folder = tabs.node(id).filter(|node| node.space == space);
                folder
                    .and_then(Node::folder)
                    .is_some_and(|folder| folder.unlocked)
            });
            let Some(space) = space else {
                return Ok(Vec::new());
            };
            tabs.edit_folder(id, |folder| folder.unlocked = false)?;
            let mut hidden = Vec::new();
            tabs.walk_folder(id, |tab, node, _| {
                if node.open_tab() {
                    hidden.push(tab);
                }
            });
            let mut open = Vec::new();
            tabs.walk(space, |tab, node, _| {
                if node.open_tab() && !tabs.locked(tab) {
                    open.push(tab);
                }
            });
            let recent = tabs.space(space).into_iter().flat_map(Space::history);
            let recent = recent.copied().find(|tab| open.contains(tab));
            let Some(next) = recent.or_else(|| open.first().copied()) else {
                return Ok(hidden);
            };
            let on_hidden = |tabs: &Tabs| {
                let mut windows = tabs.shown().filter(|&(_, shown)| shown == space);
                windows.find_map(|(window, _)| {
                    let active = tabs.active(window, space)?;
                    hidden.contains(&active).then_some(window)
                })
            };
            while let Some(window) = on_hidden(tabs) {
                tabs.activate(window, space, next, now)?;
            }
            Ok(hidden)
        })
    }

    /// The locked folder that hides `id`.
    pub fn locking_folder(&self, id: Id) -> Option<Id> {
        self.with_tabs(|tabs| tabs.protecting_folder(id).filter(|_| tabs.locked(id)))
    }
}
