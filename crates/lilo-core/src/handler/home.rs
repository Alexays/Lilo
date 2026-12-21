//! Lilo's folder as every Lilo lays it out: the settings, state and spaces index at its root, and each profile's
//! stores in `Profiles/<id>`.
use super::{
    Core,
    app::AppCore,
    now_ms,
    tabs::{format_id, ordered, parse_id, write_id},
    text,
};
use lilo_store::{
    app::IndexedSpace,
    tabs::{Id, Tabs},
};
use std::{
    io::{self, Write as _},
    path::Path,
    sync::PoisonError,
};
use stitch_sdk::json::{self, Value};

const COLOR: &str = "#92a8ff";

impl AppCore {
    fn id(&self, key: &str) -> Option<Id> {
        self.state
            .get(key, |id| id.and_then(|id| parse_id(id.trim_matches('"'))))
    }

    /// The profile last used, else any the folder has. An empty folder gets its first one.
    fn profile(&self) -> Id {
        let mut known = Vec::new();
        self.state.each(|key, _| {
            known.extend(key.strip_prefix("profile ").and_then(parse_id));
        });
        let last = self.id("app lastActiveProfileId");
        if let Some(id) = last
            .filter(|id| known.contains(id))
            .or_else(|| known.first().copied())
        {
            return id;
        }
        let now = now_ms();
        let id = format_id(1);
        self.state.set(
            &format!("profile {id}"),
            Some(&format!(
                r#"{{"name":"Default","isDefault":true,"color":"{COLOR}","createdAt":{now},"modifiedAt":{now}}}"#
            )),
        );
        self.state
            .set("app lastActiveProfileId", Some(&format!("\"{id}\"")));
        1
    }

    pub(super) fn write_profile(&self, out: &mut Vec<u8>, id: Id) {
        out.extend_from_slice(b"{\"id\":");
        write_id(out, id);
        self.state
            .get(&format!("profile {}", format_id(id)), |value| {
                let value = value
                    .and_then(|v| json::parse(v).ok())
                    .unwrap_or(Value::Null);
                for (key, fallback) in [("name", "Default"), ("color", COLOR)] {
                    let _ = write!(out, r#","{key}":"#);
                    json::string(out, text(&value, key).unwrap_or(fallback));
                }
                let default = value.get("isDefault").is_none_or(Value::truthy);
                let _ = write!(out, r#","isDefault":{default}}}"#);
            });
    }
}

impl Core {
    /// Opens the last used profile of Lilo's folder `root`.
    pub fn open_home(
        root: &Path,
        changed: impl Fn(&[u8]) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let home = AppCore::open(root)?;
        let profile = home.profile();
        let dir = root.join("Profiles").join(format_id(profile));
        std::fs::create_dir_all(&dir)?;
        Self::open_in(home, profile, &dir, changed)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub const fn profile_id(&self) -> Id {
        self.profile
    }

    pub(super) fn last_space(&self) -> Option<Id> {
        self.home
            .id(&format!("{} lastActiveSpaceId", format_id(self.profile)))
    }

    pub(super) fn remember_space(&self, space: Id) {
        let (profile, space) = (format_id(self.profile), format_id(space));
        for key in ["lastActiveSpaceId", "lastPersistentSpaceId"] {
            self.home
                .state
                .set(&format!("{profile} {key}"), Some(&format!("\"{space}\"")));
        }
    }

    /// The index has the last word on a space it knows: a profile's own copy can be older, or missing.
    pub(super) fn adopt_spaces(&self, tabs: &mut Tabs) {
        let app = self.home.app.lock().unwrap_or_else(PoisonError::into_inner);
        for known in app.spaces().iter().filter(|s| s.profile == self.profile) {
            if tabs.space(known.id).is_none_or(|s| s.props != known.props) {
                tabs.put_space_props(known.id, known.props.clone());
            }
        }
        drop(app);
    }

    /// Brings the folder's index in line with the profile's spaces. The other profiles' keep their places.
    pub(super) fn index_spaces(&self, tabs: &Tabs) {
        let mut app = self.home.app.lock().unwrap_or_else(PoisonError::into_inner);
        let own: Vec<Id> = ordered(tabs, true).into_iter().map(|(_, id)| id).collect();
        let gone: Vec<Id> = app
            .spaces()
            .iter()
            .filter(|s| s.profile == tabs.profile && !own.contains(&s.id))
            .map(|s| s.id)
            .collect();
        for id in gone {
            app.remove_space(id);
        }
        for &id in &own {
            let mut props = tabs.space(id).expect("listed space").props.clone();
            if let Some(known) = app.space(id) {
                props.sort_order = known.props.sort_order;
            }
            app.put_space(IndexedSpace {
                id,
                profile: tabs.profile,
                props,
            });
        }
        let places: Vec<usize> = (0..)
            .zip(app.spaces())
            .filter(|(_, s)| s.profile == tabs.profile)
            .map(|(at, _)| at)
            .collect();
        for (id, at) in own.into_iter().zip(places) {
            app.move_space(id, at);
        }
        drop(app);
    }
}
