use crate::handler::Core;
use lilo_store::tabs::{Field, Id, Node};
use std::sync::{Arc, OnceLock};
use stitch_embed::{
    STITCH_CHANGED_HISTORY, STITCH_CHANGED_LOADING, STITCH_CHANGED_TITLE, STITCH_CHANGED_URL,
};
use stitch_sdk::{OwnedView, ViewConfig, ViewHandle};

const METADATA: u32 =
    STITCH_CHANGED_HISTORY | STITCH_CHANGED_LOADING | STITCH_CHANGED_TITLE | STITCH_CHANGED_URL;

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
        let view = ViewHandle::create_with(config, move |event| {
            if event.changed & METADATA != 0
                && let Some(&id) = target.get()
                && let Some(page) = super::live(id).filter(|p| p.view.raw() == event.view)
                && let Some(core) = core.upgrade()
                && let Ok(state) = page.view.state()
            {
                // Shutdown retries the checkpoint and reports any remaining write error.
                let _ = page.update(&core, id, &state);
            }
        })?;
        Ok(Self { view, tab })
    }

    pub const fn handle(&self) -> ViewHandle {
        self.view.handle()
    }
}

impl super::Live {
    pub(super) fn update(
        &self,
        core: &Core,
        id: Id,
        state: &stitch_sdk::PageState,
    ) -> std::io::Result<()> {
        let Some((url, title)) = self.committed(state) else {
            return Ok(());
        };
        core.edit_tabs(|tabs, _| {
            if tabs.node(id).is_some_and(Node::open_tab) {
                tabs.update(id, &[(Field::Url, Some(url)), (Field::Title, Some(title))])?;
            }
            Ok(())
        })
    }
}
