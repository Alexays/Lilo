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
    tabs::{Id, Space, Tabs},
};
use std::{
    io::{self, Write as _},
    path::Path,
    sync::{Arc, MutexGuard, PoisonError},
};
use stitch_sdk::json::{self, Value};

const COLOR: &str = "#92a8ff";
/// A deleted profile's folder takes this name first, so that one half erased is never opened.
const DOOMED: &str = ".deleted-";

impl AppCore {
    fn id(&self, key: &str) -> Option<Id> {
        self.state
            .get(key, |id| id.and_then(|id| parse_id(id.trim_matches('"'))))
    }

    pub(super) fn profiles(&self) -> Vec<Id> {
        let mut known = Vec::new();
        self.state.each(|key, _| {
            known.extend(key.strip_prefix("profile ").and_then(parse_id));
        });
        known
    }

    pub fn profile_dir(&self, id: Id) -> std::path::PathBuf {
        self.dir.join("Profiles").join(format_id(id))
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

    pub fn profile_name(&self, id: Id) -> String {
        self.state
            .get(&format!("profile {}", format_id(id)), |value| {
                let value = value.and_then(|value| json::parse(value).ok());
                let name = value.as_ref().and_then(|value| text(value, "name"));
                name.unwrap_or("Default").to_owned()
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
        self.edit_profile(text(payload, "id").and_then(parse_id)?, payload, false)
    }

    fn edit_profile(&self, id: Id, payload: &Value<'_>, promote: bool) -> Option<Vec<u8>> {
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
            promote || known.get("isDefault").is_none_or(Value::truthy),
            number(known.get("createdAt")).unwrap_or_default(),
        );
        Some(self.profile_event("profileUpdated", id))
    }

    fn is_default(&self, id: Id) -> bool {
        self.state
            .get(&format!("profile {}", format_id(id)), |value| {
                let value = value.and_then(|v| json::parse(v).ok());
                value.is_some_and(|v| v.get("isDefault").is_none_or(Value::truthy))
            })
    }

    pub fn profile_spaces(&self, id: Id) -> Vec<Id> {
        let mut own = Vec::new();
        for space in self.index().spaces() {
            if space.profile == id {
                own.push(space.id);
            }
        }
        own
    }

    /// Whether `id` may go: its spaces and its default role need another profile to take them.
    pub fn removable(&self, id: Id, heir: Option<Id>) -> bool {
        let known = self.profiles();
        known.contains(&id)
            && known.len() > 1
            && match heir {
                Some(heir) => heir != id && known.contains(&heir),
                None => !self.is_default(id) && self.profile_spaces(id).is_empty(),
            }
    }

    /// Forgets a closed profile without spaces and erases its folder. Returns what the chrome has to hear.
    pub fn delete_profile(&self, id: Id, heir: Option<Id>) -> io::Result<Vec<Vec<u8>>> {
        if !self.removable(id, heir) || !self.profile_spaces(id).is_empty() {
            return Err(io::Error::other("the profile is in use"));
        }
        let key = format_id(id);
        let mut events = Vec::new();
        if self.is_default(id)
            && let Some(heir) = heir
        {
            events.extend(self.edit_profile(heir, &Value::Null, true));
        }
        let mut own = vec![format!("profile {key}")];
        self.state.each(|name, _| {
            if name
                .strip_prefix(&key)
                .is_some_and(|rest| rest.starts_with(' '))
            {
                own.push(name.to_owned());
            }
        });
        for name in own {
            self.state.set(&name, None);
        }
        events.push(format!(r#"{{"event":"profileDeleted","id":"{key}"}}"#).into_bytes());
        lilo_store::drain();
        let folders = self.dir.join("Profiles");
        let doomed = folders.join(format!("{DOOMED}{key}"));
        match std::fs::rename(folders.join(&key), doomed) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => self.sweep(),
        }
        Ok(events)
    }

    /// Erases the folders of deleted profiles, those of a run cut short too, off the calling thread.
    pub fn sweep(&self) {
        let Ok(entries) = std::fs::read_dir(self.dir.join("Profiles")) else {
            return;
        };
        let doomed: Vec<_> = entries
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(DOOMED))
            .collect();
        if !doomed.is_empty() {
            std::thread::spawn(move || {
                for entry in doomed {
                    let _ = std::fs::remove_dir_all(entry.path());
                }
            });
        }
    }

    fn profile_event(&self, event: &str, id: Id) -> Vec<u8> {
        let mut out = format!(r#"{{"event":"{event}","#).into_bytes();
        self.profile_fields(&mut out, id);
        out.push(b'}');
        out
    }

    /// The windows that reopen and every profile's spaces.
    pub fn index(&self) -> MutexGuard<'_, App> {
        self.app.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The profile of a space the folder lists.
    pub fn space_profile(&self, space: Id) -> Option<Id> {
        self.index().space(space).map(|s| s.profile)
    }

    /// The first space of the user's but `except`, of any profile: neither a private one nor the agents'.
    pub fn other_space(&self, except: Id) -> Option<Id> {
        let agents = self.agents_spaces();
        let app = self.index();
        let other =
            |s: &&IndexedSpace| s.id != except && !s.props.private && !agents.contains(&s.id);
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
    /// Opens `profile` of Lilo's folder, with what a Lilo from before these stores kept of it.
    pub fn open_profile(
        home: &Arc<AppCore>,
        profile: Id,
        changed: impl Fn(&[u8]) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let dir = home.profile_dir(profile);
        std::fs::create_dir_all(&dir)?;
        let core = Self::open_in(Arc::clone(home), profile, &dir, changed)?;
        core.take_over()?;
        let homes = core.edit_tabs(|tabs, _| {
            let fresh = |(id, space): (Id, &Space)| home.starts_fresh(&space.props).then_some(id);
            let fresh: Vec<Id> = tabs.spaces().filter_map(fresh).collect();
            let mut homes = Vec::with_capacity(fresh.len());
            for id in fresh {
                homes.push((id, tabs.restore_homes(id)));
            }
            Ok(homes)
        })?;
        for (space, tabs) in homes {
            for tab in tabs {
                core.forget_history(space, tab)?;
            }
        }
        Ok(core)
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
