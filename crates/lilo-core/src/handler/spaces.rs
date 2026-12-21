use std::io;

use lilo_store::tabs::{Field, Id, Section, Tab, Tabs};
use stitch_sdk::json::Value;

use super::tabs::{format_id, parse_id, space_fields, write_id};
use super::{Core, PoisonError, app::new_props, sidebar, text, ui};
use crate::chrome;

pub(super) const PROFILE: Id = 1;
const LAST: &str = "lastActiveSpaceId";

fn fresh(tabs: &Tabs) -> Id {
    let mut id = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    while tabs.node(id).is_some() || tabs.space(id).is_some() {
        id += 1;
    }
    id
}

fn public(tabs: &Tabs, id: Id) -> bool {
    tabs.space(id).is_some_and(|s| !s.props.private)
}

impl Core {
    pub fn restore_window(&self, window: u64) -> io::Result<String> {
        let saved = self.settings.get(LAST, |s| s.and_then(parse_id));
        let active = self.edit_tabs(|tabs, now| {
            let existing = saved.filter(|id| public(tabs, *id)).or_else(|| {
                tabs.spaces()
                    .filter(|(_, s)| !s.props.private)
                    .min_by_key(|(id, s)| (s.props.sort_order, *id))
                    .map(|(id, _)| id)
            });
            let id = existing.unwrap_or_else(|| {
                let id = if tabs.space(1).is_none() && tabs.node(1).is_none() {
                    1
                } else {
                    fresh(tabs)
                };
                let mut props = new_props(&Value::Null, now);
                props.name = "Lilo".into();
                tabs.put_space_props(id, props);
                id
            });
            tabs.show(window, Some(id));
            Ok(id)
        })?;
        self.initial_state(window, active)
    }

    pub(super) fn initial_state(&self, window: u64, active: Id) -> io::Result<String> {
        self.with_tabs(|tabs| {
            let mut out = ui::initial(&self.settings);
            write_id(&mut out, active);
            out.extend_from_slice(br#","activeProfileId":"#);
            write_id(&mut out, PROFILE);
            out.extend_from_slice(br#","profiles":[{"id":"#);
            write_id(&mut out, PROFILE);
            out.extend_from_slice(
                br##","name":"Lilo","color":"#5865f2","isDefault":true}],"spaces":["##,
            );
            let mut spaces: Vec<_> = tabs.spaces().filter(|(_, s)| !s.props.private).collect();
            spaces.sort_unstable_by_key(|(id, s)| (s.props.sort_order, *id));
            for (at, (id, s)) in spaces.into_iter().enumerate() {
                if at != 0 {
                    out.push(b',');
                }
                out.push(b'{');
                space_fields(&mut out, id, Some(PROFILE), &s.props);
                out.push(b'}');
            }
            out.extend_from_slice(b"],");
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

    pub fn change_space(&self, window: u64, action: &str, payload: &Value<'_>) -> io::Result<bool> {
        if payload.get("isPrivate").is_some_and(Value::truthy)
            || text(payload, "newProfileName").is_some_and(|v| !v.is_empty())
            || text(payload, "profileId")
                .is_some_and(|v| !v.is_empty() && parse_id(v) != Some(PROFILE))
        {
            return Ok(false);
        }
        let transition = text(payload, "transitionId");
        let mut created = Vec::new();
        let selection = self.edit_tabs(|tabs, now| {
            let id = match action {
                "createSpace" => {
                    let id = fresh(tabs);
                    let mut props = new_props(payload, now);
                    props.sort_order = tabs
                        .spaces()
                        .map(|(_, s)| s.props.sort_order)
                        .max()
                        .unwrap_or_default()
                        .saturating_add(1);
                    created.extend_from_slice(br#"{"event":"spaceCreated","#);
                    space_fields(&mut created, id, Some(PROFILE), &props);
                    created.push(b'}');
                    tabs.put_space_props(id, props);
                    id
                }
                "switchSpace" => {
                    let Some(id) = text(payload, "id")
                        .and_then(parse_id)
                        .filter(|id| public(tabs, *id))
                    else {
                        return Ok(None);
                    };
                    id
                }
                _ => return Ok(None),
            };
            let changed = tabs.shown_space(window) != Some(id);
            if changed {
                let previous = tabs
                    .shown_space(window)
                    .and_then(|s| tabs.active(window, s));
                crate::page::refresh(tabs, previous)?;
                tabs.show(window, Some(id));
            }
            Ok(Some((id, changed)))
        })?;
        let Some((id, changed)) = selection else {
            return Ok(false);
        };
        if changed {
            self.settings.set(LAST, Some(&format_id(id)));
        } else if transition.is_none() {
            return Ok(false);
        }
        if !created.is_empty() {
            chrome::send(window, &created);
        }
        self.post_space(window, id, transition);
        Ok(changed)
    }

    pub(super) fn post_space(&self, window: u64, id: Id, transition: Option<&str>) {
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
            let mut tab = Tab::default();
            tab.set(Field::Url, Some(url));
            let id = fresh(tabs);
            let select = (!background).then_some(window);
            crate::page::refresh(tabs, select.and_then(|w| tabs.active(w, space)))?;
            tabs.create_tab(space, id, tab, Section::Unpinned, select, now)?;
            Ok(id)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stitch_sdk::json;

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
        core.settings.set(LAST, Some(&format_id(2)));
        let boot = core.restore_window(7).unwrap();
        assert!(!boot.contains(r#""name":"Private""#));
        assert_eq!(core.with_tabs(|tabs| tabs.shown_space(7)), Some(1));
        chrome::attach(7, stitch_sdk::app::UiPageHandle::from_raw(7));
        let change = |action, data: &str| {
            core.change_space(7, action, &json::parse(data).unwrap())
                .unwrap()
        };
        assert!(!core.change_space(7, "createSpace", &private).unwrap());
        assert!(!change("createSpace", r#"{"newProfileName":"Other"}"#));
        assert!(!change("createSpace", r#"{"profileId":"unknown"}"#));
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
        let boot = core.restore_window(7).unwrap();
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
