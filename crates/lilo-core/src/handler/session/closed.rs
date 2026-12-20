use super::{Core, Field, Id, page};
use crate::chrome;
use lilo_store::tabs::Section;
use std::io;
use stitch_sdk::{PageState, json};

fn web(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

pub(super) fn committed<'a>(live: &page::Live, state: &'a PageState) -> Option<(&'a str, &'a str)> {
    if live.pending(state) {
        return None;
    }
    let (url, title) = state
        .history_entries()
        .get(state.history_index() as usize)?;
    (web(url) || url == "about:blank").then_some((url, title))
}

impl Core {
    pub fn close_tab(&self, window: u64, id: Id) -> io::Result<Option<(Id, bool)>> {
        let live = page::live(id);
        let state = live.as_ref().and_then(|p| p.view.state().ok());
        let current = live
            .as_ref()
            .zip(state.as_ref())
            .and_then(|(p, s)| committed(p, s));
        let mut undo = Vec::new();
        let closed = self.edit_tabs(|tabs, now| {
            let Some(node) = tabs
                .node(id)
                .filter(|n| n.open_tab() && Some(n.space) == tabs.shown_space(window))
            else {
                return Ok(None);
            };
            let space = node.space;
            let active = tabs.active(window, space) == Some(id);
            let tab = node.tab().expect("open tab");
            let (url, title) = current.unwrap_or_else(|| {
                (
                    tab.get(Field::Url).unwrap_or_default(),
                    tab.get(Field::Title).unwrap_or_default(),
                )
            });
            let record = node.section == Section::Unpinned && web(url);
            if record {
                undo.extend_from_slice(br#"{"event":"tabClosedUndoable","title":"#);
                json::string(&mut undo, if title.is_empty() { url } else { title });
                undo.push(b'}');
            }
            let fields =
                current.map(|(url, title)| [(Field::Url, Some(url)), (Field::Title, Some(title))]);
            tabs.close(
                id,
                record,
                fields.as_ref().map_or(&[][..], |v| v.as_slice()),
                now,
            )?;
            Ok(Some((space, active)))
        })?;
        if !undo.is_empty() {
            chrome::send(window, &undo);
        }
        Ok(closed)
    }

    pub fn restore_closed_tab(&self, window: u64) -> io::Result<bool> {
        self.edit_tabs(|tabs, now| {
            let Some(space) = tabs.shown_space(window) else {
                return Ok(false);
            };
            let entry = tabs.recently_closed().rev().find_map(|closed| {
                let [tab] = closed.tabs.as_slice() else {
                    return None;
                };
                let url = tab.tab.get(Field::Url)?;
                (tab.space == space
                    && tab.section == Section::Unpinned
                    && web(url)
                    && tabs.node(tab.id).is_none())
                .then_some(closed.id)
            });
            let Some(entry) = entry else { return Ok(false) };
            tabs.reopen(entry, None, Some(window), now)?;
            Ok(true)
        })
    }
}
