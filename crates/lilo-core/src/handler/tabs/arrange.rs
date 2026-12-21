use super::{Field, Id, Section, io, site_host};
use crate::handler::Core;
use lilo_store::tabs::{Folder, Insert, Node};
use std::fmt::Write as _;

/// Orders text as a reader does: no case, and numbers by their value.
fn natural(text: &str) -> String {
    let mut key = String::with_capacity(text.len());
    let mut number = String::new();
    for c in text.to_lowercase().chars().chain(['\0']) {
        if c.is_ascii_digit() {
            number.push(c);
        } else {
            if !number.is_empty() {
                let _ = write!(key, "{:0>20}", number.trim_start_matches('0'));
                number.clear();
            }
            key.push(c);
        }
    }
    key
}

impl Core {
    /// A new folder of the window's space: first inside `parent`, which opens, or around the tabs `held`, in the place
    /// of the first. None when there is no room for it.
    pub fn new_folder(
        &self,
        window: u64,
        name: &str,
        parent: Option<Id>,
        held: &[Id],
    ) -> io::Result<Option<Id>> {
        self.edit_tabs(|tabs, now| {
            let Some(space) = tabs.shown_space(window) else {
                return Ok(None);
            };
            let mine = |id: Id| {
                tabs.node(id)
                    .filter(|node| node.space == space && !tabs.locked(id))
            };
            let held: Vec<Id> = held
                .iter()
                .copied()
                .filter(|&id| {
                    mine(id).is_some_and(|node| {
                        node.tab().is_some() && node.section != Section::Bookmarked
                    })
                })
                .collect();
            let first = held.first().and_then(|&id| mine(id));
            let parent = match (parent, first) {
                (Some(parent), _) if mine(parent).is_none() || !tabs.nests(parent) => {
                    return Ok(None);
                }
                (Some(parent), _) => Some(parent),
                (None, Some(first)) => first.parent.filter(|&folder| tabs.nests(folder)),
                (None, None) => None,
            };
            let section = first.map(|node| node.section);
            let section = section
                .or_else(|| Some(tabs.node(parent?)?.section))
                .unwrap_or(Section::Unpinned);
            let color = parent.and_then(|id| tabs.node(id)?.folder().map(|f| f.color.clone()));
            let at = first
                .filter(|node| node.parent == parent)
                .map(|_| tabs.index_of(held[0]));
            let id = tabs.fresh_id();
            let folder = Folder {
                name: name.into(),
                color: color.unwrap_or_else(|| "#5865f2".into()),
                ..Folder::default()
            };
            tabs.create_folder(space, id, folder, section, parent)?;
            if let Some(at) = at {
                tabs.move_item(id, parent, section, Insert::Index(at), now)?;
            }
            for (at, &tab) in held.iter().enumerate() {
                tabs.move_item(tab, Some(id), section, Insert::Index(at), now)?;
            }
            if let Some(parent) = parent {
                tabs.edit_folder(parent, |folder| folder.collapsed = false)?;
            }
            Ok(Some(id))
        })
    }

    /// Orders the loose open tabs of `space` once, by site then title or by title. Folders keep their places.
    pub fn sort_tabs(&self, space: Id, by_site: bool) -> io::Result<()> {
        self.edit_tabs(|tabs, now| {
            let Some(known) = tabs.space(space) else {
                return Ok(());
            };
            let mut order = known.roots(Section::Unpinned).to_vec();
            let is_tab = |id: &Id| tabs.node(*id).and_then(Node::tab).is_some();
            let mut loose: Vec<Id> = order.iter().copied().filter(is_tab).collect();
            loose.sort_by_cached_key(|&id| {
                let tab = tabs.node(id).and_then(Node::tab);
                let get = |field| tab.and_then(|tab| tab.get(field));
                let title = get(Field::CustomTitle).or_else(|| get(Field::Title));
                let site = by_site.then(|| site_host(get(Field::Url).unwrap_or_default()));
                (site, natural(title.unwrap_or_default()))
            });
            let mut sorted = loose.into_iter();
            for slot in &mut order {
                if is_tab(slot)
                    && let Some(next) = sorted.next()
                {
                    *slot = next;
                }
            }
            for (at, id) in order.into_iter().enumerate() {
                if tabs.index_of(id) != at {
                    tabs.move_item(id, None, Section::Unpinned, Insert::Index(at), now)?;
                }
            }
            Ok(())
        })
    }
}

#[test]
fn numbers_order_by_value() {
    let mut titles = ["Part 10", "part 2", "Part 1", "Intro"];
    titles.sort_by_cached_key(|title| natural(title));
    assert_eq!(titles, ["Intro", "Part 1", "part 2", "Part 10"]);
}
