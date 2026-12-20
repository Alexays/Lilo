//! Each tab's Stitch page, whose loading, history and error lilo-core reads from the engine for the chrome: the app keeps
//! no copy. Pages live on the Stitch thread, as does this.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write as _;

use lilo_store::tabs::Id;
use stitch_sdk::{ErrorDomain, PageStateExt as _, ViewHandle, json};

/// What lilo-core holds of a tab's page beside the engine's state.
#[derive(Default)]
struct Entry {
    view: Option<ViewHandle>,
    /// The URL no page could be made for, which the tab shows lost while it has no view.
    lost: String,
}

thread_local! {
    static PAGES: RefCell<HashMap<Id, Entry>> = RefCell::default();
}

pub fn view(tab: Id) -> Option<ViewHandle> {
    PAGES.with_borrow(|pages| pages.get(&tab)?.view)
}

pub fn attach(tab: Id, view: ViewHandle) {
    PAGES.with_borrow_mut(|pages| pages.entry(tab).or_default().view = Some(view));
}

pub fn detach(tab: Id) -> Option<ViewHandle> {
    PAGES.with_borrow_mut(|pages| pages.remove(&tab)?.view)
}

pub fn drain() -> impl Iterator<Item = (Id, ViewHandle)> {
    PAGES
        .with_borrow_mut(std::mem::take)
        .into_iter()
        .filter_map(|(id, entry)| Some((id, entry.view?)))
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
/// for its view, else its loss.
fn with_page(tab: Id, read: impl FnOnce(&Page<'_>)) -> bool {
    PAGES.with_borrow_mut(|pages| {
        let Some(entry) = pages.get(&tab) else {
            return false;
        };
        let Some(state) = entry.view.and_then(|view| view.state().ok()) else {
            read(&Page {
                url: &entry.lost,
                error_domain: ErrorDomain::Process,
                ..NONE
            });
            return true;
        };
        let failure = state.failure();
        read(&Page {
            url: state.url(),
            loading: state.loading(),
            progress: if state.loading() {
                state.progress()
            } else {
                0.0
            },
            back: state.history_index() > 0,
            forward: usize::try_from(state.history_index())
                .is_ok_and(|index| index + 1 < state.history_count()),
            error_domain: failure.domain,
            error: failure.message,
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
    pub error_domain: ErrorDomain,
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
    error_domain: ErrorDomain::None,
    error: "",
};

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
    let error = if page.loading || page.error_domain == ErrorDomain::None {
        None
    } else if page.error_domain == ErrorDomain::Process {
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
        error_domain: ErrorDomain::None,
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
            error_domain: ErrorDomain::Net,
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
            error_domain: ErrorDomain::Net,
            error: "https://example.org/a: TimedOut",
            ..LOADED
        });
        assert!(again.contains(r#""hasNavigationError":false"#), "{again}");
    }

    #[test]
    fn an_ended_helper_leaves_its_page_lost() {
        let lost = fields(&Page {
            error_domain: ErrorDomain::Process,
            error: "crashed",
            ..LOADED
        });
        assert!(
            lost.contains(r#""navigationErrorCode":-2000,"navigationErrorDomain":"Stitch","navigationErrorDescription":"crashed","navigationErrorURL":"https://example.com/""#),
            "{lost}"
        );
    }
}
