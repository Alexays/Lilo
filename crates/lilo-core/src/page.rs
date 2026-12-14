//! Each tab's Stitch page, whose loading, history and error lilo-core reads from the engine for the chrome: the app keeps
//! no copy. Pages live on the Stitch thread, as does this.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write as _;
use std::mem::MaybeUninit;

use lilo_store::tabs::Id;
use stitch_embed::{
    STITCH_CHANGED_ERROR, STITCH_CHANGED_HISTORY, STITCH_CHANGED_LOADING, STITCH_CHANGED_URL,
    STITCH_ERROR_DOMAIN_NONE, STITCH_ERROR_DOMAIN_PROCESS, STITCH_NAVIGATE_KIND_LOAD,
    StitchNavigate, StitchPageState, StitchStatus, StitchText, StitchView, stitch_view_navigate,
    stitch_view_page_state,
};
use stitch_sdk::json;

/// What lilo-core holds of a tab's page beside the engine's state.
#[derive(Default)]
struct Entry {
    /// The Stitch view, 0 while the tab waits for one.
    view: u64,
    /// Lilo asked the page to load and the engine has not answered yet: the tab shows loading.
    asked: bool,
    /// The URL no page could be made for, which the tab shows lost while it has no view.
    lost: String,
}

thread_local! {
    static PAGES: RefCell<HashMap<Id, Entry>> = RefCell::default();
}

const fn id(tab: *const u8) -> Id {
    // SAFETY: every caller's contract: `tab` names 16 readable bytes.
    Id::from_be_bytes(unsafe { tab.cast::<[u8; 16]>().read_unaligned() })
}

fn state(view: u64) -> Option<StitchPageState> {
    let mut state = MaybeUninit::<StitchPageState>::uninit();
    // SAFETY: `state` is writable.
    let status = unsafe { stitch_view_page_state(StitchView { raw: view }, state.as_mut_ptr()) };
    // SAFETY: an ok status wrote it.
    (status == StitchStatus::Ok).then(|| unsafe { state.assume_init() })
}

/// Makes the Stitch view `view` the page of tab `tab`, the 16 bytes of its UUID, in place of `replaced`; 0 forgets the
/// tab's page, ask and loss, unless another view took `replaced`'s place.
///
/// # Safety
/// `tab` names 16 readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_tab_page_attach(tab: *const u8, view: u64, replaced: u64) {
    let tab = id(tab);
    PAGES.with_borrow_mut(|pages| match view {
        0 if pages.get(&tab).is_some_and(|entry| entry.view == replaced) => {
            drop(pages.remove(&tab));
        }
        0 => {}
        _ => pages.entry(tab).or_default().view = view,
    });
}

/// Lilo asks tab `tab` to load the UTF-8 URL `url`: the tab shows loading from now until its page's engine answers
/// (lilo_tab_page_updated). Navigates the tab's page, false when it has none or the engine refused; an empty `url` only
/// marks the ask, for a page being made to load it.
///
/// # Safety
/// `tab` names 16 readable bytes and `url` `url_len`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_tab_load(tab: *const u8, url: *const u8, url_len: usize) -> bool {
    let tab = id(tab);
    let view = PAGES.with_borrow_mut(|pages| {
        let entry = pages.entry(tab).or_default();
        entry.lost.clear();
        entry.asked = true;
        entry.view
    });
    if view == 0 || url_len == 0 {
        return false;
    }
    let navigate = StitchNavigate {
        kind: STITCH_NAVIGATE_KIND_LOAD,
        url: StitchText {
            text: url,
            length: url_len,
        },
        delta: 0,
        replace: false,
    };
    // SAFETY: `navigate` is readable and its URL is the caller's.
    unsafe {
        stitch_view_navigate(StitchView { raw: view }, &raw const navigate) == StitchStatus::Ok
    }
}

/// Tab `tab`'s page delivered an update of `changed`, `STITCH_CHANGED_*` bits: the first that tells its URL, loading,
/// history or error answers Lilo's ask, whether the load started, failed, stayed in the document or was refused.
///
/// # Safety
/// `tab` names 16 readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_tab_page_updated(tab: *const u8, changed: u32) {
    if changed
        & (STITCH_CHANGED_URL
            | STITCH_CHANGED_LOADING
            | STITCH_CHANGED_HISTORY
            | STITCH_CHANGED_ERROR)
        == 0
    {
        return;
    }
    let tab = id(tab);
    PAGES.with_borrow_mut(|pages| {
        if let Some(entry) = pages.get_mut(&tab) {
            entry.asked = false;
        }
    });
}

