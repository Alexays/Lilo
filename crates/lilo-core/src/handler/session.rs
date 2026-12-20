//! Keep Stitch's history opaque. A tab that never opened during this run keeps its file.
use super::{Core, tabs::format_id};
use crate::page;
use lilo_store::tabs::{Field, Id, Tabs};
use std::io;
use stitch_sdk::{ProfileHandle, ViewConfig, ViewHandle, ViewState};

impl Core {
    pub fn view_for(
        &self,
        id: Id,
        profile: ProfileHandle,
        state: impl FnOnce() -> ViewState,
    ) -> stitch_sdk::Result<Option<ViewHandle>> {
        if let Some(view) = page::view(id) {
            return Ok(Some(view));
        }
        let Some((space, url)) = self.with_tabs(|tabs| {
            let node = tabs.node(id)?;
            let url = node.tab()?.get(Field::Url).filter(|url| !url.is_empty())?;
            Some((format_id(node.space), url.to_owned()))
        }) else {
            return Ok(None);
        };
        let history = self
            .states()
            .read(&space, &format_id(id))
            .unwrap_or_default();
        let config = ViewConfig::new(profile, &url, state());
        let view = match history {
            Some(bytes) => match ViewHandle::create(&config.session_state(&bytes)) {
                Err(stitch_sdk::Error::Invalid) => ViewHandle::create(&config)?,
                result => result?,
            },
            None => ViewHandle::create(&config)?,
        };
        page::attach(id, view);
        Ok(Some(view))
    }

    pub fn forget_history(&self, space: Id, id: Id) -> io::Result<()> {
        self.states().set(&format_id(space), &format_id(id), None)
    }

    fn save_tab(&self, tabs: &mut Tabs, id: Id, live: &page::Live) -> io::Result<()> {
        let Some(node) = tabs.node(id).filter(|n| n.open_tab()) else {
            return Ok(());
        };
        let space = format_id(node.space);
        let view = live.view;
        let state = view.state().map_err(io::Error::other)?;
        if live.pending(&state) {
            return self.forget_history(node.space, id);
        }
        let Some((url, title)) = state.history_entries().get(state.history_index() as usize) else {
            return Ok(());
        };
        if !(url.starts_with("https://") || url.starts_with("http://") || url == "about:blank") {
            return self.forget_history(node.space, id);
        }
        tabs.update(id, &[(Field::Url, Some(url)), (Field::Title, Some(title))])?;
        let history = (state.history_count() > 1)
            .then(|| view.save_history())
            .transpose()
            .map_err(io::Error::other)?;
        self.states()
            .set(&space, &format_id(id), history.as_deref())
    }

    /// The window is closing. Only committed history can override the last requested URL.
    pub fn save_session(&self) -> io::Result<()> {
        self.edit_tabs(|tabs, _| {
            let mut result = Ok(());
            for (id, live) in page::drain() {
                // A failed write must not skip the remaining tabs or their teardown.
                let saved = self.save_tab(tabs, id, &live);
                result = result.and(saved);
                let _ = live.view.destroy_for_window_close();
            }
            result
        })
    }
}
