//! Each window's chrome page, which lilo-core posts the sidebar's events to itself: one sender numbers them all
//! (`stateSeq`), so the page sees a gap only where one was lost. Pages live on the Stitch thread, as does this.

use std::cell::RefCell;
use std::collections::HashMap;

#[cfg(not(test))]
use stitch_sdk::app::UiPageHandle;
#[cfg(test)]
use stitch_sdk::app::splice_state_seq;

#[cfg(not(test))]
const RECEIVE: &str = "__liloHost.receive";

#[derive(Debug, Default)]
struct Window {
    page: u64,
    seq: u64,
    hidden: bool,
    skipped: bool,
    scratch: String,
}

thread_local! {
    static WINDOWS: RefCell<HashMap<u64, Window>> = RefCell::default();
}

/// Makes the Stitch page `page` the chrome of lilo-core's window `window`, numbering from 1 again; 0 unlinks it.
#[unsafe(no_mangle)]
pub extern "C" fn lilo_chrome_attach(window: u64, page: u64) {
    WINDOWS.with_borrow_mut(|windows| match page {
        0 => drop(windows.remove(&window)),
        _ => drop(windows.insert(
            window,
            Window {
                page,
                ..Window::default()
            },
        )),
    });
}

/// Hides or shows `window`'s chrome; true when shown again after skipping an event: its host sends the whole state.
#[unsafe(no_mangle)]
pub extern "C" fn lilo_chrome_hide(window: u64, hidden: bool) -> bool {
    WINDOWS.with_borrow_mut(|windows| {
        windows.get_mut(&window).is_some_and(|window| {
            window.hidden = hidden;
            !hidden && std::mem::take(&mut window.skipped)
        })
    })
}

/// Posts a sidebar event the host built, the JSON object of `length` bytes at `json`, as `post` does.
///
/// # Safety
/// `json` names `length` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_chrome_post(window: u64, json: *const u8, length: usize) {
    // SAFETY: the caller's contract.
    post(window, unsafe { crate::bytes(json, length) });
}

/// Posts `event`, a JSON object, to `window`'s chrome with the next `stateSeq`, after every call its host posted before;
/// a hidden chrome skips it.
pub fn post(window: u64, event: &[u8]) {
    let Ok(json) = std::str::from_utf8(event) else {
        return;
    };
    WINDOWS.with_borrow_mut(|windows| {
        let Some(window) = windows.get_mut(&window) else {
            return;
        };
        if window.hidden {
            window.skipped = true;
            return;
        }
        window.seq += 1;
        deliver_sequenced(window.page, json, window.seq, &mut window.scratch);
    });
}

/// Sends `event` to `window`'s chrome outside the sidebar's numbering, hidden or not: a hidden page runs it once shown.
pub fn send(window: u64, event: &[u8]) {
    let Ok(json) = std::str::from_utf8(event) else {
        return;
    };
    WINDOWS.with_borrow(|windows| {
        if let Some(window) = windows.get(&window) {
            deliver(window.page, json);
        }
    });
}

#[cfg(not(test))]
fn deliver_sequenced(page: u64, event: &str, seq: u64, scratch: &mut String) {
    // A failed page fails its host's next call too, which loads it again.
    let _ = UiPageHandle::from_raw(page).emit_sequenced(0, RECEIVE, event, seq, scratch);
}

#[cfg(not(test))]
fn deliver(page: u64, event: &str) {
    let _ = UiPageHandle::from_raw(page).call_global(0, RECEIVE, event);
}

#[cfg(test)]
thread_local! {
    static POSTED: RefCell<Vec<(u64, String)>> = RefCell::default();
}

#[cfg(test)]
fn deliver_sequenced(page: u64, event: &str, seq: u64, scratch: &mut String) {
    splice_state_seq(event, seq, scratch);
    POSTED.with_borrow_mut(|posted| posted.push((page, scratch.clone())));
}

#[cfg(test)]
fn deliver(page: u64, event: &str) {
    POSTED.with_borrow_mut(|posted| posted.push((page, event.to_owned())));
}

/// The events posted on this thread since the last take, with their page.
#[cfg(test)]
pub fn take_posted() -> Vec<(u64, String)> {
    POSTED.take()
}
