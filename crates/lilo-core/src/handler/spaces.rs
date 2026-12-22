mod removal;
mod split;
mod transfer;
use std::io;

use lilo_store::app::IndexedSpace;
use lilo_store::tabs::{Field, Id, Insert, Section, SpaceProps, Tab, Tabs};
use stitch_sdk::json::Value;

use super::app::{new_props, rows, update_props};
use super::tabs::{format_id, parse_id, space_fields, write_id};
use super::{Core, PoisonError, number, sidebar, text, ui};
use crate::chrome;

/// What a window opens on.
#[derive(Clone, Copy, Debug)]
pub enum Opening {
    /// The last space shown, as it was left.
    Last,
    /// A space, as the window of that number left it.
    Space(Id),
    /// A new blank tab of a space.
    Blank(Id),
    /// A space and one of its tabs.
    Tab(Id, Id),
}

fn public(tabs: &Tabs, id: Id) -> bool {
    tabs.space(id).is_some_and(|s| !s.props.private)
}

pub(super) fn editable(tabs: &Tabs, window: u64, id: Id) -> Option<(Id, &SpaceProps)> {
    let current = tabs.shown_space(window)?;
    let props = &tabs.space(id)?.props;
    (!props.private && public(tabs, current)).then_some((current, props))
}

fn select(tabs: &Tabs, preferred: Option<Id>, except: Option<Id>) -> Option<Id> {
    if preferred != except && preferred.is_some_and(|id| public(tabs, id)) {
        return preferred;
    }
    tabs.spaces()
        .filter(|(id, s)| Some(*id) != except && !s.props.private)
        .min_by_key(|(id, s)| (s.props.sort_order, *id))
        .map(|(id, _)| id)
}

impl Core {
    /// Opens `window` and returns the chrome's first state.
    pub fn open_window(&self, window: u64, opening: Opening) -> io::Result<String> {
        let wanted = match opening {
            Opening::Last => None,
            Opening::Space(space) | Opening::Blank(space) | Opening::Tab(space, _) => Some(space),
        };
        let saved = self.last_space();
        let active = self.edit_tabs(|tabs, now| {
            self.sync_spaces(tabs);
            let wanted = wanted.filter(|&id| tabs.space(id).is_some());
            let id = wanted
                .or_else(|| select(tabs, saved, None))
                .unwrap_or_else(|| {
                    let occupied = tabs.space(1).is_some() || tabs.node(1).is_some();
                    let id = if occupied { tabs.fresh_id() } else { 1 };
                    let mut props = new_props(&Value::Null, now);
                    props.name = "Lilo".into();
                    tabs.put_space_props(id, props);
                    id
                });
            tabs.show(window, Some(id));
            let fresh = tabs
                .space(id)
                .is_some_and(|s| self.home.starts_fresh(&s.props));
            match opening {
                Opening::Blank(_) => {
                    split::create(tabs, id, "", Some(window), now)?;
                }
                Opening::Tab(_, tab) => {
                    if tabs.node(tab).is_some_and(|node| node.space == id) {
                        tabs.activate(window, id, tab, now)?;
                    }
                }
                Opening::Last | Opening::Space(_) if fresh => tabs.deactivate(window, id, now),
                Opening::Last | Opening::Space(_) => {}
            }
            self.sync_spaces(tabs);
            Ok(id)
        })?;
        if wanted.is_none() && saved != Some(active) {
            self.remember_space(active);
        }
        self.initial_state(window, active)
    }

    /// `window` closed. The recently closed keep what it showed when `recent`.
    pub fn close_window(&self, window: u64, recent: bool) -> io::Result<()> {
        self.favicons
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .forget(window);
        self.edit_tabs(|tabs, now| {
            tabs.close_window(window, recent, now);
            Ok(())
        })
    }

    /// Sends `event` to each window on this profile's regular spaces, or on the private space `private`.
    pub fn tell(&self, private: Option<Id>, event: &[u8]) {
        let windows: Vec<u64> = self.with_tabs(|tabs| {
            let concerned = |space| {
                tabs.space(space)
                    .is_some_and(|s| s.props.private.then_some(space) == private)
            };
            let shown = tabs.shown().filter(|&(_, space)| concerned(space));
            shown.map(|(window, _)| window).collect()
        });
        for window in windows {
            chrome::send(window, event);
        }
    }

    /// Tells the window `tab` is selected in how many requests of its page the filter lists blocked.
    pub(crate) fn tell_blocked(&self, tab: Id, count: u32) {
        let Some(window) = chrome::displaying(tab) else {
            return;
        };
        let active = |tabs: &Tabs| tabs.active(window, tabs.shown_space(window)?);
        if self.with_tabs(active) == Some(tab) {
            chrome::blocked(window, count);
        }
    }

