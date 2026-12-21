use lilo_core::page;

use super::{Host, Result, Value, WINDOW, parse_id};

impl Host {
    pub(super) fn transfer(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let id = |key| payload.get(key).and_then(Value::as_str).and_then(parse_id);
        let folder = action == "moveFolderToSpace";
        let item = id(if folder { "folderId" } else { "tabId" });
        let (Some(item), Some(space)) = (item, id("spaceId")) else {
            return Ok(());
        };
        let previous = self.active();
        let mut released = Vec::new();
        let owner = self.profiles.home.space_profile(space);
        let moved = match owner.filter(|&id| id != self.core().profile_id()) {
            Some(_) if self.profiles.owns(space) => Ok(false),
            Some(owner) => {
                let target = self.profiles.load(owner)?;
                let sent = self.core().send(WINDOW, &target.core, item, space, folder);
                sent.map(|pages| {
                    let moved = !pages.is_empty();
                    released = pages;
                    moved
                })
            }
            None => self.core().transfer(WINDOW, item, space, folder),
        };
        if self.active() != previous || self.panes.contains(item) && matches!(moved, Ok(true)) {
            self.show()?;
        } else if let Some(tab) = self.glanced.get()
            && self.core().tab_space(WINDOW, tab).is_none()
        {
            self.end_glance()?;
        }
        released.into_iter().for_each(page::detach);
        moved?;
        Ok(())
    }
}
