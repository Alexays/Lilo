use super::{GLANCE_ENDED, Host, Id, Result, WINDOW};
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
            self.close_tab(self.active())
        }
    }

    pub(super) fn close_tab(&self, target: Option<Id>) -> Result<()> {
        if let Some(id) = target
            && let Some((space, active)) = self.core.close_tab(WINDOW, id)?
        {
            if active {
                self.show()?;
            }
            if self.glanced.get() == Some(id) {
                self.glance(None)?;
                chrome::send(WINDOW, GLANCE_ENDED);
            } else if let Some(view) = page::detach(id) {
                view.destroy()?;
            }
            self.core.forget_history(space, id)?;
        }
        Ok(())
    }
}
