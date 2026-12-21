use super::{Favicons, Field, Id, PoisonError, Tabs, format_id, json, site_host, write_id};
use crate::handler::Core;
use std::io::Write as _;

/// A tab as the recent tabs switcher lists it, or nothing for one it leaves out: closed, or in a locked folder. `active`
/// in a locked folder keeps its row, under the folder's name alone.
pub(super) fn row(
    out: &mut Vec<u8>,
    tabs: &Tabs,
    favicons: &mut Favicons,
    id: Id,
    active: Option<Id>,
) -> bool {
    let Some(node) = tabs.node(id) else {
        return false;
    };
    let Some(tab) = node.tab().filter(|tab| !tab.closed()) else {
        return false;
    };
    let locked = tabs
        .protecting_folder(id)
        .and_then(|folder| tabs.node(folder)?.folder())
        .filter(|folder| folder.lock.is_some() && !folder.unlocked);
    if locked.is_some() && Some(id) != active {
        return false;
    }
    out.extend_from_slice(b"{\"id\":");
    write_id(out, id);
    out.extend_from_slice(b",\"spaceId\":");
    write_id(out, node.space);
    out.extend_from_slice(b",\"title\":");
    if let Some(folder) = locked {
        json::string(out, &folder.name);
        out.extend_from_slice(
            br#","url":"","faviconDataURL":"","kind":"web","cwd":"","locked":true}"#,
        );
        return true;
    }
    let title = tab
        .get(Field::CustomTitle)
        .or_else(|| tab.get(Field::Title));
    json::string(out, title.unwrap_or_default());
    let url = tab.get(Field::Url).unwrap_or_default();
    out.extend_from_slice(b",\"url\":");
    json::string(out, url);
    out.extend_from_slice(b",\"faviconDataURL\":");
    let site = site_host(url);
    let private = tabs.space(node.space).is_some_and(|s| s.props.private);
    let partition = private.then(|| format_id(node.space));
    let key = lilo_store::favicons::key(partition.as_deref(), &site);
    if let Some(icon) = (!site.is_empty()).then(|| favicons.get(&key)).flatten() {
        icon.write_data_url(out);
    } else {
        out.extend_from_slice(b"\"\"");
    }
    out.extend_from_slice(b",\"kind\":");
    json::string(out, tab.get(Field::Kind).unwrap_or("web"));
    out.extend_from_slice(b",\"cwd\":");
    json::string(out, tab.get(Field::Cwd).unwrap_or_default());
    out.push(b'}');
    true
}

impl Core {
    /// The last visited pages, by title and address.
    pub fn recent_pages(&self, limit: usize) -> Vec<(String, String)> {
        let mut history = self.history.lock().unwrap_or_else(PoisonError::into_inner);
        let pages = history.recent_entries(limit);
        drop(history);
        pages
            .into_iter()
            .map(|page| (page.title, page.url))
            .collect()
    }

    /// Adds the switcher's row of `id`, which the window on `space` left at `left_at`. A private space lists its own
    /// tabs only, and no other space lists them.
    pub fn recent_tab(
        &self,
        out: &mut Vec<u8>,
        (space, private): (Id, bool),
        active: Option<Id>,
        id: Id,
        left_at: i64,
    ) -> bool {
        self.with_tabs(|tabs| {
            let owner = tabs
                .node(id)
                .and_then(|node| tabs.space(node.space).map(|s| (node.space, &s.props)));
            let Some((_, props)) =
                owner.filter(|(id, props)| *id == space || !private && !props.private)
            else {
                return false;
            };
            let mut favicons = self.favicons.lock().unwrap_or_else(PoisonError::into_inner);
            if !row(out, tabs, &mut favicons, id, active) {
                return false;
            }
            drop(favicons);
            out.pop();
            let runtime = self.runtime.lock().unwrap_or_else(PoisonError::into_inner);
            let terminal = runtime.get(id);
            let terminal = terminal.map(|r| (r.terminal_state.clone(), r.terminal_command.clone()));
            drop(runtime);
            let (state, command) = terminal.unwrap_or_default();
            for (key, text) in [
                ("spaceName", &*props.name),
                ("terminalState", &state),
                ("terminalCommand", &command),
            ] {
                let _ = write!(out, ",\"{key}\":");
                json::string(out, text);
            }
            let _ = write!(out, ",\"leftAt\":{left_at}}}");
            true
        })
    }
}
