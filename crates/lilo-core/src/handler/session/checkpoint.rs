use super::{Core, Field, Id, format_id, io, page};
use lilo_store::tabs::Tabs;
use stitch_sdk::PageState;

#[derive(Clone, Copy)]
pub(crate) enum Checkpoint {
    Initial,
    Replace,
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
    ) -> io::Result<bool> {
        let Some(node) = tabs.node(id).filter(|n| n.open_tab()) else {
            return Ok(false);
        };
        let space = node.space;
        // A commit stores a title even when it is empty. A pending URL has none.
        let visit = matches!(mode, Checkpoint::Navigation)
            || matches!(mode, Checkpoint::Initial)
                && node.tab().is_some_and(|t| t.get(Field::Title).is_none());
        let committed = live.committed(state);
        if let Some((url, title)) = committed {
            tabs.update(id, &[(Field::Url, Some(url)), (Field::Title, Some(title))])?;
        }
        let regular = tabs.space(space).is_some_and(|s| !s.props.private);
        if regular && !matches!(mode, Checkpoint::Metadata) {
            if committed.is_none() || state.history_count() < 2 {
                self.forget_history(space, id)?;
            } else {
                let bytes = live.view.save_history().map_err(io::Error::other)?;
                let (space, tab) = (format_id(space), format_id(id));
                if matches!(mode, Checkpoint::Shutdown) {
                    self.states().set(&space, &tab, Some(&bytes))?;
                } else {
                    self.states().checkpoint(&space, &tab, bytes)?;
                }
            }
        }
        Ok(regular && visit)
    }
}
