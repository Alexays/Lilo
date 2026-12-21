use super::{Host, Result, Value, parse_id};

impl Host {
    pub(super) fn transfer(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let id = |key| payload.get(key).and_then(Value::as_str).and_then(parse_id);
        let folder = action == "moveFolderToSpace";
        let item = id(if folder { "folderId" } else { "tabId" });
        let (Some(item), Some(space)) = (item, id("spaceId")) else {
            return Ok(());
        };
        let previous = self.active();
        let profiles = &self.app.profiles;
        let mut released = Vec::new();
        let owner = profiles.home.space_profile(space);
        let moved = match owner.filter(|&id| id != self.core().profile_id()) {
            Some(_) if profiles.owns(space) => Ok(false),
            Some(owner) => {
                let target = profiles.load(owner, true)?;
                let sent = self.core().send(self.id, &target.core, item, space, folder);
                sent.map(|pages| {
                    let moved = !pages.is_empty();
                    released = pages;
                    moved
                })
            }
            None => self.core().transfer(self.id, item, space, folder),
        };
        if self.active() != previous || self.panes.contains(item) && matches!(moved, Ok(true)) {
            self.show()?;
        } else if let Some(tab) = self.glanced.get()
            && self.core().tab_space(self.id, tab).is_none()
        {
            self.end_glance()?;
        }
        self.app.release(&released)?;
        moved?;
        Ok(())
    }
}
