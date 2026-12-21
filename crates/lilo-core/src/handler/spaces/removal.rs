use super::{Core, Id, chrome, format_id, io};
use crate::handler::now_ms;
use std::sync::PoisonError;

impl Core {
    /// Deletes a space no window shows and returns the pages to release, or nothing when it has to stay: the last
    /// regular space does.
    pub fn delete_space(&self, window: u64, id: Id) -> io::Result<Option<Vec<Id>>> {
        let mut tabs = self.tabs.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(private) = tabs.space(id).map(|s| s.props.private) else {
            return Ok(None);
        };
        if tabs.shown().any(|(_, shown)| shown == id) || self.home.other_space(id).is_none() {
            return Ok(None);
        }
        let key = format_id(id);
        if !private {
            self.states().remove_space(&key)?;
        }
        tabs.delete_space(id);
        self.home.index().remove_space(id);
        self.sync_spaces(&mut tabs);
        let pages = self.commit_tabs(&mut tabs, now_ms())?.forget;
        drop(tabs);
        chrome::send(
            window,
            format!(r#"{{"event":"spaceDeleted","id":"{key}"}}"#).as_bytes(),
        );
        Ok(Some(pages))
    }
}
