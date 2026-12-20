use super::{Live, live};
use lilo_store::tabs::{Field, Id, Tabs};
use stitch_sdk::PageState;

pub fn web_url(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://") || url == "about:blank"
}

impl Live {
    pub fn committed<'a>(&self, state: &'a PageState) -> Option<(&'a str, &'a str)> {
        if self.pending(state) {
            return None;
        }
        let (url, title) = state
            .history_entries()
            .get(state.history_index() as usize)?;
        web_url(url).then_some((url, title))
    }
}

/// Fold the delivered destination into the same transaction that needs it.
/// A pending navigation still belongs to the address the user requested.
pub fn refresh(tabs: &mut Tabs, id: Id) -> std::io::Result<()> {
    if let Some(page) = live(id)
        && tabs.node(id).is_some_and(lilo_store::tabs::Node::open_tab)
        && let Ok(state) = page.view.state()
        && let Some((url, title)) = page.committed(&state)
    {
        tabs.update(id, &[(Field::Url, Some(url)), (Field::Title, Some(title))])?;
    }
    Ok(())
}
