use super::Navigation;
use crate::handler::{Core, media, session::Checkpoint};
use lilo_store::tabs::Id;
use std::sync::{Arc, OnceLock};
use stitch_embed::{
    STITCH_CHANGED_ACTIVITY, STITCH_CHANGED_ERROR, STITCH_CHANGED_FIND, STITCH_CHANGED_HISTORY,
    STITCH_CHANGED_LOADING, STITCH_CHANGED_TITLE, STITCH_CHANGED_URL,
};
use stitch_sdk::{OwnedView, ViewConfig, ViewHandle};

const METADATA: u32 = STITCH_CHANGED_ERROR
    | STITCH_CHANGED_HISTORY
    | STITCH_CHANGED_LOADING
    | STITCH_CHANGED_TITLE
    | STITCH_CHANGED_URL;

#[derive(Debug)]
pub struct Hosted {
    view: OwnedView,
    // Peek can acquire a tab after creation without replacing the document.
    pub(super) tab: Arc<OnceLock<Id>>,
}

impl Hosted {
    pub fn new(core: &Arc<Core>, config: &ViewConfig<'_>) -> stitch_sdk::Result<Self> {
        let core = Arc::downgrade(core);
        let tab = Arc::new(OnceLock::new());
        let target = Arc::clone(&tab);
        let restoring = !config.session_state.is_empty();
        let mut saved = None;
        let mut controls = None;
        let view = ViewHandle::create_with(config, move |event| {
            if (event.changed & (METADATA | STITCH_CHANGED_ACTIVITY | STITCH_CHANGED_FIND) != 0
                || !event.events.is_empty())
                && let Some(&id) = target.get()
                && let Some(page) = super::live(id).filter(|p| p.view.raw() == event.view)
                && let Some(core) = core.upgrade()
                && let Ok(state) = page.view.state()
            {
                core.view_downloads(id, &mut event.events);
                crate::chrome::permission::receive(&core, id, page.view, &state, &mut event.events);
                crate::chrome::find::changed(page.view, &state, event.changed);
                if event.changed & STITCH_CHANGED_ACTIVITY != 0 {
                    core.page_activity(id, state.activity());
                }
                if event.changed & METADATA == 0 {
                    return;
                }
                let current = Navigation::from(&state);
                if controls.as_ref() != Some(&current) {
                    core.patch_runtime(id, |out| {
                        if let Some(out) = out {
                            current.write(out, controls.as_ref());
                        }
                    });
                    controls = Some(current);
                }
                // Shutdown retries the checkpoint and reports any remaining write error.
                let next = super::registry::position(&state);
                let mode = match saved {
                    None if !restoring => Checkpoint::Initial,
                    Some(last) if last != next => Checkpoint::Navigation,
                    Some(_) if event.changed & STITCH_CHANGED_URL == 0 => Checkpoint::Metadata,
                    _ => Checkpoint::Replace,
                };
                if core
                    .checkpoint_page(id, &page, &state, mode)
                    .unwrap_or(false)
                {
                    saved = Some(next);
                }
                if event.changed & (STITCH_CHANGED_TITLE | STITCH_CHANGED_URL) != 0
                    && media::names(id)
                {
                    media::tell(None);
                }
            }
        })?;
        Ok(Self { view, tab })
    }

    pub const fn handle(&self) -> ViewHandle {
        self.view.handle()
    }
}

impl Drop for Hosted {
    fn drop(&mut self) {
        crate::chrome::permission::cancel(self.handle(), None);
        if let Some(&tab) = self.tab.get() {
            media::ended(tab);
        }
    }
}
