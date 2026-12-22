use super::{Host, Id, Result};
use lilo_core::chrome;

impl Host {
    pub(super) const CLOSE_SHELL: &[u8] = br#"{"event":"closePageShell"}"#;

    pub(super) fn close_front(&self) -> Result<()> {
        if self.extension.view().is_some() {
            let next = self.peek.view().map_or_else(|| self.page(), |_| &self.peek);
            self.dismiss(&self.extension, Self::EXTENSION_CLOSED, Some(next))
        } else if self.peek.view().is_some() {
            self.dismiss(&self.peek, Self::PEEK_CLOSED, Some(self.page()))
        } else if self.shell_open.get() {
            chrome::send(self.id, Self::CLOSE_SHELL);
            Ok(())
        } else {
            self.close_tabs(self.active())
        }
    }

    pub(super) fn close_tabs(&self, ids: impl IntoIterator<Item = Id>) -> Result<()> {
        let ids = self.app.may_close(ids.into_iter().collect())?;
        self.release_tabs(self.core().close_tabs(self.id, ids)?)
    }

    pub(super) fn release_tabs(&self, removed: Option<(Id, Vec<Id>)>) -> Result<()> {
        let Some((space, ids)) = removed else {
            return Ok(());
        };
        let mut result = self.app.release(&ids);
        // A failed cleanup must not strand the remaining history files.
        for id in ids {
            let forgotten = self.core().forget_history(space, id).map_err(Into::into);
            result = result.and(forgotten);
        }
        result
    }
}
