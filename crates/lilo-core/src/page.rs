//! Each tab's Stitch page, whose loading, history and error lilo-core reads from the engine for the chrome: the app keeps
//! no copy. Pages live on the Stitch thread, as does this.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write as _;
use std::mem::MaybeUninit;

use lilo_store::tabs::Id;
use stitch_embed::{
    STITCH_ERROR_DOMAIN_NONE, STITCH_ERROR_DOMAIN_PROCESS, StitchPageState, StitchStatus,
    StitchText, StitchView, stitch_view_page_state,
};
use stitch_sdk::json;

thread_local! {
    static PAGES: RefCell<HashMap<Id, u64>> = RefCell::default();
}

/// Makes the Stitch view `view` the page of tab `tab`, the 16 bytes of its UUID, in place of `replaced`; 0 unlinks
/// `replaced`, unless another view took its place.
///
/// # Safety
/// `tab` names 16 readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_tab_page_attach(tab: *const u8, view: u64, replaced: u64) {
    // SAFETY: the caller's contract.
    let tab = Id::from_be_bytes(unsafe { tab.cast::<[u8; 16]>().read_unaligned() });
    PAGES.with_borrow_mut(|pages| match view {
        0 if pages.get(&tab) == Some(&replaced) => drop(pages.remove(&tab)),
        0 => {}
        _ => drop(pages.insert(tab, view)),
    });
}

/// What the chrome shows of a page's state.
#[derive(Debug)]
pub struct Page<'a> {
    pub url: &'a str,
    pub loading: bool,
    pub progress: f32,
    pub back: bool,
    pub forward: bool,
    pub error_domain: u32,
    /// "<url>: <net error>" for a navigation's, why the helper ended for the process'.
    pub error: &'a str,
}

/// A tab without a page: loaded, with no history and no error.
pub const NONE: Page<'static> = Page {
    url: "",
    loading: false,
    progress: 1.0,
    back: false,
    forward: false,
    error_domain: STITCH_ERROR_DOMAIN_NONE,
    error: "",
};

fn text(text: StitchText) -> &'static str {
    if text.length == 0 {
        return "";
    }
    // SAFETY: the engine's texts stay valid until its next delivery on this thread, which no caller here outlives.
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(text.text, text.length) })
        .unwrap_or_default()
}

/// Appends the runtime fields of `tab`'s page, `,"isLoading":...`, when it has one the engine still has.
pub fn write_runtime(out: &mut Vec<u8>, tab: Id) -> bool {
    let Some(view) = PAGES.with_borrow(|pages| pages.get(&tab).copied()) else {
        return false;
    };
    let mut state = MaybeUninit::<StitchPageState>::uninit();
    // SAFETY: `state` is writable.
    if unsafe { stitch_view_page_state(StitchView { raw: view }, state.as_mut_ptr()) }
        != StitchStatus::Ok
    {
        return false;
    }
    // SAFETY: an ok status wrote it.
    let state = unsafe { state.assume_init() };
    runtime(
        out,
        &Page {
            url: text(state.url),
            loading: state.loading,
            progress: state.progress,
            back: state.history_index > 0,
            forward: usize::try_from(state.history_index)
                .is_ok_and(|index| index + 1 < state.history_count),
            error_domain: state.error.domain,
            error: text(state.error.message),
        },
    );
    true
}

/// The URL error code the error page reads for a net error name, as WebKit's: Chrome's name otherwise.
fn code(name: &str) -> i32 {
    match name {
        "NameNotResolved" | "AddressInvalid" => -1003,
        "TimedOut" | "ConnectionTimedOut" => -1001,
        "ConnectionRefused" | "ConnectionFailed" | "AddressUnreachable" => -1004,
        "ConnectionClosed" | "ConnectionReset" | "ConnectionAborted" | "EmptyResponse" => -1005,
        "InternetDisconnected" => -1009,
        "CertDateInvalid" => -1201,
        "CertAuthorityInvalid" => -1203,
        "CertCommonNameInvalid" | "CertInvalid" | "CertRevoked" => -1202,
        "SslProtocolError" | "SslVersionOrCipherMismatch" | "QuicHandshakeFailed" => -1200,
        _ => -1,
    }
}

