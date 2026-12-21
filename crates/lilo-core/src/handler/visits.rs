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
    fn extension_profile(&self) -> Option<u64> {
        let profile = self.stitch_profile.load(Ordering::Acquire);
        (profile != 0 && extensions::has_extensions(profile)).then_some(profile)
    }

    pub(super) fn publish(&self, changed: &[u8]) {
        if let Some(profile) = self.extension_profile() {
            extensions::publish_core_change(profile, changed);
        }
        (self.changed)(changed);
    }

    pub(crate) fn checkpoint_page(
        &self,
        id: Id,
        live: &page::Live,
        state: &PageState,
        mode: Checkpoint,
        visiting: bool,
    ) -> io::Result<bool> {
        let Some((url, title)) = live.committed(state) else {
            return Ok(false);
        };
        let (regular, now) = self.edit_tabs(|tabs, now| {
            self.save_tab(tabs, id, live, state, mode)
                .map(|regular| (regular, now))
        })?;
        if regular
            && visiting
            && state.error_domain() == 0
            && url == state.url()
            && url != "about:blank"
        {
            let item = self
                .history
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .record_visit(url, title, None, now)?;
            if let Some(item) = item
                && let Some(profile) = self.extension_profile()
            {
                let mut changed = Vec::new();
                visited(&mut changed, &item);
                extensions::publish_core_change(profile, &changed);
            }
        }
        Ok(true)
    }
}
