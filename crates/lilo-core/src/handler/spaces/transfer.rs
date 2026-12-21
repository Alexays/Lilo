use super::{Core, Id, PoisonError, Tabs, editable, format_id, io, public};
use crate::handler::now_ms;

/// The tabs that move with `id`, a tab or folder of `from`, or nothing when it has to stay.
fn movable(tabs: &Tabs, id: Id, from: Id, folder: bool) -> Option<Vec<Id>> {
    let node = tabs.node(id).filter(|n| n.space == from)?;
    if tabs.locked(id) {
        return None;
    }
    if !folder {
        return node.open_tab().then(|| vec![id]);
    }
    node.folder()
        .filter(|f| !f.agent_owned && (f.lock.is_none() || f.unlocked))?;
    let mut members = Vec::new();
    tabs.walk_folder(id, |child, node, _| {
        if node.tab().is_some() {
            members.push(child);
        }
    });
    Some(members)
}

impl Core {
    /// Moves a tab or folder of the window's space to a space of another profile, and returns the pages to release:
    /// they are signed in as this one. The target is on disk before anything leaves here.
    pub fn send(
        &self,
        window: u64,
        target: &Self,
        id: Id,
        to: Id,
        folder: bool,
    ) -> io::Result<Vec<Id>> {
        let Some((from, members, node, section)) = self.with_tabs(|tabs| {
            let from = tabs.shown_space(window).filter(|&s| public(tabs, s))?;
            let members = movable(tabs, id, from, folder)?;
            Some((from, members, tabs.subtree(id)?, tabs.node(id)?.section))
        }) else {
            return Ok(Vec::new());
        };
        let (source, space) = (format_id(from), format_id(to));
        target.edit_tabs(|tabs, now| {
            target.sync_spaces(tabs);
            if !public(tabs, to) {
                return Err(io::Error::other("missing space"));
            }
            for &member in &members {
                let name = format_id(member);
                let history = self.states().read(&source, &name)?;
                target.states().set(&space, &name, history.as_deref())?;
            }
            tabs.adopt(to, node, section, true, true, now)
        })?;
        target.with_tabs(Tabs::sync)?;
        self.edit_tabs(|tabs, now| {
            tabs.remove_node(id, now);
            Ok(())
        })?;
        for &member in &members {
            self.forget_history(from, member)?;
        }
        Ok(members)
    }

    pub fn transfer(&self, window: u64, id: Id, to: Id, folder: bool) -> io::Result<bool> {
        let mut tabs = self.tabs.lock().unwrap_or_else(PoisonError::into_inner);
        let Some((from, _)) = editable(&tabs, window, to) else {
            return Ok(false);
        };
        let Some(members) = movable(&tabs, id, from, folder).filter(|_| from != to) else {
            return Ok(false);
        };
        let (source, target) = (format_id(from), format_id(to));
        let mut states = self.states();
        let mut staged = Vec::new();
        for member in members {
            let name = format_id(member);
            if states.stage(&source, &target, &name)? {
                staged.push(name);
            }
        }
        let now = now_ms();
        tabs.move_to_space(id, to, true, now)?;
        self.commit_tabs(&mut tabs, now)?;
        if !staged.is_empty() {
            tabs.sync()?;
        }
        drop(tabs);
        for name in staged {
            states.set(&source, &name, None)?;
        }
        drop(states);
        Ok(true)
    }

    pub fn switch_tab(&self, window: u64, id: Id) -> io::Result<bool> {
        self.select_tab(window, id, false)
    }

    pub fn switch_recent(&self, window: u64, id: Id) -> io::Result<bool> {
        self.select_tab(window, id, true)
    }

    fn select_tab(&self, window: u64, id: Id, recent: bool) -> io::Result<bool> {
        let mut tabs = self.tabs.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(node) = tabs.node(id).filter(|n| n.tab().is_some()) else {
            return Ok(false);
        };
        let Some(from) = tabs.shown_space(window) else {
            return Ok(false);
        };
        let space = node.space;
        let crossing = from != space;
        if tabs.locked(id)
            || (recent && !node.open_tab())
            || if crossing {
                !recent || !public(&tabs, from) || !public(&tabs, space)
            } else {
                tabs.active(window, space) == Some(id)
            }
        {
            return Ok(false);
        }
        let now = now_ms();
        tabs.activate(window, space, id, now)?;
        // Publish only the final space snapshot. Its previous selection never needs a view.
        self.commit_tabs(&mut tabs, now)?;
        if crossing {
            tabs.show(window, Some(space));
        }
        drop(tabs);
        if crossing {
            self.remember_space(space);
            self.post_space(window, space, None);
        }
        Ok(true)
    }
}
