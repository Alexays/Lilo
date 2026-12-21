use super::{Host, Id, Result, WINDOW};
use lilo_core::{chrome, page};

impl Host {
    pub(super) const CLOSE_SHELL: &[u8] = br#"{"event":"closePageShell"}"#;

    pub(super) fn close_front(&self) -> Result<()> {
        if self.extension.view().is_some() {
            let next = self.peek.view().map_or(&self.page, |_| &self.peek);
            self.dismiss(&self.extension, Self::EXTENSION_CLOSED, Some(next))
        } else if self.peek.view().is_some() {
            self.dismiss(&self.peek, Self::PEEK_CLOSED, Some(&self.page))
        } else if self.shell_open.get() {
            chrome::send(WINDOW, Self::CLOSE_SHELL);
            Ok(())
        } else {
            self.close_tabs(self.active())
        }
    }

    pub(super) fn close_tabs(&self, ids: impl IntoIterator<Item = Id>) -> Result<()> {
        let active = self.active();
        self.release_tabs(self.core.close_tabs(WINDOW, ids)?, active)
    }

    pub(super) fn release_tabs(
        &self,
        removed: Option<(Id, Vec<Id>)>,
        active: Option<Id>,
    ) -> Result<()> {
        let Some((space, ids)) = removed else {
            return Ok(());
        };
        let mut result = if active.is_some_and(|id| ids.contains(&id)) {
            self.show()
        } else {
            Ok(())
        };
        // A failed cleanup must not strand the remaining views or history files.
        for id in ids {
            if self.glanced.get() == Some(id) {
                let ended = self.end_glance();
                result = result.and(ended);
            }
            page::detach(id);
            let forgotten = self.core.forget_history(space, id).map_err(Into::into);
            result = result.and(forgotten);
        }
        result
    }
}
