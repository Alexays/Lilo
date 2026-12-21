use super::{Core, Id, LAST, chrome, editable, format_id, io, select};
use crate::handler::now_ms;
use std::sync::PoisonError;

impl Core {
    /// Returns whether the mounted space changed and the pages to release after the swap.
    pub fn delete_space(&self, window: u64, id: Id) -> io::Result<(bool, Vec<Id>)> {
        let mut tabs = self.tabs.lock().unwrap_or_else(PoisonError::into_inner);
        let Some((current, _)) = editable(&tabs, window, id) else {
            return Ok((false, Vec::new()));
        };
        let Some(active) = select(&tabs, Some(current), Some(id)) else {
            return Ok((false, Vec::new()));
        };
        let changed = current != active;
        let key = format_id(id);
        self.states().remove_space(&key)?;
        tabs.delete_space(id);
        if changed {
            tabs.show(window, Some(active));
        }
        let pages = self.commit_tabs(&mut tabs, now_ms())?.forget;
        drop(tabs);
        let active_id = format_id(active);
        if changed {
            self.settings.set(LAST, Some(&active_id));
        }
        let event =
            format!(r#"{{"event":"spaceDeleted","id":"{key}","activeSpaceId":"{active_id}"}}"#);
        chrome::send(window, event.as_bytes());
        if changed {
            self.post_space(window, active, None);
        }
        Ok((changed, pages))
    }
}
