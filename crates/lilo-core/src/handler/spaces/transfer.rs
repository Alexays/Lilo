use super::{Core, Id, LAST, PoisonError, editable, format_id, io, public};
use crate::handler::now_ms;

impl Core {
    pub fn transfer(&self, window: u64, id: Id, to: Id, folder: bool) -> io::Result<bool> {
        let mut tabs = self.tabs.lock().unwrap_or_else(PoisonError::into_inner);
        let Some((from, _)) = editable(&tabs, window, to) else {
            return Ok(false);
        };
        let Some(node) = tabs.node(id).filter(|n| n.space == from && from != to) else {
            return Ok(false);
        };
        if tabs.locked(id)
            || if folder {
                node.folder()
                    .is_none_or(|f| f.agent_owned || f.lock.is_some() && !f.unlocked)
            } else {
                !node.open_tab()
            }
        {
            return Ok(false);
        }
        let mut members = Vec::new();
        if folder {
            tabs.walk_folder(id, |child, node, _| {
                if node.tab().is_some() {
                    members.push(child);
                }
            });
        } else {
            members.push(id);
        }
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
            self.settings.set(LAST, Some(&format_id(space)));
            self.post_space(window, space, None);
        }
        Ok(true)
    }
}
