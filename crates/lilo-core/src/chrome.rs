//! Sequenced sidebar updates for mounted chrome pages.
use std::cell::RefCell;
use std::collections::HashMap;
#[cfg(not(test))]
use stitch_sdk::app::UiPageHandle;
#[cfg(test)]
use stitch_sdk::app::splice_state_seq;

#[cfg(not(test))]
const RECEIVE: &str = "__lilo.receive";

#[derive(Default)]
struct Window {
    page: u64,
    seq: u64,
    scratch: String,
}
thread_local! { static WINDOWS: RefCell<HashMap<u64, Window>> = RefCell::default(); }

pub fn attach(window: u64, page: u64) {
    WINDOWS.with_borrow_mut(|windows| {
        if page == 0 {
            windows.remove(&window);
        } else {
            windows.insert(
                window,
                Window {
                    page,
                    ..Window::default()
                },
            );
        }
    });
}
pub fn post(window: u64, event: &[u8]) {
    let Ok(json) = std::str::from_utf8(event) else {
        return;
    };
    WINDOWS.with_borrow_mut(|windows| {
        let Some(window) = windows.get_mut(&window) else {
            return;
        };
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
