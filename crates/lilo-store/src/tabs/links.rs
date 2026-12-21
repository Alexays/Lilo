use super::{Field, Id, Insert, Kind, Node, Section, Siblings, Tab, Tabs};

impl Insert {
    pub(super) fn offset(self, ids: &[Id], excluded: Option<Id>) -> usize {
        let siblings = ids.iter().copied().filter(|&id| Some(id) != excluded);
        let at = |id| siblings.clone().position(|item| item == id);
        let fallback = match self {
            Self::Index(index) => index,
            Self::Anchored {
                before,
                after,
                fallback,
            } => {
                if let Some(index) = before
                    .and_then(at)
                    .or_else(|| after.and_then(at).map(|i| i + 1))
                {
                    return index;
                }
                fallback
            }
        };
        fallback.min(siblings.count())
    }
}

impl Tabs {
    pub(super) fn insert_tab(
        &mut self,
        target: Siblings,
        index: usize,
        id: Id,
        tab: Tab,
        now: i64,
    ) {
        let Siblings {
            space,
            parent,
            section,
        } = target;
        self.insert(
            id,
            Node {
                space,
                parent,
                section,
                viewed_at: None,
                kind: Kind::Tab(tab),
            },
            index,
        );
        self.settle(id, now);
    }

    /// Resolve both neighbors once, before the first insertion changes the list.
    pub fn insert_links<'a>(
        &mut self,
        target: Siblings,
        position: Insert,
        urls: impl Iterator<Item = &'a str>,
        now: i64,
    ) -> Option<Id> {
        let Siblings {
            space,
            section,
            parent,
        } = target;
        self.space(space)?;
        if let Some(id) = parent {
            let node = self.node(id)?;
            let folder = node.folder()?;
            if section == Section::Bookmarked
                || node.space != space
                || node.section != section
                || folder.split.is_some()
                || self.locked(id)
                || folder.lock.is_some() && !folder.unlocked
            {
                return None;
            }
        }
        let start = position.offset(self.children(space, parent, section), None);
        let mut first = None;
        for (index, url) in (start..).zip(urls) {
            let id = self.fresh_id();
            let mut tab = Tab::default();
            tab.set(Field::Url, Some(url));
            if section.saved() {
                tab.set(Field::HomeUrl, Some(url));
            }
            self.insert_tab(target, index, id, tab, now);
            first.get_or_insert(id);
        }
        first
    }
}
