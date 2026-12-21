use super::{Host, Result, WINDOW};
use lilo_core::{handler::tabs::parse_id, page};
use stitch_sdk::json::Value;

impl Host {
    pub(super) fn change_space(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let (changed, retired) = if action == "deleteSpace" {
            let Some(id) = payload.get("id").and_then(Value::as_str).and_then(parse_id) else {
                return Ok(());
            };
            self.core.delete_space(WINDOW, id)?
        } else {
            (self.core.change_space(WINDOW, action, payload)?, Vec::new())
        };
        let mut result = Ok(());
        if changed {
            result = self
                .dismiss(&self.extension, Self::EXTENSION_CLOSED, None)
                .and_then(|()| self.show());
        }
        for view in retired.into_iter().filter_map(page::detach) {
            let destroyed = view.destroy().map_err(Into::into);
            result = result.and(destroyed);
        }
        result
    }
}
