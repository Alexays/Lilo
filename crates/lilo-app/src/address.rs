use super::{Host, Result, WINDOW, web_url};
use lilo_core::{chrome, page};
use stitch_sdk::{PageState, ViewHandle, json, window::Clipboard};

const COPIED: &[u8] = br#"{"event":"urlCopied"}"#;
const FAILED: &[u8] = br#"{"event":"urlCopyFailed"}"#;

fn copy_feedback(
    url: Option<&str>,
    write: impl FnOnce(&str) -> stitch_sdk::Result<()>,
) -> &'static [u8] {
    if url.is_some_and(|url| url != "about:blank" && web_url(url) && write(url).is_ok()) {
        COPIED
    } else {
        FAILED
    }
}

impl Host {
    fn selected_state(&self) -> stitch_sdk::Result<Option<PageState>> {
        let mounted = self.page.view();
        let selected = mounted.or_else(|| self.active().and_then(page::view));
        selected.map(ViewHandle::state).transpose()
    }

    pub(super) fn copy_page_url(&self) {
        let state = self.selected_state().unwrap_or_default();
        let url = state.as_ref().map(PageState::url);
        chrome::send(WINDOW, copy_feedback(url, Clipboard::write_text));
    }

    pub(super) fn open_address(&self) -> Result<()> {
        let mut msg = br#"{"event":"toggleCommandBar","selectAll":true"#.to_vec();
        if let Some(state) = self.selected_state()? {
            self.window.focus_embedded(self.child, "")?;
            msg.extend_from_slice(br#","prefill":"#);
            json::string(&mut msg, state.url());
        }
        msg.push(b'}');
        chrome::send(WINDOW, &msg);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_reports_the_writer_result_and_preserves_the_full_url() {
        let url = "https://example.com/final?q=a%20b#section";
        let copied = copy_feedback(Some(url), |text| {
            assert_eq!(text, url);
            Ok(())
        });
        assert_eq!(copied, COPIED);
        let unavailable = |_: &str| Err(stitch_sdk::Error::Unsupported);
        assert_eq!(copy_feedback(Some(url), unavailable), FAILED);
    }

    #[test]
    fn absent_and_internal_pages_leave_the_clipboard_alone() {
        for url in [None, Some(""), Some("about:blank"), Some("file:///example")] {
            assert_eq!(copy_feedback(url, |_| panic!("unexpected write")), FAILED);
        }
    }
}
