//! Hosted tab pages and the navigation fields shown by the chrome.
mod navigation;
use navigation::{Navigation, failure};
mod hosted;
pub use hosted::{Asked, Hosted, Owner, Place, on_address, on_close, on_open};
mod registry;
use lilo_store::tabs::Id;
pub(crate) use registry::{Live, drain, hidden, left, live, views};
pub use registry::{any, attach, clear, detach, load, number, tell, view};
use std::io::Write as _;
use stitch_sdk::{ErrorDomain, json};

pub fn web_url(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://") || url == "about:blank"
}

/// What a tab shows and opens again: pages of the web and local files.
pub fn opens(url: &str) -> bool {
    web_url(url) || url.starts_with("file://")
}

/// Snapshot the handle before entering Stitch so no registry borrow spans an engine call.
pub(crate) fn write_runtime(out: &mut Vec<u8>, tab: Id, url: &str) {
    let Some(view) = view(tab) else { return };
    let page = match view.state() {
        Ok(state) => Navigation::from(&state),
        Err(_) => Navigation {
            error: failure(ErrorDomain::Process, "", url),
            ..Navigation::default()
        },
    };
    page.write(out, None);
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

fn write_error(out: &mut Vec<u8>, error: Option<(i32, &str, &str)>) {
    let _ = write!(
        out,
        r#","hasNavigationError":{},"navigationErrorCode":{}"#,
        error.is_some(),
        error.map_or(0, |(code, _, _)| code)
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
        handshake,
        name == "CertRevoked",
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(page: &Navigation) -> String {
        let mut out = b"{\"id\":1".to_vec();
        page.write(&mut out, None);
        out.push(b'}');
        String::from_utf8(out).expect("utf-8")
    }

    const LOADED: Navigation = Navigation {
        loading: false,
        progress: 1.0,
        back: true,
        forward: false,
        error: None,
    };

    #[test]
    fn a_page_tells_its_loading_and_history() {
        let loaded = fields(&LOADED);
        assert!(
            loaded.contains(r#""isLoading":false,"progress":1,"canGoBack":true,"canGoForward":false,"hasNavigationError":false,"navigationErrorCode":0"#),
            "{loaded}"
        );
        let loading = fields(&Navigation {
            loading: true,
            progress: 0.4,
            ..LOADED
        });
        assert!(
            loading.contains(r#""isLoading":true,"progress":0.4"#),
            "{loading}"
        );
    }

    #[test]
    fn a_failed_navigation_reads_as_webkit_error() {
        let failed = fields(&Navigation {
            error: failure(ErrorDomain::Net, "https://example.org/a: CertRevoked", ""),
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
        let again = fields(&Navigation {
            loading: true,
            progress: 0.4,
            ..LOADED
        });
        assert!(again.contains(r#""hasNavigationError":false"#), "{again}");
    }

    #[test]
    fn an_ended_helper_leaves_its_page_lost() {
        let lost = fields(&Navigation {
            error: failure(ErrorDomain::Process, "crashed", "https://example.com/"),
            ..LOADED
        });
        assert!(
            lost.contains(r#""navigationErrorCode":-2000,"navigationErrorDomain":"Stitch","navigationErrorDescription":"crashed","navigationErrorURL":"https://example.com/""#),
            "{lost}"
        );
    }
}
