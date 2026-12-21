use super::{Core, Field, Id, format_id, io, page};
use lilo_store::tabs::Tabs;
use stitch_sdk::PageState;

#[derive(Clone, Copy)]
pub(crate) enum Checkpoint {
    Metadata,
    Navigation,
    Shutdown,
}

impl Core {
    pub(crate) fn save_tab(
        &self,
        tabs: &mut Tabs,
        id: Id,
        live: &page::Live,
        state: &PageState,
        mode: Checkpoint,
    ) -> io::Result<()> {
        let Some(node) = tabs.node(id).filter(|n| n.open_tab()) else {
            return Ok(());
        };
        let space = node.space;
        let committed = live.committed(state);
        if let Some((url, title)) = committed {
            tabs.update(id, &[(Field::Url, Some(url)), (Field::Title, Some(title))])?;
        }
        if matches!(mode, Checkpoint::Metadata) || tabs.space(space).is_none_or(|s| s.props.private)
        {
            return Ok(());
        }
        if committed.is_none() || state.history_count() < 2 {
            return self.forget_history(space, id);
        }
        let bytes = live.view.save_history().map_err(io::Error::other)?;
        let (space, tab) = (format_id(space), format_id(id));
        if matches!(mode, Checkpoint::Shutdown) {
            self.states().set(&space, &tab, Some(&bytes))
        } else {
            self.states().checkpoint(&space, &tab, bytes)
        }
    }
}
