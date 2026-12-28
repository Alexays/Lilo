//! Sequenced sidebar updates for mounted chrome pages.
pub mod find;
pub mod permission;
pub mod share;
use lilo_store::tabs::Id;
use std::cell::RefCell;
use std::collections::HashMap;
use stitch_sdk::app::{UiPageHandle, splice_state_seq};

struct Window {
    page: UiPageHandle,
    prompts: Vec<permission::Prompt>,
    search: find::Search,
    seq: u64,
    scratch: String,
    /// The media and calls its cards show.
    media: Vec<u8>,
}
thread_local! {
    static WINDOWS: RefCell<HashMap<u64, Window>> = RefCell::default();
    /// The window each tab on screen is in: one at a time.
    static DISPLAYED: RefCell<HashMap<Id, u64>> = RefCell::default();
}

pub fn attach(window: u64, page: UiPageHandle) {
    let target = Window {
        page,
        prompts: Vec::new(),
        search: find::Search::default(),
        seq: 0,
        scratch: String::new(),
        media: Vec::new(),
    };
    WINDOWS.with_borrow_mut(|windows| windows.insert(window, target));
}

/// Sends what `window` hears to `page`, in place of the page it gives back.
pub fn redirect(window: u64, page: UiPageHandle) -> Option<UiPageHandle> {
    WINDOWS.with_borrow_mut(|windows| {
        let window = windows.get_mut(&window)?;
        Some(std::mem::replace(&mut window.page, page))
    })
}

pub fn detach(window: u64) {
    WINDOWS.with_borrow_mut(|windows| windows.remove(&window));
}

pub(crate) fn attached(window: u64) -> bool {
    WINDOWS.with_borrow(|windows| windows.contains_key(&window))
}

/// Records the tabs `window` has on screen.
pub fn display(window: u64, tabs: impl IntoIterator<Item = Id>) {
    DISPLAYED.with_borrow_mut(|displayed| {
        let before: Vec<Id> = displayed
            .extract_if(|_, shown| *shown == window)
            .map(|(tab, _)| tab)
            .collect();
        displayed.extend(tabs.into_iter().map(|tab| (tab, window)));
        for tab in before {
            if !displayed.contains_key(&tab) {
                crate::page::left(tab);
            }
        }
    });
}

/// The window with `tab` on screen.
pub fn displaying(tab: Id) -> Option<u64> {
    DISPLAYED.with_borrow(|displayed| displayed.get(&tab).copied())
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
        splice_state_seq(json, window.seq, &mut window.scratch);
        deliver(window.page, &window.scratch);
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

/// How many requests of the page `window` selects were blocked.
pub fn blocked(window: u64, count: u32) {
    let event = format!(r#"{{"event":"trackersBlockedChanged","count":{count}}}"#);
    send(window, event.as_bytes());
}

/// Sends each window the `mediaActivity` that `write` gives for it when it differs from its last, or `asking` its own.
pub(crate) fn tell_media(asking: Option<u64>, write: impl Fn(u64, &mut Vec<u8>)) {
    let known: Vec<u64> = WINDOWS.with_borrow(|windows| windows.keys().copied().collect());
    let mut event = Vec::new();
    for id in known {
        event.clear();
        write(id, &mut event);
        let changed = WINDOWS.with_borrow_mut(|windows| {
            let window = windows.get_mut(&id)?;
            let changed = window.media != event;
            if changed {
                window.media.clone_from(&event);
            }
            Some(changed)
        });
        if changed == Some(true) || asking == Some(id) {
            send(id, &event);
        }
    }
}

/// Sends `event` to every window's chrome, as `send` does.
pub fn broadcast(event: &[u8]) {
    let Ok(json) = std::str::from_utf8(event) else {
        return;
    };
    WINDOWS.with_borrow(|windows| {
        for window in windows.values() {
            deliver(window.page, json);
        }
    });
}

#[cfg(not(test))]
fn deliver(page: UiPageHandle, event: &str) {
    let _ = page.call_global(0, "__lilo.receive", event);
}

#[cfg(test)]
thread_local! {
    static POSTED: RefCell<Vec<(u64, String)>> = RefCell::default();
}

#[cfg(test)]
fn deliver(page: UiPageHandle, event: &str) {
    POSTED.with_borrow_mut(|posted| posted.push((page.raw(), event.to_owned())));
}

/// The events posted on this thread since the last take, with their page.
#[cfg(test)]
pub fn take_posted() -> Vec<(u64, String)> {
    POSTED.take()
}

#[test]
fn replacing_a_page_resets_its_sequence_and_detaching_stops_delivery() {
    let patch = || post(1, b"{}");
    attach(1, UiPageHandle::from_raw(10));
    patch();
    send(1, b"{}");
    patch();
    attach(1, UiPageHandle::from_raw(11));
    patch();
    detach(1);
    patch();
    send(1, b"{}");
    let seq = |n| format!(r#"{{"stateSeq":{n}}}"#);
    assert_eq!(
        take_posted(),
        [(10, seq(1)), (10, "{}".into()), (10, seq(2)), (11, seq(1))]
    );
}
