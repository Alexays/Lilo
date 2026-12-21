use super::{Host, Result, web_url};
use lilo_core::{chrome, page};
use stitch_sdk::{PageState, ViewHandle, json, window::Clipboard};

const COPIED: &[u8] = br#"{"event":"urlCopied"}"#;
const FAILED: &[u8] = br#"{"event":"urlCopyFailed"}"#;

/// Copies `text`, by default the address itself, of a page that has one.
fn copy_feedback(
    url: Option<&str>,
    text: Option<&str>,
    write: impl FnOnce(&[(String, Vec<u8>, String)]) -> stitch_sdk::Result<()>,
) -> &'static [u8] {
    if let Some(url) = url.filter(|&s| s != "about:blank" && web_url(s))
        && write(&[(
            "text/plain".into(),
            text.unwrap_or(url).into(),
            String::new(),
        )])
        .is_ok()
    {
        COPIED
    } else {
        FAILED
    }
}

impl Host {
    pub(super) fn selected_state(&self) -> stitch_sdk::Result<Option<PageState>> {
        let mounted = self.page().view();
        let selected = mounted.or_else(|| self.active().and_then(page::view));
        selected.map(ViewHandle::state).transpose()
    }

    pub(super) fn copy_page_url(&self) {
        let state = self.selected_state().unwrap_or_default();
        self.copy(state.as_ref().map(PageState::url), None);
    }

    pub(super) fn copy(&self, url: Option<&str>, text: Option<&str>) {
        chrome::send(self.id, copy_feedback(url, text, Clipboard::write));
    }

    pub(super) fn open_address(&self) -> Result<()> {
        let mut msg = br#"{"event":"toggleCommandBar","selectAll":true"#.to_vec();
        if let Some(state) = self.selected_state()? {
            self.window.focus_embedded(self.child, "")?;
            msg.extend_from_slice(br#","prefill":"#);
            json::string(&mut msg, state.url());
        }
        msg.push(b'}');
        chrome::send(self.id, &msg);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_reports_the_writer_result_and_preserves_the_full_url() {
        let url = "https://example.com/final?q=a%20b#section";
        let copied = copy_feedback(Some(url), None, |items| {
            assert_eq!(
                items,
                &[("text/plain".into(), url.as_bytes().to_vec(), String::new())]
            );
            Ok(())
        });
        assert_eq!(copied, COPIED);
        let failed = copy_feedback(Some(url), None, |_| Err(stitch_sdk::Error::Unsupported));
        assert_eq!(failed, FAILED);
    }

    #[test]
    fn absent_and_internal_pages_leave_the_clipboard_alone() {
        for url in [None, Some(""), Some("about:blank"), Some("file:///example")] {
            assert_eq!(
                copy_feedback(url, None, |_| panic!("unexpected write")),
                FAILED
            );
        }
    }
}
