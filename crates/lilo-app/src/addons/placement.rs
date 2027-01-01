//! Where the loaded tabs are, for `chrome.tabs`. A space is a window to extensions. The muted flag is also how the
//! app silences a page.
use super::{Id, Profile, calls::group_of};
use crate::{page, windows::App};
use lilo_core::extensions::{
    self, PlacedTab, TAB_ACTIVE, TAB_AUDIBLE, TAB_FOCUSED_WINDOW, TAB_HIGHLIGHTED, TAB_INCOGNITO,
    TAB_MUTED, TAB_PINNED,
};
use lilo_store::tabs::Section;
use stitch_sdk::{ExtensionTab, ExtensionTabFlags, ViewHandle};

/// Whether a pinned or bookmarked tab keeps its site, on unless set to `false`.
const PEEKS: &str = "peekPinnedTabLinks";

pub(super) struct Place {
    pub space: Id,
    pub index: i32,
}

pub(super) struct Loaded {
    pub id: Id,
    pub place: Place,
    view: ViewHandle,
    placed: PlacedTab,
    /// Whether its links to another site open over it.
    links_out: bool,
}

impl Loaded {
    /// What extensions call the tab.
    pub fn number(&self) -> Option<i32> {
        let state = self.view.state().ok()?;
        i32::try_from(state.extension_tab_id()?).ok()
    }

    /// Tells the page's own view where its links go. Its state is sent whole, with its place among the tabs.
    fn keep_site(&self) -> stitch_sdk::Result<()> {
        let (placed, on) = (self.placed, |flag| self.placed.flags & flag != 0);
        page::tell(self.id, |state| {
            state.requests.links_out = self.links_out;
            state.tab = Some(ExtensionTab {
                window: placed.window,
                index: placed.index,
                opener: placed.opener,
                group: placed.group,
                split_view: placed.split_view,
                flags: ExtensionTabFlags {
                    active: on(TAB_ACTIVE),
                    highlighted: on(TAB_HIGHLIGHTED),
                    pinned: on(TAB_PINNED),
                    audible: on(TAB_AUDIBLE),
                    muted: on(TAB_MUTED),
                    incognito: on(TAB_INCOGNITO),
                    focused_window: on(TAB_FOCUSED_WINDOW),
                    ..ExtensionTabFlags::default()
                },
            });
        })
    }
}

/// The low bits of an id as a positive number, the same as long as the id lives.
pub(super) fn short(id: Id) -> i32 {
    i32::try_from(id & 0x3fff_ffff).unwrap_or_default() + 1
}

pub(super) fn window_id(space: Id) -> i32 {
    short(space)
}

impl App {
    /// The loaded tabs of a profile's regular spaces, or of its private space `private`, in the sidebar's order.
    pub(super) fn loaded_tabs(&self, profile: &Profile, private: Option<Id>) -> Vec<Loaded> {
        let windows = self.window_ids();
        let core = &profile.core;
        let peeks = core.settings.get(PEEKS, |on| on != Some("false"));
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
                let mut index = 0i32;
                tabs.walk(space, |id, node, _| {
                    if !node.open_tab() || tabs.locked(id) {
                        return;
                    }
                    let at = index;
                    index = index.saturating_add(1);
                    let Some(view) = page::view(id) else { return };
                    let (audible, muted) = core.sound(id);
                    let section = node.section;
                    let kept = matches!(section, Section::Pinned | Section::Bookmarked);
                    let flags = [
                        (active == Some(id), TAB_ACTIVE | TAB_HIGHLIGHTED),
                        (section == Section::Pinned, TAB_PINNED),
                        (audible, TAB_AUDIBLE),
                        (muted, TAB_MUTED),
                        (private.is_some(), TAB_INCOGNITO),
                        (front == Some(space), TAB_FOCUSED_WINDOW),
                    ];
                    let flags = flags.iter().filter(|(on, _)| *on);
                    loaded.push(Loaded {
                        id,
                        place: Place { space, index: at },
                        view,
                        links_out: peeks && kept && !self.drives(id),
                        placed: PlacedTab {
                            window: window_id(space),
                            index: at,
                            opener: -1,
                            group: group_of(tabs, id).map_or(-1, short),
                            split_view: tabs.split_of(id).map_or(-1, |(split, ..)| short(split)),
                            flags: flags.fold(0, |all, (_, flag)| all | flag),
                        },
                    });
                });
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
        let tabs = self.loaded_tabs(profile, private);
        for tab in &tabs {
            // A page that is gone has no links.
            let _ = tab.keep_site();
        }
        let places = tabs
            .iter()
            .map(|tab| (tab.view.raw(), tab.placed))
            .collect();
        extensions::place(raw, places, mute_reply);
    }

    /// Tells the engine where every loaded tab is, and whether it is muted. What did not change is not sent.
    pub fn place_tabs(&self) {
        for profile in self.profiles.opened() {
            if let Some(raw) = profile.web_raw() {
                self.place_session(&profile, None, raw, 0);
            }
            for (space, raw) in self.profiles.privates(&profile) {
                self.place_session(&profile, Some(space), raw, 0);
            }
        }
        self.tell_changes();
        for window in self.windows() {
            if window.extension_tab().unwrap_or(-1) != window.addons.tab.get() {
                window.list_addons();
            }
        }
    }
}
