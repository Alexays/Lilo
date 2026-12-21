use super::{Host, Result, Value, WINDOW, parse_id};

impl Host {
    pub(super) fn transfer(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let id = |key| payload.get(key).and_then(Value::as_str).and_then(parse_id);
        let folder = action == "moveFolderToSpace";
        let Some(item) = id(if folder { "folderId" } else { "tabId" }) else {
            return Ok(());
        };
        let Some(space) = id("spaceId") else {
            return Ok(());
        };
        let previous = self.active();
        let moved = self.core.transfer(WINDOW, item, space, folder);
        if self.active() != previous {
            self.show()?;
        } else if let Some(tab) = self.glanced.get()
            && self.core.tab_space(WINDOW, tab).is_none()
        {
            self.end_glance()?;
        }
        moved?;
        Ok(())
    }
}
