use super::{Core, Field, Id, format_id, io, page};
use crate::handler::sidebar;
use lilo_store::tabs::{Section, Tabs};
use stitch_sdk::PageState;

#[derive(Clone, Copy)]
pub(crate) enum Checkpoint {
    Initial,
    Replace,
    Metadata,
    Navigation,
    Shutdown,
}

fn commit_fields(
    tabs: &mut Tabs,
    id: Id,
    url: &str,
    title: &str,
    has_error: bool,
) -> io::Result<()> {
    let Some(node) = tabs.node(id) else {
        return Ok(());
    };
    let tab = node.tab();
    // A page that failed to load has no name: its tab keeps the one it had there.
    let kept = title.is_empty() && has_error && tab.and_then(|t| t.get(Field::Url)) == Some(url);
    let refresh_home = !title.is_empty()
        && !has_error
        && node.section != Section::Unpinned
        && tab
            .and_then(|t| t.get(Field::HomeUrl))
            .is_some_and(|home| sidebar::same_home(url, home));
    let fields = [
        (Field::Url, Some(url)),
        (Field::Title, Some(title)),
        (Field::HomeTitle, Some(title)),
    ];
    let count = if kept {
        1
    } else if refresh_home {
        3
    } else {
        2
    };
    tabs.update(id, &fields[..count])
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
            commit_fields(tabs, id, url, title, state.error_domain() != 0)?;
        }
        let regular = tabs.space(space).is_some_and(|s| !s.props.private);
        // A load under way replaces nothing: the history on disk is still the tab's.
        if regular && committed.is_some() && !matches!(mode, Checkpoint::Metadata) {
            if state.history_count() < 2 {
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

#[cfg(test)]
mod tests {
    use super::*;
    use lilo_store::tabs::{SpaceProps, Tab};

    #[test]
    fn commit_refreshes_pinned_home_title_at_home_url_without_touching_custom_title() {
        let dir = std::env::temp_dir().join(format!("lilo-checkpoint-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut tabs = Tabs::open(&dir, 1).unwrap();
        let space = tabs.fresh_id();
        tabs.put_space_props(space, SpaceProps::default());
        let id = tabs.fresh_id();
        tabs.create_tab(space, id, Tab::default(), Section::Unpinned, None, 1)
            .unwrap();
        tabs.update(
            id,
            &[
                (Field::Url, Some("https://code.example/org/repo")),
                (Field::Title, Some("Page not found")),
            ],
        )
        .unwrap();
        tabs.set_pinned(id, true, 2).unwrap();
        tabs.update(id, &[(Field::CustomTitle, Some("My Pin"))])
            .unwrap();
        assert_eq!(
            tabs.node(id).unwrap().tab().unwrap().get(Field::HomeTitle),
            Some("Page not found")
        );

        // An error commit at home does not overwrite HomeTitle.
        commit_fields(
            &mut tabs,
            id,
            "https://code.example/org/repo",
            "Error",
            true,
        )
        .unwrap();
        assert_eq!(
            tabs.node(id).unwrap().tab().unwrap().get(Field::HomeTitle),
            Some("Page not found")
        );

        // A clean commit at home (matching case-insensitively) refreshes HomeTitle and preserves CustomTitle.
        commit_fields(
            &mut tabs,
            id,
            "https://CODE.EXAMPLE:443/org/repo",
            "org/repo: Main",
            false,
        )
        .unwrap();
        let tab = tabs.node(id).unwrap().tab().unwrap();
        assert_eq!(tab.get(Field::HomeTitle), Some("org/repo: Main"));
        assert_eq!(tab.get(Field::CustomTitle), Some("My Pin"));

        // Navigating away from home leaves HomeTitle intact and sidebar shows it.
        commit_fields(
            &mut tabs,
            id,
            "https://code.example/org/repo/commits/main",
            "Commits",
            false,
        )
        .unwrap();
        let tab = tabs.node(id).unwrap().tab().unwrap();
        assert_eq!(tab.get(Field::HomeTitle), Some("org/repo: Main"));
        assert_eq!(tab.get(Field::CustomTitle), Some("My Pin"));
        assert_eq!(
            sidebar::home_title(tab, Section::Pinned).as_deref(),
            Some("org/repo: Main")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
