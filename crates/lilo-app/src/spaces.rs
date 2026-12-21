use super::{Host, Result, WINDOW};
use lilo_core::{chrome, handler::tabs::parse_id, page};
use stitch_sdk::json::Value;

impl Host {
    pub(super) fn change_space(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let (changed, retired) = if matches!(action, "deleteSpace" | "switchToRecentTab") {
            let Some(id) = payload.get("id").and_then(Value::as_str).and_then(parse_id) else {
                return Ok(());
            };
            if action == "deleteSpace" {
                self.core.delete_space(WINDOW, id)?
            } else {
                (self.core.switch_recent(WINDOW, id)?, Vec::new())
            }
        } else {
            (self.core.change_space(WINDOW, action, payload)?, Vec::new())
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
