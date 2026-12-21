use super::{Host, Id, Result, Value, WINDOW, parse_id};
use lilo_core::{chrome, handler::tabs::format_id, page};

impl Host {
    pub(super) fn change_space(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let id = payload.get("id").and_then(Value::as_str).and_then(parse_id);
        let changed = match (action, id) {
            ("deleteSpace", Some(id)) => return self.delete_space(id),
            ("switchToRecentTab", Some(id)) => {
                let local = self.core().tab_space(WINDOW, id).is_some();
                let changed = self.core().switch_recent(WINDOW, id)?;
                if local && changed {
                    return self.show();
                }
                changed
            }
            ("deleteSpace" | "switchToRecentTab", None) => return Ok(()),
            _ => self.select_space(action, payload, id)?,
        };
        if !changed {
            return Ok(());
        }
        self.dismiss(&self.peek, Self::PEEK_CLOSED, None)?;
        chrome::send(WINDOW, &self.core().archived_tabs(WINDOW));
        self.dismiss(&self.extension, Self::EXTENSION_CLOSED, None)?;
        self.show()
    }

    /// The shown space gives way to another first, so that its pages end off screen.
    fn delete_space(&self, id: Id) -> Result<()> {
        let home = &self.profiles.home;
        let private = self.profiles.owns(id);
        let (Some(owner), Some(next)) = (home.space_profile(id), home.other_space(id)) else {
            return Ok(());
        };
        if !private && self.private_space().is_some() {
            return Ok(());
        }
        if self.core().with_tabs(|tabs| tabs.shown_space(WINDOW)) == Some(id) {
            let next = Value::Object(vec![("id".into(), Value::String(format_id(next).into()))]);
            self.change_space("switchSpace", &next)?;
        }
        let owner = self.profiles.load(owner)?;
        if let Some(pages) = owner.core.delete_space(WINDOW, id)? {
            pages.into_iter().for_each(page::detach);
            self.profiles.retire(id);
        }
        Ok(())
    }
}
