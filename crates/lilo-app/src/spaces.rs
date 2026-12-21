use super::{GLANCE_ENDED, Host, Id, Result, Value, parse_id};
use lilo_core::{chrome, handler::tabs::format_id};

impl Host {
    pub(super) fn change_space(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let id = payload.get("id").and_then(Value::as_str).and_then(parse_id);
        let changed = match (action, id) {
            ("deleteSpace", Some(id)) => return self.delete_space(id),
            ("switchToRecentTab", Some(id)) => {
                let local = self.core().tab_space(self.id, id).is_some();
                let changed = self.core().switch_recent(self.id, id)?;
                if changed {
                    self.claim()?;
                }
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
        chrome::send(self.id, &self.core().archived_tabs(self.id));
        self.dismiss(&self.extension, Self::EXTENSION_CLOSED, None)?;
        self.record();
        self.show()
    }

    /// The space editor can name another profile: the space moves there before the rest of the edit applies.
    pub(super) fn rehome_space(&self, payload: &Value<'_>) -> Result<()> {
        let id = payload.get("id").and_then(Value::as_str).and_then(parse_id);
        let Some(id) = id.filter(|&id| !self.app.profiles.owns(id)) else {
            return Ok(());
        };
        if self.private_space().is_some() || self.app.profiles.home.space_profile(id).is_none() {
            return Ok(());
        }
        self.requested_profile(payload)
            .map_or(Ok(()), |to| self.move_space(id, to))
    }

    /// Windows on the space leave its pages for the move, which ends them, and come back signed in as its new profile.
    fn move_space(&self, id: Id, to: Id) -> Result<()> {
        let profiles = &self.app.profiles;
        let owner = profiles.home.space_profile(id);
        let Some(from) = owner.filter(|&from| from != to) else {
            return Ok(());
        };
        let (source, target) = (profiles.load(from, true)?, profiles.load(to, true)?);
        let windows = self.app.showing(id);
        for window in &windows {
            window.dismiss(&window.peek, Self::PEEK_CLOSED, None)?;
            window.dismiss(&window.extension, Self::EXTENSION_CLOSED, None)?;
            if window.glanced.get().is_some() {
                window.glance(None)?;
                chrome::send(window.id, GLANCE_ENDED);
            }
            window.panes.mount(window, false)?;
        }
        let sent = source.core.send_space(&target.core, id);
        for window in &windows {
            if matches!(sent, Ok(true)) {
                let payload = vec![("id".into(), Value::String(format_id(id).into()))];
                window.select_space("switchSpace", &Value::Object(payload), Some(id))?;
                chrome::send(window.id, &window.core().archived_tabs(window.id));
            }
            window.announce();
            if !window.shell_open.get() {
                window.show()?;
            }
        }
        sent?;
        Ok(())
    }

    /// `heir` takes its spaces, and its default role when it has it.
    pub(super) fn delete_profile(&self, id: Id, heir: Option<Id>) -> Result<()> {
        let profiles = &self.app.profiles;
        let home = &profiles.home;
        if !home.removable(id, heir) {
            return Ok(());
        }
        for space in home.profile_spaces(id) {
            if profiles.owns(space) {
                self.delete_space(space)?;
            } else if let Some(heir) = heir {
                self.move_space(space, heir)?;
            }
        }
        if !home.profile_spaces(id).is_empty() {
            return Ok(());
        }
        profiles.end(id);
        for event in home.delete_profile(id, heir)? {
            chrome::broadcast(&event);
        }
        Ok(())
    }

    /// Windows on the space take another first, so that its pages end off screen.
    fn delete_space(&self, id: Id) -> Result<()> {
        let profiles = &self.app.profiles;
        let private = profiles.owns(id);
        let (Some(owner), Some(next)) = (
            profiles.home.space_profile(id),
            profiles.home.other_space(id),
        ) else {
            return Ok(());
        };
        if !private && self.private_space().is_some() {
            return Ok(());
        }
        let next = Value::Object(vec![("id".into(), Value::String(format_id(next).into()))]);
        for window in self.app.showing(id) {
            window.change_space("switchSpace", &next)?;
        }
        let owner = profiles.load(owner, true)?;
        if let Some(pages) = owner.core.delete_space(id)? {
            self.app.release(&pages)?;
            profiles.retire(id);
        }
        Ok(())
    }
}
