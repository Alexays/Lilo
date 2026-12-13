//! Each window's chrome page, which lilo-core posts the sidebar's events to itself: one sender numbers them all
//! (`stateSeq`), so the page sees a gap only where one was lost. Pages live on the Stitch thread, as does this.

use std::cell::RefCell;
use std::collections::HashMap;

use stitch_sdk::json;

#[derive(Debug, Default)]
struct Window {
    page: u64,
    seq: u64,
    hidden: bool,
    skipped: bool,
    /// The terminal list the page shows: none on load.
    terminals: Vec<u8>,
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
                terminals: b"[]".to_vec(),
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
    post(window, unsafe { crate::bytes(json, length) }.to_vec());
}

/// Posts `event`, a JSON object, to `window`'s chrome with the next `stateSeq`, after every call its host posted before;
/// a hidden chrome skips it.
pub fn post(window: u64, mut event: Vec<u8>) {
    WINDOWS.with_borrow_mut(|windows| {
        let Some(window) = windows.get_mut(&window) else {
            return;
        };
        if window.hidden {
            window.skipped = true;
            return;
        }
        window.seq += 1;
        event.pop();
        event.extend_from_slice(b",\"stateSeq\":");
        json::integer(&mut event, window.seq);
        event.push(b'}');
        deliver(window.page, &event);
    });
}

/// Sends `event` to `window`'s chrome outside the sidebar's numbering, hidden or not: a hidden page runs it once shown.
pub fn send(window: u64, event: &[u8]) {
    WINDOWS.with_borrow(|windows| {
        if let Some(window) = windows.get(&window) {
            deliver(window.page, event);
        }
    });
}

/// Sends `window`'s chrome `terminals`, its whole terminal list, as `send` does, unless the page shows that list already.
pub fn send_terminals(window: u64, terminals: Vec<u8>) {
    WINDOWS.with_borrow_mut(|windows| {
        if let Some(window) = windows.get_mut(&window)
            && window.terminals != terminals
        {
            let mut event = b"{\"event\":\"terminalActivity\",\"terminals\":".to_vec();
            event.extend_from_slice(&terminals);
            event.push(b'}');
            deliver(window.page, &event);
            window.terminals = terminals;
        }
    });
}

#[cfg(not(test))]
fn deliver(page: u64, event: &[u8]) {
    unsafe extern "C" {
        fn stitch_page_call_global(
            page: u64,
            key: u64,
            function: *const u8,
            length: usize,
            json: *const u8,
            json_length: usize,
        ) -> i32;
    }
    const RECEIVE: &[u8] = b"__liloHost.receive";
    // A failed page fails its host's next call too, which loads it again.
    // SAFETY: both are readable for their lengths, and the page is called on its thread.
    unsafe {
        stitch_page_call_global(
            page,
            0,
            RECEIVE.as_ptr(),
            RECEIVE.len(),
            event.as_ptr(),
            event.len(),
        )
    };
}

#[cfg(test)]
thread_local! {
    static POSTED: RefCell<Vec<(u64, String)>> = RefCell::default();
}

#[cfg(test)]
fn deliver(page: u64, event: &[u8]) {
    POSTED
        .with_borrow_mut(|posted| posted.push((page, String::from_utf8(event.to_vec()).unwrap())));
}

/// The events posted on this thread since the last take, with their page.
#[cfg(test)]
pub fn take_posted() -> Vec<(u64, String)> {
    POSTED.take()
}
