use super::{Host, Result, WINDOW, web_url};
use lilo_core::chrome;
use stitch_sdk::{json, window::Clipboard};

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
    pub(super) fn copy_page_url(&self) {
        let state = self.page.view().and_then(|view| view.state().ok());
        chrome::send(
            WINDOW,
            copy_feedback(
                state.as_ref().map(stitch_sdk::PageState::url),
                Clipboard::write_text,
            ),
        );
    }

    pub(super) fn open_address(&self) -> Result<()> {
        if let Some(view) = self.page.view() {
            self.window.focus_embedded(self.child, "")?;
            let mut msg = br#"{"event":"openCommandBar","selectAll":true,"prefill":"#.to_vec();
            json::string(&mut msg, view.state()?.url());
            msg.push(b'}');
            chrome::send(WINDOW, &msg);
        } else {
            chrome::send(WINDOW, br#"{"event":"openCommandBar","selectAll":true}"#);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_reports_the_writer_result_and_preserves_the_full_url() {
        let url = "https://example.com/final?q=a%20b#section";
        assert_eq!(
            copy_feedback(Some(url), |text| {
                assert_eq!(text, url);
                Ok(())
            }),
            COPIED
        );
        assert_eq!(
            copy_feedback(Some(url), |_| Err(stitch_sdk::Error::Unsupported)),
            FAILED
        );
    }

    #[test]
    fn absent_and_internal_pages_leave_the_clipboard_alone() {
        for url in [None, Some(""), Some("about:blank"), Some("file:///example")] {
            assert_eq!(copy_feedback(url, |_| panic!("unexpected write")), FAILED);
        }
    }
}
