use super::{GLANCE_ENDED, Host, Id, Result, Value, WINDOW, parse_id};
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

    /// The space editor can name another profile: the space moves there before the rest of the edit applies.
    pub(super) fn rehome_space(&self, payload: &Value<'_>) -> Result<()> {
        let id = payload.get("id").and_then(Value::as_str).and_then(parse_id);
        let Some(id) = id.filter(|&id| !self.profiles.owns(id)) else {
            return Ok(());
        };
        if self.private_space().is_some() || self.profiles.home.space_profile(id).is_none() {
            return Ok(());
        }
        self.requested_profile(payload)
            .map_or(Ok(()), |to| self.move_space(id, to))
    }

    /// A shown space leaves the screen for the move, as its pages end, and comes back signed in as its new profile.
    fn move_space(&self, id: Id, to: Id) -> Result<()> {
        let owner = self.profiles.home.space_profile(id);
        let Some(from) = owner.filter(|&from| from != to) else {
            return Ok(());
        };
        let (source, target) = (self.profiles.load(from)?, self.profiles.load(to)?);
        let shown = self.core().with_tabs(|tabs| tabs.shown_space(WINDOW)) == Some(id);
        if shown {
            self.dismiss(&self.peek, Self::PEEK_CLOSED, None)?;
            self.dismiss(&self.extension, Self::EXTENSION_CLOSED, None)?;
            if self.glanced.get().is_some() {
                self.glance(None)?;
                chrome::send(WINDOW, GLANCE_ENDED);
            }
            self.panes.mount(self, false)?;
        }
        let sent = source.core.send_space(WINDOW, &target.core, id);
        if shown {
            if matches!(sent, Ok(true)) {
                let payload = vec![("id".into(), Value::String(format_id(id).into()))];
                self.select_space("switchSpace", &Value::Object(payload), Some(id))?;
                chrome::send(WINDOW, &self.core().archived_tabs(WINDOW));
            }
            self.announce();
            if !self.shell_open.get() {
                self.show()?;
            }
        }
        sent?;
        Ok(())
    }

    /// `heir` takes its spaces, and its default role when it has it.
    pub(super) fn delete_profile(&self, id: Id, heir: Option<Id>) -> Result<()> {
        let home = &self.profiles.home;
        if !home.removable(id, heir) {
            return Ok(());
        }
        for space in home.profile_spaces(id) {
            if self.profiles.owns(space) {
                self.delete_space(space)?;
            } else if let Some(heir) = heir {
                self.move_space(space, heir)?;
            }
        }
        if !home.profile_spaces(id).is_empty() {
            return Ok(());
        }
        self.profiles.end(id);
        for event in home.delete_profile(id, heir)? {
            chrome::send(WINDOW, &event);
        }
        Ok(())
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
