use super::{Core, Id, chrome, editable, format_id, io, select};
use crate::handler::now_ms;
use std::sync::PoisonError;

impl Core {
    /// Returns whether the mounted space changed and the pages to release after the swap.
    pub fn delete_space(&self, window: u64, id: Id, private: bool) -> io::Result<(bool, Vec<Id>)> {
        let mut tabs = self.tabs.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(current) = tabs.shown_space(window) else {
            return Ok((false, Vec::new()));
        };
        if private {
            if !tabs.space(id).is_some_and(|s| s.props.private)
                || tabs.shown().any(|(w, s)| w != window && s == id)
            {
                return Ok((false, Vec::new()));
            }
        } else if editable(&tabs, window, id).is_none() {
            return Ok((false, Vec::new()));
        }
        let Some(active) = (current != id)
            .then_some(current)
            .or_else(|| select(&tabs, None, Some(id)))
        else {
            return Ok((false, Vec::new()));
        };
        let changed = current != active;
        let key = format_id(id);
        if !private {
            self.states().remove_space(&key)?;
        }
        tabs.delete_space(id);
        self.index_spaces(&tabs);
        if changed {
            tabs.show(window, Some(active));
        }
        let pages = self.commit_tabs(&mut tabs, now_ms())?.forget;
        drop(tabs);
        let active_id = format_id(active);
        if changed {
            self.remember_space(active);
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
