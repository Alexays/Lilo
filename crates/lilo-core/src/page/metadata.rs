use super::live;
use lilo_store::tabs::{Field, Id, Tabs};

pub fn web_url(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://") || url == "about:blank"
}

/// Fold the delivered destination into the same transaction that needs it.
/// A pending navigation still belongs to the address the user requested.
pub fn refresh(tabs: &mut Tabs, id: Option<Id>) -> std::io::Result<()> {
    if let Some(id) = id
        && let Some(page) = live(id)
        && tabs.node(id).is_some_and(lilo_store::tabs::Node::open_tab)
        && let Ok(state) = page.view.state()
        && let Some((url, title)) = page.committed(&state)
    {
        tabs.update(id, &[(Field::Url, Some(url)), (Field::Title, Some(title))])?;
    }
    Ok(())
}
