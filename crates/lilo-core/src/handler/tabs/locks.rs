use super::{Id, io};
use crate::handler::Core;
use lilo_store::tabs::{Folder, Node, Space, Tabs};

/// The folder `id` when the window shows its space; a split never locks.
fn lockable(tabs: &Tabs, window: u64, id: Id) -> Option<&Folder> {
    let space = tabs.shown_space(window)?;
    let folder = tabs.node(id).filter(|node| node.space == space)?.folder()?;
    folder.split.is_none().then_some(folder)
}

impl Core {
    pub fn lockable_folder(&self, window: u64, id: Id) -> Option<Folder> {
        self.with_tabs(|tabs| lockable(tabs, window, id).cloned())
    }

    /// Puts a lock on an open folder, or replaces its own, and locks it. Returns the tabs whose pages have to end.
    pub fn protect_folder(&self, window: u64, id: Id, biometrics: bool) -> io::Result<Vec<Id>> {
        self.relock(window, id, Some(biometrics))?;
        self.lock_folder(window, id)
    }

    /// Changes the lock of an open folder, which stays open.
    pub fn relock(&self, window: u64, id: Id, lock: Option<bool>) -> io::Result<()> {
        self.edit_tabs(|tabs, _| {
            let open = lockable(tabs, window, id).is_some_and(|f| f.lock.is_none() || f.unlocked);
            if open {
                tabs.edit_folder(id, |folder| folder.lock = lock)?;
                tabs.edit_folder(id, |folder| folder.unlocked = true)?;
            }
            Ok(())
        })
    }

    pub fn unlock_folder(&self, window: u64, id: Id) -> io::Result<()> {
        self.edit_tabs(|tabs, _| {
            if lockable(tabs, window, id).is_some_and(|folder| folder.lock.is_some()) {
                tabs.edit_folder(id, |folder| {
                    folder.unlocked = true;
                    folder.collapsed = false;
                })?;
            }
            Ok(())
        })
    }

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
