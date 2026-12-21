//! Lilo's folder as every Lilo lays it out: the settings, state and spaces index at its root, and each profile's
//! stores in `Profiles/<id>`.
use super::{
    Core,
    app::AppCore,
    now_ms, number,
    tabs::{format_id, ordered, parse_id, write_id},
    text,
};
use lilo_store::{
    app::{App, IndexedSpace},
    tabs::{Id, Tabs},
};
use std::{
    io::{self, Write as _},
    path::Path,
    sync::{Arc, MutexGuard, PoisonError},
};
use stitch_sdk::json::{self, Value};

const COLOR: &str = "#92a8ff";

impl AppCore {
    fn id(&self, key: &str) -> Option<Id> {
        self.state
            .get(key, |id| id.and_then(|id| parse_id(id.trim_matches('"'))))
    }

    fn profiles(&self) -> Vec<Id> {
        let mut known = Vec::new();
        self.state.each(|key, _| {
            known.extend(key.strip_prefix("profile ").and_then(parse_id));
        });
        known
    }

    /// The profile to open first: the last used, else the first space's. An empty folder gets one.
    pub fn first_profile(&self) -> Id {
        let known = self.profiles();
        let app = self.index();
        let holds = |id: &Id| app.spaces().iter().any(|s| s.profile == *id);
        let last = self
            .id("app lastActiveProfileId")
            .filter(|id| known.contains(id));
        let first = last
            .filter(holds)
            .or_else(|| app.spaces().first().map(|s| s.profile))
            .or(last)
            .or_else(|| known.first().copied());
        drop(app);
        first.unwrap_or_else(|| {
            self.put_profile(1, "Default", COLOR, true, now_ms());
            1
        })
    }

    pub fn has_profile(&self, id: Id) -> bool {
        self.profiles().contains(&id)
    }

    fn put_profile(&self, id: Id, name: &str, color: &str, default: bool, created: i64) {
        let mut value = b"{\"name\":".to_vec();
        json::string(&mut value, name);
        value.extend_from_slice(b",\"color\":");
        json::string(&mut value, color);
        let _ = write!(
            value,
            r#","isDefault":{default},"createdAt":{created},"modifiedAt":{}}}"#,
            now_ms()
        );
        self.state.set(
            &format!("profile {}", format_id(id)),
            Some(&String::from_utf8_lossy(&value)),
        );
    }

    /// Adds a profile and returns it with the chrome's `profileCreated`.
    pub fn create_profile(&self, name: &str, color: Option<&str>) -> (Id, Vec<u8>) {
        let known = self.profiles();
        let mut id = u128::try_from(now_ms()).unwrap_or_default() << 32;
        while known.contains(&id) {
            id += 1;
        }
        self.put_profile(id, name, color.unwrap_or(COLOR), known.is_empty(), now_ms());
        (id, self.profile_event("profileCreated", id))
    }

    /// `{id, name?, color?}`: the chrome's `profileUpdated`, nothing for a profile the folder does not have.
    pub fn update_profile(&self, payload: &Value<'_>) -> Option<Vec<u8>> {
        let id = text(payload, "id").and_then(parse_id)?;
        let known = self
            .state
            .get(&format!("profile {}", format_id(id)), |value| {
                value.map(str::to_owned)
            })?;
        let known = json::parse(&known).ok()?;
        let field = |key, fallback| {
            text(payload, key)
                .filter(|value| !value.trim().is_empty())
                .or_else(|| text(&known, key))
                .unwrap_or(fallback)
        };
        self.put_profile(
            id,
            field("name", "Default"),
            field("color", COLOR),
            known.get("isDefault").is_none_or(Value::truthy),
            number(known.get("createdAt")).unwrap_or_default(),
        );
        Some(self.profile_event("profileUpdated", id))
    }

    fn profile_event(&self, event: &str, id: Id) -> Vec<u8> {
        let mut out = format!(r#"{{"event":"{event}","#).into_bytes();
        self.profile_fields(&mut out, id);
        out.push(b'}');
        out
    }

    pub(super) fn index(&self) -> MutexGuard<'_, App> {
        self.app.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The profile of a space the folder lists.
    pub fn space_profile(&self, space: Id) -> Option<Id> {
        self.index().space(space).map(|s| s.profile)
    }

    /// The first regular space but `except`, of any profile.
    pub fn other_space(&self, except: Id) -> Option<Id> {
        let app = self.index();
        let other = |s: &&IndexedSpace| s.id != except && !s.props.private;
        app.spaces().iter().find(other).map(|s| s.id)
    }

    pub(super) fn write_profiles(&self, out: &mut Vec<u8>) {
        out.push(b'[');
        for id in self.profiles() {
            if out.last() != Some(&b'[') {
                out.push(b',');
            }
            out.push(b'{');
            self.profile_fields(out, id);
            out.push(b'}');
        }
        out.push(b']');
    }

    fn profile_fields(&self, out: &mut Vec<u8>, id: Id) {
        out.extend_from_slice(b"\"id\":");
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
                let _ = write!(out, r#","isDefault":{default}"#);
            });
    }
}

impl Core {
    /// Opens `profile` of Lilo's folder.
    pub fn open_profile(
        home: &Arc<AppCore>,
        profile: Id,
        changed: impl Fn(&[u8]) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let dir = home.dir.join("Profiles").join(format_id(profile));
        std::fs::create_dir_all(&dir)?;
        Self::open_in(Arc::clone(home), profile, &dir, changed)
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
        self.home
            .state
            .set("app lastActiveProfileId", Some(&format!("\"{profile}\"")));
    }

    /// The index has the last word on a space it knows: a profile's own copy can be older, or missing. It learns those
    /// only the profile has.
    pub(super) fn sync_spaces(&self, tabs: &mut Tabs) {
        let mut app = self.home.index();
        for (_, id) in ordered(tabs, true) {
            if app.space(id).is_none() {
                app.put_space(IndexedSpace {
                    id,
                    profile: self.profile,
                    props: tabs.space(id).expect("listed space").props.clone(),
                });
            }
        }
        for known in app.spaces().iter().filter(|s| s.profile == self.profile) {
            tabs.put_space_props(known.id, known.props.clone());
        }
        drop(app);
    }
}