/// Whether tab `tab` shows loading: Lilo asked it a load the engine has not taken up yet, or its page loads.
///
/// # Safety
/// `tab` names 16 readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_tab_page_loading(tab: *const u8) -> bool {
    let mut loading = false;
    with_page(id(tab), |page| loading = page.loading);
    loading
}

/// Keeps `lost`, the URL no page could be made for tab `tab`, empty for none.
pub fn lose(tab: Id, lost: &str) {
    PAGES.with_borrow_mut(|pages| match pages.get_mut(&tab) {
        Some(entry) => lost.clone_into(&mut entry.lost),
        None if lost.is_empty() => {}
        None => drop(pages.insert(
            tab,
            Entry {
                lost: lost.to_owned(),
                ..Entry::default()
            },
        )),
    });
}

/// Runs `read` on what the chrome shows of `tab`'s page, when lilo-core holds anything of it: the engine's state
/// for its view, else its loss or the ask waiting for one. An ask the engine took up is forgotten here.
fn with_page(tab: Id, read: impl FnOnce(&Page<'_>)) -> bool {
    PAGES.with_borrow_mut(|pages| {
        let Some(entry) = pages.get_mut(&tab) else {
            return false;
        };
        let Some(state) = state(entry.view) else {
            let page = match (entry.lost.is_empty(), entry.asked) {
                (true, true) => Page {
                    loading: true,
                    progress: 0.0,
                    ..NONE
                },
                (false, _) => Page {
                    url: &entry.lost,
                    error_domain: STITCH_ERROR_DOMAIN_PROCESS,
                    ..NONE
                },
                (true, false) => NONE,
            };
            read(&page);
            return true;
        };
        read(&Page {
            url: text(state.url),
            loading: state.loading || entry.asked,
            progress: if state.loading { state.progress } else { 0.0 },
            back: state.history_index > 0,
            forward: usize::try_from(state.history_index)
                .is_ok_and(|index| index + 1 < state.history_count),
            error_domain: state.error.domain,
            error: text(state.error.message),
        });
        true
    })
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

/// Appends the runtime fields of `tab`'s page, `,"isLoading":...`, when lilo-core holds anything of it.
pub fn write_runtime(out: &mut Vec<u8>, tab: Id) -> bool {
    with_page(tab, |page| runtime(out, page))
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
    fn an_ask_loads_until_a_page_takes_it_and_a_page_never_made_shows_lost() {
        let tab = 7_u128.to_be_bytes();
        let url = "https://example.com/";
        // SAFETY: `tab` and `url` are readable for their lengths.
        let load = || unsafe { lilo_tab_load(tab.as_ptr(), url.as_ptr(), url.len()) };
        // SAFETY: `tab` is readable.
        let forget = || unsafe { lilo_tab_page_attach(tab.as_ptr(), 0, 0) };
        let written = || {
            let mut out = Vec::new();
            write_runtime(&mut out, 7).then(|| String::from_utf8(out).expect("utf-8"))
        };
        assert!(!load(), "no page to navigate yet");
        // SAFETY: `tab` is readable.
        let loading = unsafe { lilo_tab_page_loading(tab.as_ptr()) };
        assert!(loading, "the tab loads from the ask");
        assert!(
            written().is_some_and(|fields| fields.contains(r#""isLoading":true,"progress":0,"#))
        );
        // The page could not be made: the ask goes with it, and the tab shows lost.
        forget();
        assert_eq!(written(), None);
        lose(7, url);
        let lost = written().expect("a lost page");
        assert!(
            lost.contains(r#""isLoading":false,"progress":1,"canGoBack":false,"canGoForward":false,"hasNavigationError":true,"navigationErrorCode":-2000"#)
                && lost.contains(r#""navigationErrorURL":"https://example.com/""#),
            "{lost}"
        );
        load();
        assert!(
            written().is_some_and(|fields| fields.contains(r#""isLoading":true"#)
                && fields.contains(r#""hasNavigationError":false"#)),
            "asked again, it loads"
        );
        // SAFETY: `tab` is readable.
        let updated = |changed| unsafe { lilo_tab_page_updated(tab.as_ptr(), changed) };
        updated(stitch_embed::STITCH_CHANGED_TITLE);
        assert!(
            written().is_some_and(|fields| fields.contains(r#""isLoading":true"#)),
            "a title does not answer the ask"
        );
        updated(STITCH_CHANGED_URL);
        assert!(
            written().is_some_and(|fields| fields.contains(r#""isLoading":false"#)),
            "a load within the document does"
        );
        forget();
        assert_eq!(written(), None);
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
