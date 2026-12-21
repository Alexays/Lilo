use super::{Cell, Host, Id, Result, Surface, WINDOW};
use lilo_store::tabs::MAX_PANES;
use stitch_sdk::json::Value;

type Members = [Option<Id>; MAX_PANES];

pub(crate) struct Panes {
    slots: [Surface; MAX_PANES],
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

    pub(crate) fn multiple(&self) -> bool {
        self.members.get()[1].is_some()
    }

    pub(super) fn mount(&self, host: &Host, visible: bool) -> Result<()> {
        let mut next = [None; MAX_PANES];
        let mut selected = 0;
        if visible {
            host.core.with_tabs(|tabs| {
                let Some(active) = tabs
                    .shown_space(WINDOW)
                    .and_then(|space| tabs.active(WINDOW, space))
                else {
                    return;
                };
                next[0] = Some(active);
                if let Some((group, _)) = tabs.split_of(active) {
                    let panes = &tabs.node(group).unwrap().folder().unwrap().children;
                    for (index, &id) in panes.iter().enumerate() {
                        next[index] = Some(id);
                        if active == id {
                            selected = index;
                        }
                    }
                }
            });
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
        Ok(())
    }
}

impl Host {
    pub(crate) fn page(&self) -> &Surface {
        &self.panes.slots[self.panes.selected.get()]
    }

    pub(crate) fn split(&self, action: &str, data: &Value<'_>) -> Result<()> {
        if self.core.split_command(WINDOW, action, data)? {
            self.show()?;
            if action == "newSplitView" {
                self.open_blank();
            }
        }
        Ok(())
    }
}
