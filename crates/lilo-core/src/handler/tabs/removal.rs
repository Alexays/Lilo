use super::{Id, PoisonError, Tabs, io, now_ms};
use crate::handler::Core;

#[derive(Debug, PartialEq, Eq)]
pub struct FolderRemoval {
    space: Id,
    pub id: Id,
    pub name: Box<str>,
    pub split: bool,
    members: Vec<Id>,
    pub count: usize,
}

impl FolderRemoval {
    fn capture(tabs: &Tabs, window: u64, id: Id) -> Option<Self> {
        let space = tabs.shown_space(window)?;
        let folder = tabs.node(id).filter(|n| n.space == space)?.folder()?;
        let protected = |f: &lilo_store::tabs::Folder| f.agent_owned || f.lock.is_some();
        if tabs.locked(id) || protected(folder) {
            return None;
        }
        let mut members = Vec::new();
        let mut count = 0;
        let mut blocked = false;
        tabs.walk_folder(id, |child, node, _| {
            members.push(child);
            blocked |= node.folder().is_some_and(protected);
            count += usize::from(node.tab().is_some());
        });
        (!blocked).then(|| Self {
            space,
            id,
            name: folder.name.clone(),
            split: folder.split.is_some(),
            members,
            count,
        })
    }
}

impl Core {
    pub fn folder_removal(&self, window: u64, id: Id) -> Option<FolderRemoval> {
        self.with_tabs(|tabs| FolderRemoval::capture(tabs, window, id))
    }

    pub fn remove_folder(
        &self,
        window: u64,
        request: &FolderRemoval,
    ) -> io::Result<Option<(Id, Vec<Id>)>> {
        let mut tabs = self.tabs.lock().unwrap_or_else(PoisonError::into_inner);
        if FolderRemoval::capture(&tabs, window, request.id).as_ref() != Some(request) {
            return Ok(None);
        }
        let now = now_ms();
        tabs.delete_folder(request.id, !request.split, now)?;
        let removed = self.commit_tabs(&mut tabs, now)?.forget;
        drop(tabs);
        Ok(Some((request.space, removed)))
    }
}