    pub(super) fn initial_state(&self, window: u64, active: Id) -> io::Result<String> {
        self.with_tabs(|tabs| {
            let mut out = ui::initial(&self.settings);
            write_id(&mut out, active);
            out.extend_from_slice(br#","activeProfileId":"#);
            write_id(&mut out, tabs.profile);
            out.extend_from_slice(br#","profiles":"#);
            self.home.write_profiles(&mut out);
            out.extend_from_slice(br#","spaces":"#);
            rows(&mut out, self.home.index().spaces());
            out.push(b',');
            sidebar::initial_state(
                &mut out,
                tabs,
                &mut self.favicons.lock().unwrap_or_else(PoisonError::into_inner),
                &self.runtime.lock().unwrap_or_else(PoisonError::into_inner),
                window,
                active,
            );
            out.push(b'}');
            String::from_utf8(out).map_err(io::Error::other)
        })
    }

    /// Adds a space of this profile and returns the chrome's `spaceCreated`.
    pub(super) fn add_space(&self, tabs: &mut Tabs, id: Id, props: SpaceProps) -> Vec<u8> {
        self.home.index().put_space(IndexedSpace {
            id,
            profile: self.profile,
            props,
        });
        self.sync_spaces(tabs);
        let props = &tabs.space(id).expect("indexed space").props;
        let mut created = br#"{"event":"spaceCreated","#.to_vec();
        space_fields(&mut created, id, Some(tabs.profile), props);
        created.push(b'}');
        created
    }

    pub fn change_space(
        &self,
        window: u64,
        action: &str,
        payload: &Value<'_>,
        private: Option<Id>,
    ) -> io::Result<bool> {
        if action == "createSpace"
            && payload.get("isPrivate").is_some_and(Value::truthy) != private.is_some()
        {
            return Ok(false);
        }
        let transition = text(payload, "transitionId");
        let mut created = Vec::new();
        let selection = self.edit_tabs(|tabs, now| {
            self.sync_spaces(tabs);
            let id = match action {
                "createSpace" => {
                    let id = private.unwrap_or_else(|| tabs.fresh_id());
                    created = self.add_space(tabs, id, new_props(payload, now));
                    id
                }
                "switchSpace" => match text(payload, "id").and_then(parse_id) {
                    Some(id)
                        if public(tabs, id) || private == Some(id) && tabs.space(id).is_some() =>
                    {
                        id
                    }
                    _ => return Ok(None),
                },
                _ => return Ok(None),
            };
            let current = tabs.shown_space(window);
            let changed = current != Some(id);
            if changed {
                tabs.show(window, Some(id));
            }
            Ok(Some((id, changed)))
        })?;
        let Some((id, changed)) = selection else {
            return Ok(false);
        };
        if changed && private.is_none() {
            self.remember_space(id);
        } else if !changed && transition.is_none() {
            return Ok(false);
        }
        if !created.is_empty() {
            chrome::broadcast(&created);
        }
        self.post_space(window, id, transition);
        Ok(changed)
    }

    /// The window shows a space of another profile now.
    pub fn leave_window(&self, window: u64) -> io::Result<()> {
        self.edit_tabs(|tabs, _| {
            tabs.show(window, None);
            Ok(())
        })
    }

    /// The space list belongs to every profile, so an edit goes to the index and the profile copies it. A window on a
    /// private space edits no regular one.
    pub(super) fn edit_space(
        &self,
        tabs: &mut Tabs,
        window: Option<u64>,
        action: &str,
        payload: &Value<'_>,
        out: &mut Vec<u8>,
        now: i64,
    ) {
        let Some(current) = window.and_then(|w| tabs.shown_space(w)) else {
            return;
        };
        let Some(id) = text(payload, "id").and_then(parse_id) else {
            return;
        };
        let mut app = self.home.index();
        if action == "moveSpace" {
            let to = number(payload.get("toIndex")).and_then(|n| usize::try_from(n).ok());
            if to.is_some_and(|to| app.move_space(id, to)) {
                out.extend_from_slice(br#"{"event":"spacesReordered","spaces":"#);
                rows(out, app.spaces());
                out.push(b'}');
            }
        } else if public(tabs, current)
            && let Some(known) = app.space(id).filter(|s| !s.props.private)
        {
            let mut space = known.clone();
            update_props(&mut space.props, payload);
            if space != *known {
                space.props.modified_at = now;
                out.extend_from_slice(br#"{"event":"spaceUpdated","#);
                space_fields(out, id, Some(space.profile), &space.props);
                out.push(b'}');
                app.put_space(space);
            }
        }
        drop(app);
        self.sync_spaces(tabs);
    }

    /// Sends `window` the whole of a space, which is a switch to it when the window shows it.
    pub fn post_space(&self, window: u64, id: Id, transition: Option<&str>) {
        let mut out = Vec::new();
        self.with_tabs(|tabs| {
            sidebar::state(
                &mut out,
                tabs,
                &mut self.favicons.lock().unwrap_or_else(PoisonError::into_inner),
                &self.runtime.lock().unwrap_or_else(PoisonError::into_inner),
                window,
                id,
                transition,
            );
        });
        chrome::post(window, &out);
    }

    pub fn tab_space(&self, window: u64, id: Id) -> Option<Id> {
        self.with_tabs(|tabs| {
            let node = tabs.node(id)?;
            node.tab()?;
            tabs.shown_space(window).filter(|s| *s == node.space)
        })
    }

    pub fn new_tab(&self, window: u64, url: &str, background: bool) -> io::Result<Id> {
        self.edit_tabs(|tabs, now| {
            let space = tabs
                .shown_space(window)
                .ok_or_else(|| io::Error::other("missing space"))?;
            split::create(tabs, space, url, (!background).then_some(window), now)
        })
    }

    /// Adds a tab a page opened after the first of `beside` still in the list, the page's own tab last. A saved tab
    /// keeps its neighbors: the new one goes last.
    pub fn new_tab_beside(&self, beside: [Option<Id>; 2], url: &str) -> io::Result<Id> {
        self.edit_tabs(|tabs, now| {
            let place = |id: Id| {
                let node = tabs.node(id)?;
                Some((node.space, node.section, node.parent))
            };
            let own = beside[1].and_then(place);
            let (space, ..) = own.ok_or_else(|| io::Error::other("missing tab"))?;
            let after = beside.into_iter().flatten().find(|&id| place(id) == own);
            let id = split::create(tabs, space, url, None, now)?;
            if let Some((_, Section::Unpinned, parent)) = own {
                let insert = Insert::Anchored {
                    fallback: usize::MAX,
                    before: None,
                    after,
                };
                tabs.move_item(id, parent, Section::Unpinned, insert, now)?;
            }
            Ok(id)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stitch_sdk::json;

    #[test]
    fn the_tabs_a_page_opens_follow_it_in_order() {
        let dir = std::env::temp_dir().join(format!("lilo-beside-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let core = Core::open(&dir, |_| {}).unwrap();
        core.open_window(7, Opening::Last).unwrap();
        let url = "https://example.com/";
        let opener = core.new_tab(7, url, false).unwrap();
        let next = core.new_tab(7, url, false).unwrap();
        let one = core.new_tab_beside([None, Some(opener)], url).unwrap();
        let two = core.new_tab_beside([Some(one), Some(opener)], url).unwrap();
        // The last one opened is gone.
        let three = core.new_tab_beside([Some(99), Some(opener)], url).unwrap();
        core.with_tabs(|tabs| {
            let space = tabs.shown_space(7).unwrap();
            let listed = tabs.children(space, None, Section::Unpinned);
            let at = |id| listed.iter().position(|&tab| tab == id).unwrap();
            let order = [opener, three, one, two].map(at);
            assert_eq!(order, [0, 1, 2, 3].map(|n| order[0] + n), "{listed:?}");
            assert_eq!(tabs.active(7, space), Some(next));
        });
        assert!(core.new_tab_beside([None, Some(99)], url).is_err());
        drop(core);
        lilo_store::drain();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_regular_spaces_share_the_window_and_its_transition_ack() {
        let dir = std::env::temp_dir().join(format!("lilo-space-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let core = Core::open(&dir, |_| {}).unwrap();
        let private = json::parse(br#"{"isPrivate":true,"name":"Private"}"#).unwrap();
        core.edit_tabs(|tabs, now| {
            tabs.put_space_props(2, new_props(&private, now));
            Ok(())
        })
        .unwrap();
        core.remember_space(2);
        let boot = core.open_window(7, Opening::Last).unwrap();
        assert!(!boot.contains(r#""name":"Private""#));
        assert_eq!(core.with_tabs(|tabs| tabs.shown_space(7)), Some(1));
        chrome::attach(7, stitch_sdk::app::UiPageHandle::from_raw(7));
        let change = |action, data: &str| {
            core.change_space(7, action, &json::parse(data).unwrap(), None)
                .unwrap()
        };
        assert!(!core.change_space(7, "createSpace", &private, None).unwrap());
        assert!(!change(
            "switchSpace",
            &format!(r#"{{"id":"{}"}}"#, format_id(2))
        ));
        assert!(chrome::take_posted().is_empty());
        assert!(change(
            "createSpace",
            r#"{"name":"Travel","material":"glass"}"#
        ));
        let events = chrome::take_posted();
        assert_eq!(events.len(), 2);
        assert!(events[0].1.contains("spaceCreated"));
        assert!(events[1].1.contains("browserStateChanged"));
        let boot = core.open_window(7, Opening::Last).unwrap();
        let state = json::parse(&boot).unwrap();
        let spaces = state.get("spaces").unwrap().as_array().unwrap();
        assert_eq!(spaces.len(), 2);
        assert_eq!(text(&spaces[1], "material"), Some("glass"));
        assert_eq!(text(&spaces[1], "id"), text(&state, "activeSpaceId"));
        assert_eq!(
            text(&spaces[1], "profileId"),
            text(&state, "activeProfileId")
        );
        let switch = format!(r#"{{"id":"{}","transitionId":"swipe"}}"#, format_id(1));
        assert!(change("switchSpace", &switch));
        assert!(!change("switchSpace", &switch));
        let events = chrome::take_posted();
        assert_eq!(events.len(), 2);
        for (_, event) in events {
            assert_eq!(
                text(&json::parse(&event).unwrap(), "transitionId"),
                Some("swipe")
            );
        }
        chrome::detach(7);
        drop(core);
        lilo_store::drain();
        std::fs::remove_dir_all(dir).unwrap();
    }
}
