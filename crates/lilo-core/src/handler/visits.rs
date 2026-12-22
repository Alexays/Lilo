use super::{Core, Ordering, PoisonError, entry, io, now_ms, removed, session::Checkpoint};
use crate::{extensions, page};
use lilo_store::{history::Entry, tabs::Id};
use stitch_sdk::PageState;

pub(super) fn visited(changed: &mut Vec<u8>, item: &Entry) {
    changed.extend_from_slice(br#"{"visited":"#);
    entry(changed, item, false);
    changed.push(b'}');
}

impl Core {
    pub(super) fn publish(&self, changed: &[u8]) {
        let profile = self.stitch_profile.load(Ordering::Acquire);
        if profile != 0 && extensions::has_extensions(profile) {
            extensions::publish_core_change(profile, changed);
        }
        if changed.starts_with(br#"{"visited":"#) || changed.starts_with(br#"{"removed":"#) {
            self.tell_history_readers();
        }
        (self.changed)(changed);
    }

    /// Forgets the visits since `since`, in milliseconds since 1970; all of them for 0.
    pub fn clear_history(&self, since: i64) -> io::Result<()> {
        let mut changed = Vec::new();
        let mut history = self.history.lock().unwrap_or_else(PoisonError::into_inner);
        if since == 0 {
            history.clear_all()?;
            removed(&mut changed, true, &[]);
        } else {
            let urls = history.delete_range(since, i64::MAX)?;
            removed(&mut changed, false, &urls);
        }
        drop(history);
        if !changed.is_empty() {
            self.publish(&changed);
        }
        Ok(())
    }

    /// The bytes the profile keeps, for Clear Browsing Data, with those the engine counted of the sites' storage.
    pub fn browsing_data_sizes(&self, storage: Option<u64>) -> Vec<u8> {
        let mut history = self.history.lock().unwrap_or_else(PoisonError::into_inner);
        let (pages, bytes) = history.usage();
        drop(history);
        let storage = storage.map_or_else(String::new, |bytes| format!(r#","storage":{bytes}"#));
        format!(
            r#"{{"event":"browsingDataSizesLoaded"{storage},"history":{bytes},"historyEntries":{pages}}}"#
        )
        .into_bytes()
    }

    pub(crate) fn checkpoint_page(
        &self,
        id: Id,
        live: &page::Live,
        state: &PageState,
        mode: Checkpoint,
    ) -> io::Result<bool> {
        let Some((url, title)) = live.committed(state) else {
            return Ok(false);
        };
        let visit = self.edit_tabs(|tabs, _| self.save_tab(tabs, id, live, state, mode))?;
        if visit && state.error_domain() == 0 && url == state.url() && url.starts_with("http") {
            self.visit(url, title)?;
        }
        Ok(true)
    }

    /// A visit of a page no tab holds yet is its window's to tell.
    pub fn visit(&self, url: &str, title: &str) -> io::Result<()> {
        let mut history = self.history.lock().unwrap_or_else(PoisonError::into_inner);
        history.record_visit(url, title, None, now_ms())?;
        drop(history);
        self.tell_history_readers();
        Ok(())
    }
}

#[test]
fn the_sizes_of_browsing_data_count_the_history() {
    let dir = std::env::temp_dir().join(format!("lilo-browsing-data-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let core = Core::open(&dir, |_| {}).unwrap();
    core.handle(br#"{"action":"visit","payload":{"url":"https://example.com/","title":"A"}}"#);
    let sizes = String::from_utf8(core.browsing_data_sizes(None)).unwrap();
    let head = r#"{"event":"browsingDataSizesLoaded","history":"#;
    assert!(sizes.starts_with(head), "{sizes}");
    assert!(sizes.ends_with(r#","historyEntries":1}"#), "{sizes}");

    // What `clearBrowsingData` asks of the history: nothing is that recent, then all of it.
    let entries = || {
        let sizes = String::from_utf8(core.browsing_data_sizes(Some(7))).unwrap();
        sizes.rsplit(':').next().unwrap().to_owned()
    };
    core.clear_history(i64::MAX - 1).unwrap();
    assert_eq!(entries(), "1}");
    core.clear_history(1).unwrap();
    assert_eq!(entries(), "0}");
    core.handle(br#"{"action":"visit","payload":{"url":"https://example.com/","title":"A"}}"#);
    core.clear_history(0).unwrap();
    assert_eq!(entries(), "0}");
    drop(core);
    std::fs::remove_dir_all(dir).unwrap();
}
