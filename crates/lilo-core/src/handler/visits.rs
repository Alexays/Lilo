use super::{Core, Ordering, PoisonError, entry, io, session::Checkpoint};
use crate::{extensions, page};
use lilo_store::{history::Entry, tabs::Id};
use stitch_sdk::PageState;

pub(super) fn visited(changed: &mut Vec<u8>, item: &Entry) {
    changed.extend_from_slice(br#"{"visited":"#);
    entry(changed, item, false);
    changed.push(b'}');
}

impl Core {
    pub(super) fn publish(&self, changed: &[u8]) {
        let profile = self.stitch_profile.load(Ordering::Acquire);
        if profile != 0 && extensions::has_extensions(profile) {
            extensions::publish_core_change(profile, changed);
        }
        if changed.starts_with(br#"{"visited":"#) || changed.starts_with(br#"{"removed":"#) {
            self.tell_history_readers();
        }
        (self.changed)(changed);
    }

    pub(crate) fn checkpoint_page(
        &self,
        id: Id,
        live: &page::Live,
        state: &PageState,
        mode: Checkpoint,
    ) -> io::Result<bool> {
        let Some((url, title)) = live.committed(state) else {
            return Ok(false);
        };
        let (visit, now) =
            self.edit_tabs(|tabs, now| Ok((self.save_tab(tabs, id, live, state, mode)?, now)))?;
        if visit && state.error_domain() == 0 && url == state.url() && url.starts_with("http") {
            self.history
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .record_visit(url, title, None, now)?;
            self.tell_history_readers();
        }
        Ok(true)
    }
}
