use super::{Host, Result, Value, WINDOW, parse_id};
use lilo_core::{chrome, page};

impl Host {
    pub(super) fn change_space(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let id = payload.get("id").and_then(Value::as_str).and_then(parse_id);
        let (changed, retired) = match (action, id) {
            ("deleteSpace", Some(id)) => self.core.delete_space(WINDOW, id)?,
            ("switchToRecentTab", Some(id)) => {
                let local = self.core.tab_space(WINDOW, id).is_some();
                let changed = self.core.switch_recent(WINDOW, id)?;
                if local && changed {
                    return self.show();
                }
                (changed, Vec::new())
            }
            ("deleteSpace" | "switchToRecentTab", None) => return Ok(()),
            _ => (self.core.change_space(WINDOW, action, payload)?, Vec::new()),
        };
        let mut result = Ok(());
        if changed {
            chrome::send(WINDOW, &self.core.archived_tabs(WINDOW));
            result = self
                .dismiss(&self.extension, Self::EXTENSION_CLOSED, None)
                .and_then(|()| self.show());
        }
        retired.into_iter().for_each(page::detach);
        result
    }
}
