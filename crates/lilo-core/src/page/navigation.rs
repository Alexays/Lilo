#[cfg(test)]
mod tests;

use super::{code, write_error};
use std::io::Write as _;
use stitch_sdk::{ErrorDomain, PageState, PageStateExt as _};

type Failure = (i32, String, String);

pub(super) fn failure(domain: ErrorDomain, message: &str, url: &str) -> Option<Box<Failure>> {
    let (number, name, url) = match domain {
        ErrorDomain::None => return None,
        ErrorDomain::Process => (-2000, message, url),
        _ => {
            let (url, name) = message.rsplit_once(": ")?;
            (code(name), name, url)
        }
    };
    Some(Box::new((number, name.to_owned(), url.to_owned())))
}

// Keep only chrome-visible values. A PageState would retain the entire engine mirror.
#[derive(PartialEq)]
pub(super) struct Navigation {
    pub(super) loading: bool,
    pub(super) progress: f32,
    pub(super) back: bool,
    pub(super) forward: bool,
    pub(super) error: Option<Box<Failure>>,
}

impl Default for Navigation {
    fn default() -> Self {
        Self {
            loading: false,
            progress: 1.0,
            back: false,
            forward: false,
            error: None,
        }
    }
}

impl From<&PageState> for Navigation {
    fn from(state: &PageState) -> Self {
        let loading = state.loading();
        let error = if loading {
            None
        } else {
            let reported = state.failure();
            failure(reported.domain, reported.message, state.url())
        };
        Self {
            loading,
            progress: if loading { state.progress() } else { 1.0 },
            back: state.history_index() > 0,
            forward: usize::try_from(state.history_index())
                .is_ok_and(|i| i + 1 < state.history_count()),
            error,
        }
    }
}

impl Navigation {
    pub(super) fn write(&self, out: &mut Vec<u8>, previous: Option<&Self>) {
        if previous.is_none() {
            out.extend_from_slice(br#","isOnStitch":true"#);
        }
        if previous.is_none_or(|old| old.loading != self.loading) {
            let _ = write!(out, r#","isLoading":{}"#, self.loading);
        }
        if previous.is_none_or(|old| old.progress.to_bits() != self.progress.to_bits()) {
            let _ = write!(out, r#","progress":{}"#, self.progress);
        }
        if previous.is_none_or(|old| old.back != self.back) {
            let _ = write!(out, r#","canGoBack":{}"#, self.back);
        }
        if previous.is_none_or(|old| old.forward != self.forward) {
            let _ = write!(out, r#","canGoForward":{}"#, self.forward);
        }
        if previous.is_none_or(|old| old.error != self.error) {
            write_error(
                out,
                self.error
                    .as_deref()
                    .map(|(n, name, url)| (*n, name.as_str(), url.as_str())),
            );
        }
    }
}
