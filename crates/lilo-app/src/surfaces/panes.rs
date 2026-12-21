use super::{Cell, Host, Id, Result, Surface, ViewHandle, WINDOW};
use lilo_store::tabs::MAX_PANES;

type Members = [Option<Id>; MAX_PANES];

pub(crate) struct Panes {
    pub(super) slots: [Surface; MAX_PANES],
    members: Cell<Members>,
    selected: Cell<usize>,
}

impl Default for Panes {
    fn default() -> Self {
        Self {
            slots: ["page", "pane1", "pane2", "pane3"].map(Surface::new),
            members: Cell::default(),
            selected: Cell::default(),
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

    pub(crate) fn mount(&self, host: &Host, visible: bool) -> Result<()> {
        let mut next = [None; MAX_PANES];
        let old = (self.selected.get(), host.page().view());
        let layout = |tabs: &lilo_store::tabs::Tabs| {
            let active = tabs.active(WINDOW, tabs.shown_space(WINDOW)?)?;
            let ids = tabs
                .split_of(active)
                .map_or_else(|| std::slice::from_ref(&active), |(_, _, ids)| ids);
            for (slot, &id) in next.iter_mut().zip(ids) {
                *slot = Some(id);
            }
            ids.iter().position(|&id| id == active)
        };
        let selected = visible
            .then(|| host.core().with_tabs(layout))
            .flatten()
            .unwrap_or_default();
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
        if visible && old != (selected, host.page().view()) {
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
            match self.core().switch_tab(WINDOW, id) {
                Ok(true) => panes.selected.set(at),
                Ok(false) => {}
                Err(error) => Self::alert(error),
            }
        }
    }
}
