use super::{Core, Id, LAST, chrome, format_id, io, public};
use crate::handler::now_ms;
use std::sync::PoisonError;

impl Core {
    /// Returns whether the mounted space changed and the pages to release after the swap.
    pub fn delete_space(&self, window: u64, id: Id) -> io::Result<(bool, Vec<Id>)> {
        let mut tabs = self.tabs.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(current) = tabs.shown_space(window).filter(|s| public(&tabs, *s)) else {
            return Ok((false, Vec::new()));
        };
        if !public(&tabs, id) || tabs.shown().any(|(w, s)| w != window && s == id) {
            return Ok((false, Vec::new()));
        }
        let changed = current == id;
        let active = if changed {
            let next = tabs
                .spaces()
                .filter(|(other, s)| *other != id && !s.props.private)
                .min_by_key(|(other, s)| (s.props.sort_order, *other));
            let Some((next, _)) = next else {
                return Ok((false, Vec::new()));
            };
            next
        } else {
            current
        };
        self.states().remove_space(&format_id(id))?;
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
        let event = format!(
            r#"{{"event":"spaceDeleted","id":"{}","activeSpaceId":"{active_id}"}}"#,
            format_id(id)
        );
        chrome::send(window, event.as_bytes());
        if changed {
            self.post_space(window, active, None);
        }
        Ok((changed, pages))
    }
}
