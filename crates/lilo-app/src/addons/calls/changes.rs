//! The events Lilo tells by comparing what extensions see with what they saw, once each action settles, and only for
//! the sessions where one listens.
use super::{App, Caller, Id, Value, extensions, object, string};
use std::{cell::RefCell, collections::BTreeMap};

/// What there is of a kind: its key, and what an event says of it.
type Seen = Vec<(u128, Value<'static>)>;
/// A kind, with the events of one that comes, changes and goes; an empty one is not told, or not here.
type Kind = (&'static str, [&'static str; 3]);

const KINDS: [Kind; 4] = [
    (
        "groups",
        [
            "tabGroups.onCreated",
            "tabGroups.onUpdated",
            "tabGroups.onRemoved",
        ],
    ),
    ("windows", ["windows.onCreated", "", ""]),
    ("closed", ["sessions.onChanged", "", "sessions.onChanged"]),
    ("zoom", ["", "tabs.onZoomChange", ""]),
];

#[derive(Default)]
pub struct State(RefCell<BTreeMap<(u64, &'static str), Seen>>);

impl Caller<'_> {
    fn seen(&self, kind: &str) -> Seen {
        match kind {
            "groups" => {
                let groups = self.listed_groups().into_iter();
                groups.map(|(id, _, group)| (id, group)).collect()
            }
            "windows" => {
                let spaces = self.spaces().into_iter();
                spaces.map(|space| (space, Value::Null)).collect()
            }
            "closed" => {
                let pages = self.closed().into_iter();
                pages.map(|page| (page.entry.into(), Value::Null)).collect()
            }
            _ => {
                let loaded = self.app.loaded_tabs(self.profile, self.private);
                let zoom = |id: Id| Some(Value::Number(self.factor(id).ok()?));
                let tabs = loaded.iter();
                tabs.filter_map(|tab| Some((tab.id, zoom(tab.id)?)))
                    .collect()
            }
        }
    }

    /// The arguments of an event of `kind` about `key`, which was `before` and is `now`.
    fn told(
        &self,
        kind: &str,
        key: Id,
        before: &Value<'static>,
        now: &Value<'static>,
    ) -> Vec<Value<'static>> {
        match kind {
            "groups" => vec![now.clone()],
            "windows" => {
                let mut window = self.describe(key);
                super::super::put(&mut window, "tabs", None);
                vec![window]
            }
            "closed" => Vec::new(),
            _ => {
                let loaded = self.app.loaded_tabs(self.profile, self.private);
                let tab = loaded.iter().find(|tab| tab.id == key);
                let number = tab.and_then(super::super::placement::Loaded::number);
                vec![object(vec![
                    ("tabId", Value::Int(number.unwrap_or(-1))),
                    ("oldZoomFactor", before.clone()),
                    ("newZoomFactor", now.clone()),
                    ("zoomSettings", self.zoom_settings()),
                ])]
            }
        }
    }

    pub(super) fn zoom_settings(&self) -> Value<'static> {
        object(vec![
            ("mode", string("automatic")),
            ("scope", string("per-origin")),
            (
                "defaultZoomFactor",
                Value::Number(self.profile.core.zoom_level(self.private, "")),
            ),
        ])
    }
}

impl App {
    /// Tells what changed since the last look. The first look at a kind tells nothing.
    pub fn tell_changes(&self) {
        let state = &self.addons.held.changes.0;
        if self.addons.held.events.borrow().is_empty() && state.borrow().is_empty() {
            return;
        }
        for (kind, events) in KINDS {
            let mut raws: Vec<u64> = events
                .iter()
                .filter(|event| !event.is_empty())
                .flat_map(|event| self.listeners(event))
                .map(|(raw, _)| raw)
                .collect();
            raws.sort_unstable();
            raws.dedup();
            if !state.borrow().is_empty() {
                state
                    .borrow_mut()
                    .retain(|(raw, known), _| *known != kind || raws.contains(raw));
            }
            for raw in raws {
                self.tell_kind(raw, kind, events);
            }
        }
    }

    fn tell_kind(&self, raw: u64, kind: &'static str, [came, changed, went]: [&str; 3]) {
        let Some((profile, private)) = self.profiles.named(raw) else {
            return;
        };
        let session = Caller {
            app: self,
            profile: &profile,
            private,
            raw,
            id: String::new(),
            origin: String::new(),
            tab: -1,
        };
        let now = session.seen(kind);
        let mut state = self.addons.held.changes.0.borrow_mut();
        let before = match state.get_mut(&(raw, kind)) {
            Some(prev) if *prev == now => return,
            Some(prev) => std::mem::replace(prev, now.clone()),
            None => {
                state.insert((raw, kind), now);
                return;
            }
        };
        drop(state);
        let find = |seen: &Seen, key| {
            let known = seen.iter().find(|(known, _)| *known == key);
            known.map(|(_, value)| value.clone())
        };
        let mut told = Vec::new();
        for (key, value) in &before {
            if find(&now, *key).is_none() {
                told.push((went, *key, value.clone(), value.clone()));
            }
        }
        for (key, value) in &now {
            match find(&before, *key) {
                None => told.push((came, *key, Value::Null, value.clone())),
                Some(before) if before != *value => {
                    told.push((changed, *key, before, value.clone()));
                }
                Some(_) => {}
            }
        }
        told.retain(|(event, ..)| !event.is_empty());
        if kind == "closed" {
            told.truncate(1);
        }
        for (event, key, before, now) in told {
            let args = Value::Array(session.told(kind, key, &before, &now)).to_string();
            extensions::publish_data_event(raw, event, &args, private.is_some());
        }
    }
}