/// Appends `page`'s loading, history and error as the chrome's tab fields, each one, `,"isLoading":...`.
pub fn runtime(out: &mut Vec<u8>, page: &Page<'_>) {
    // An ended helper's page is lost: it shows the error page until it loads again.
    let error = if page.loading || page.error_domain == STITCH_ERROR_DOMAIN_NONE {
        None
    } else if page.error_domain == STITCH_ERROR_DOMAIN_PROCESS {
        Some((-2000, page.error, page.url))
    } else {
        page.error
            .rsplit_once(": ")
            .map(|(url, name)| (code(name), name, url))
    };
    let progress = if page.loading { page.progress } else { 1.0 };
    let flag = |value: bool| if value { "true" } else { "false" };
    let _ = write!(
        out,
        ",\"isLoading\":{},\"progress\":{progress},\"canGoBack\":{},\"canGoForward\":{},\"hasNavigationError\":{},\"navigationErrorCode\":{}",
        flag(page.loading),
        flag(page.back),
        flag(page.forward),
        flag(error.is_some()),
        error.map_or(0, |(code, _, _)| code),
    );
    let (name, url) = error.map_or(("", ""), |(_, name, url)| (name, url));
    for (key, value) in [
        (
            "navigationErrorDomain",
            if error.is_some() { "Stitch" } else { "" },
        ),
        ("navigationErrorDescription", name),
        ("navigationErrorURL", url),
        ("navigationErrorRedirectedFrom", ""),
    ] {
        out.push(b',');
        json::string(out, key);
        out.push(b':');
        json::string(out, value);
    }
    let handshake = matches!(
        name,
        "SslProtocolError" | "SslVersionOrCipherMismatch" | "QuicHandshakeFailed"
    );
    // The engine lets no one past a revoked certificate.
    let _ = write!(
        out,
        ",\"navigationErrorNoCertificate\":{},\"navigationErrorUsesHSTS\":{}",
        flag(handshake),
        flag(name == "CertRevoked"),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use stitch_embed::STITCH_ERROR_DOMAIN_NET;

    fn fields(page: &Page<'_>) -> String {
        let mut out = b"{\"id\":1".to_vec();
        runtime(&mut out, page);
        out.push(b'}');
        String::from_utf8(out).expect("utf-8")
    }

    const LOADED: Page<'static> = Page {
        url: "https://example.com/",
        loading: false,
        progress: 0.4,
        back: true,
        forward: false,
        error_domain: STITCH_ERROR_DOMAIN_NONE,
        error: "",
    };

    #[test]
    fn a_page_tells_its_loading_and_history() {
        let loaded = fields(&LOADED);
        assert!(
            loaded.contains(r#""isLoading":false,"progress":1,"canGoBack":true,"canGoForward":false,"hasNavigationError":false,"navigationErrorCode":0"#),
            "{loaded}"
        );
        let loading = fields(&Page {
            loading: true,
            ..LOADED
        });
        assert!(
            loading.contains(r#""isLoading":true,"progress":0.4"#),
            "{loading}"
        );
    }

    #[test]
    fn a_failed_navigation_reads_as_webkit_error() {
        let failed = fields(&Page {
            error_domain: STITCH_ERROR_DOMAIN_NET,
            error: "https://example.org/a: CertRevoked",
            ..LOADED
        });
        for part in [
            r#""hasNavigationError":true,"navigationErrorCode":-1202"#,
            r#""navigationErrorDomain":"Stitch","navigationErrorDescription":"CertRevoked","navigationErrorURL":"https://example.org/a""#,
            r#""navigationErrorNoCertificate":false,"navigationErrorUsesHSTS":true"#,
        ] {
            assert!(failed.contains(part), "{failed}");
        }
        // A load under way hides the last one's failure.
        let again = fields(&Page {
            loading: true,
            error_domain: STITCH_ERROR_DOMAIN_NET,
            error: "https://example.org/a: TimedOut",
            ..LOADED
        });
        assert!(again.contains(r#""hasNavigationError":false"#), "{again}");
    }

    #[test]
    fn an_ended_helper_leaves_its_page_lost() {
        let lost = fields(&Page {
            error_domain: STITCH_ERROR_DOMAIN_PROCESS,
            error: "crashed",
            ..LOADED
        });
        assert!(
            lost.contains(r#""navigationErrorCode":-2000,"navigationErrorDomain":"Stitch","navigationErrorDescription":"crashed","navigationErrorURL":"https://example.com/""#),
            "{lost}"
        );
    }
}
