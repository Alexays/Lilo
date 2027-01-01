use super::{Cell, Host, Id, Result, Surface, ViewHandle, chrome};
use lilo_core::handler::tabs::format_id;
use lilo_store::tabs::MAX_PANES;

type Members = [Option<Id>; MAX_PANES];

pub(crate) struct Panes {
    pub(super) slots: [Surface; MAX_PANES],
    members: Cell<Members>,
    selected: Cell<usize>,
    /// The tab the window selects while another window has it, or a pane beside it, on screen, or while the folder
    /// that comes with it is locked.
    waiting: Cell<Option<(Id, Option<Id>)>>,
}

impl Default for Panes {
    fn default() -> Self {
        Self {
            slots: ["page", "pane1", "pane2", "pane3"].map(Surface::new),
            members: Cell::default(),
            selected: Cell::default(),
            waiting: Cell::default(),
        }
    }
}

impl Panes {
    pub(crate) fn contains(&self, id: Id) -> bool {
        self.members.get().contains(&Some(id))
    }

    pub(crate) const fn multiple(&self) -> bool {
        self.members.get()[1].is_some()
    }

    pub(crate) fn waits_for(&self, id: Id) -> bool {
        self.waiting.get().is_some_and(|(tab, _)| tab == id)
    }

    /// The surfaces with a page, and its tab.
    pub(crate) fn shown(&self) -> impl Iterator<Item = (&'static str, Id)> {
        let slots = self.slots.iter().zip(self.members.get());
        slots.filter_map(|(slot, tab)| slot.view().and(tab).map(|tab| (slot.name, tab)))
    }

    /// The panes the window selects, and which of them has the focus.
    fn layout(host: &Host) -> (Members, usize) {
        let mut next = [None; MAX_PANES];
        let selected = host.core().with_tabs(|tabs| {
            let active = tabs.active(host.id, tabs.shown_space(host.id)?)?;
            let ids = tabs
                .split_of(active)
                .map_or_else(|| std::slice::from_ref(&active), |(_, _, ids)| ids);
            for (slot, &id) in next.iter_mut().zip(ids) {
                *slot = Some(id);
            }
            ids.iter().position(|&id| id == active)
        });
        (next, selected.unwrap_or_default())
    }

    /// What the window can show of its layout: all of it, or nothing but the tab it waits for.
    fn plan(host: &Host) -> (Members, usize, Option<(Id, Option<Id>)>) {
        let (next, selected) = Self::layout(host);
        let folder = next[selected].and_then(|id| host.core().locking_folder(id));
        let mut ids = next.iter().flatten();
        if folder.is_some()
            || ids.any(|&id| chrome::displaying(id).is_some_and(|window| window != host.id))
        {
            return ([None; MAX_PANES], 0, next[selected].map(|id| (id, folder)));
        }
        (next, selected, None)
    }

    /// Whether these panes have a tab `other` selects on screen.
    pub(crate) fn shares(&self, other: &Host) -> bool {
        let wanted = Self::layout(other).0;
        wanted.iter().flatten().any(|&id| self.contains(id))
    }

    /// Whether another selection or window left the panes behind. A shell over them mounts them once it closes.
    pub(crate) fn stale(&self, host: &Host) -> bool {
        if host.app.profiles.migration_pending() {
            return false;
        }
        let (next, selected, waiting) = Self::plan(host);
        let now = (self.members.get(), self.selected.get(), self.waiting.get());
        !host.shell_open.get() && (next, selected, waiting) != now
    }

    pub(crate) fn mount(&self, host: &Host, visible: bool) -> Result<()> {
        let old = (self.selected.get(), host.page().view());
        let (next, selected, waiting) = if visible {
            Self::plan(host)
        } else {
            Default::default()
        };
        for window in host.app.windows() {
            let glanced = window.glanced.get();
            if window.id != host.id && glanced.is_some() && next.contains(&glanced) {
                window.end_glance()?;
            }
        }
        let previous = self.members.get();
        for (index, &id) in next.iter().enumerate() {
            let slot = &self.slots[index];
            if previous[index] == id && (id.is_none() || slot.view().is_some()) {
                continue;
            }
            slot.replace(host, host.view_for(id)?)?;
            // Moving a handle automatically unbinds its former slot in Stitch.
            if slot.view().is_some()
                && let Some(old) = previous.iter().position(|&old| old == id)
                && old != index
            {
                self.slots[old].transferred_to(slot);
            }
        }
        self.members.set(next);
        self.selected.set(selected);
        if previous
            .iter()
            .flatten()
            .any(|id| !next.contains(&Some(*id)))
        {
            host.app.rest_soon()?;
        }
        chrome::display(host.id, next.into_iter().flatten());
        host.tell_screen_time();
        self.shown().for_each(|(_, tab)| host.app.draw_cursor(tab));
        host.app.terminals_shown();
        host.app.run_shared()?;
        if visible && let Some(id) = next[selected] {
            host.recent.note(id);
        }
        if self.waiting.replace(waiting) != waiting {
            let id = |id: Option<Id>| id.map_or_default(format_id);
            let (tab, folder) = waiting.unzip();
            let (tab, folder) = (id(tab), id(folder.flatten()));
            let msg = format!(
                r#"{{"event":"contentPlaceholder","tabId":"{tab}","lockedFolderId":"{folder}"}}"#
            );
            chrome::send(host.id, msg.as_bytes());
        }
        if visible && old != (selected, host.page().view()) {
            let state = host.page().view().map(ViewHandle::state).transpose()?;
            chrome::blocked(host.id, state.map_or(0, |state| state.blocked_requests()));
            host.focus(host.page())?;
        }
        Ok(())
    }
}

impl Host {
    pub(crate) const fn page(&self) -> &Surface {
        &self.panes.slots[self.panes.selected.get()]
    }

    pub(crate) fn pane_focused(&self, view: ViewHandle) {
        if self.closed.get() || !self.panes.multiple() || self.page().view() == Some(view) {
            return;
        }
        let panes = &self.panes;
        if let Some(at) = panes.slots.iter().position(|s| s.view() == Some(view))
            && let Some(id) = panes.members.get()[at]
        {
            match self.core().switch_tab(self.id, id) {
                Ok(true) => {
                    panes.selected.set(at);
                    self.recent.note(id);
                }
                Ok(false) => {}
                Err(error) => Self::alert(error),
            }
        }
    }
}
