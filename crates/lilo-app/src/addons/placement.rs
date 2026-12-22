//! Where the loaded tabs are, for `chrome.tabs`. A space is a window to extensions. The muted flag is also how the
//! app silences a page.
use super::{Id, Profile};
use crate::{page, tabs::open_tabs, windows::App};
use lilo_core::extensions::{
    self, PlacedTab, TAB_ACTIVE, TAB_AUDIBLE, TAB_FOCUSED_WINDOW, TAB_HIGHLIGHTED, TAB_INCOGNITO,
    TAB_MUTED, TAB_PINNED,
};
use lilo_store::tabs::Section;
use stitch_sdk::ViewHandle;

pub(super) struct Place {
    pub space: Id,
    pub index: i32,
}

pub(super) struct Loaded {
    pub id: Id,
    pub place: Place,
    view: ViewHandle,
    placed: PlacedTab,
}

impl Loaded {
    /// What extensions call the tab.
    pub fn number(&self) -> Option<i32> {
        let state = self.view.state().ok()?;
        i32::try_from(state.extension_tab_id()?).ok()
    }
}

/// The low bits of an id as a positive number, the same as long as the id lives.
fn short(id: Id) -> i32 {
    i32::try_from(id & 0x3fff_ffff).unwrap_or_default() + 1
}

pub(super) fn window_id(space: Id) -> i32 {
    short(space)
}

impl App {
    /// The loaded tabs of a profile's regular spaces, or of its private space `private`, in the sidebar's order.
    pub(super) fn loaded_tabs(&self, profile: &Profile, private: Option<Id>) -> Vec<Loaded> {
        let windows: Vec<u64> = self.windows().iter().map(|window| window.id).collect();
        let core = &profile.core;
        core.with_tabs(|tabs| {
            let front = windows.last().and_then(|&window| tabs.shown_space(window));
            let mut loaded = Vec::new();
            for (space, known) in tabs.spaces() {
                if known.props.private.then_some(space) != private {
                    continue;
                }
                let mut on = windows.iter().rev().copied();
                let on = on.find(|&window| tabs.shown_space(window) == Some(space));
                let active = tabs.active(on.unwrap_or_default(), space);
                for (index, id) in open_tabs(tabs, space).into_iter().enumerate() {
                    let Some(view) = page::view(id) else { continue };
                    let (audible, muted) = core.sound(id);
                    let pinned = tabs.node(id).map(|node| node.section) == Some(Section::Pinned);
                    let flags = [
                        (active == Some(id), TAB_ACTIVE | TAB_HIGHLIGHTED),
                        (pinned, TAB_PINNED),
                        (audible, TAB_AUDIBLE),
                        (muted, TAB_MUTED),
                        (private.is_some(), TAB_INCOGNITO),
                        (front == Some(space), TAB_FOCUSED_WINDOW),
                    ];
                    let flags = flags.iter().filter(|(on, _)| *on);
                    let index = i32::try_from(index).unwrap_or(i32::MAX);
                    loaded.push(Loaded {
                        id,
                        place: Place { space, index },
                        view,
                        placed: PlacedTab {
                            window: window_id(space),
                            index,
                            opener: -1,
                            group: -1,
                            split_view: tabs.split_of(id).map_or(-1, |(split, ..)| short(split)),
                            flags: flags.fold(0, |all, (_, flag)| all | flag),
                        },
                    });
                }
            }
            loaded
        })
    }

    /// Places the tabs of one session, on behalf of the extension whose call `mute_reply` is, or 0.
    pub(super) fn place_session(
        &self,
        profile: &Profile,
        private: Option<Id>,
        raw: u64,
        mute_reply: u64,
    ) {
        let tabs = self.loaded_tabs(profile, private).into_iter();
        let places = tabs.map(|tab| (tab.view.raw(), tab.placed)).collect();
        extensions::place(raw, places, mute_reply);
    }

    /// Tells the engine where every loaded tab is, and whether it is muted. What did not change is not sent.
    pub fn place_tabs(&self) {
        for profile in self.profiles.opened() {
            self.place_session(&profile, None, profile.web.raw(), 0);
            for (space, raw) in self.profiles.privates(&profile) {
                self.place_session(&profile, Some(space), raw, 0);
            }
        }
        for window in self.windows() {
            if window.extension_tab().unwrap_or(-1) != window.addons.tab.get() {
                window.list_addons();
            }
        }
    }
}
