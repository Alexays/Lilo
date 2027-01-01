//! The extensions of a profile: the records the folder keeps of them, and the rows the interface shows.
//! Which of them run, and under which engine id, is `lilo_core::extensions`' to know.
mod calls;
mod commands;
mod manifest;
mod menus;
mod omnibox;
mod placement;
mod store;
#[cfg(test)]
mod tests;
mod updates;
use super::{Browser, Host, Id, Result, profiles::Profile, profiles::Profiles};
use crate::words::say;
pub(super) use calls::{
    CANCELED, NOTIFICATION, app, hear_downloads, listen, receive, watch, with_window,
};
use lilo_core::{
    extensions,
    handler::{app::AppCore, tabs::format_id},
};
use manifest::Manifest;
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
use stitch_sdk::{
    ViewHandle,
    json::{self, Value},
};
pub(super) use store::kept_in;

/// Lines the diagnostics keep.
const LOGGED: usize = 200;
/// Where Lilo 0.21 and before kept what it added to a copy. It changed the manifest too, and kept no original.
const PREPARED: &str = "_lilo";

pub(super) fn string(text: &str) -> Value<'static> {
    Value::String(text.to_owned().into())
}

pub(super) fn list(texts: &[String]) -> Value<'static> {
    Value::Array(texts.iter().map(|text| string(text)).collect())
}

pub(super) fn object(fields: Vec<(&'static str, Value<'static>)>) -> Value<'static> {
    let fields = fields.into_iter().map(|(key, value)| (key.into(), value));
    Value::Object(fields.collect())
}

/// An event for the interface.
pub(super) fn event(name: &str, mut fields: Vec<(&'static str, Value<'static>)>) -> Vec<u8> {
    fields.insert(0, ("event", string(name)));
    object(fields).to_string().into_bytes()
}

/// Sets a field of an object, or removes it.
fn put(object: &mut Value<'static>, key: &str, value: Option<Value<'static>>) {
    if let Value::Object(fields) = object {
        fields.retain(|(name, _)| name != key);
        fields.extend(value.map(|value| (key.to_owned().into(), value)));
    }
}

fn now() -> f64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0., |since| since.as_secs_f64())
}

/// What an extension set on its button, for a tab or, at -1, for all; `profile` is the regular session or a private one.
struct Shown {
    profile: u64,
    tab: i32,
    field: &'static str,
    value: Value<'static>,
}

struct Addon {
    id: String,
    /// `{name, version, path, enabled, installDate}`.
    record: Value<'static>,
    /// What the user decided about it: hosts, shortcuts, private spaces.
    access: Value<'static>,
    manifest: Option<Manifest>,
    /// Why it cannot run; it is not tried again until the user acts on it.
    error: String,
    /// Whether the diagnostics lack `error`.
    unlogged: bool,
    /// Its copy was changed for WebKit, and does not run here.
    prepared: bool,
    /// What its load ends: an action of the user's, or a "reinstall" of Lilo's own.
    pending: Option<&'static str>,
    /// A newer version the store has, listed for the user to ask for it.
    available: String,
    /// The user asked for the newer version, which is on its way.
    updating: bool,
    shown: Vec<Shown>,
    /// The sites it asks for, by profile and tab.
    requests: Vec<(u64, i32, String)>,
    menus: Vec<(u64, Value<'static>)>,
    suggestion: String,
    /// The tabs it debugs, with their session.
    debugs: Vec<(u64, i32)>,
}

impl Addon {
    fn new(id: String, record: Value<'static>, access: Value<'static>) -> Self {
        let mut addon = Self {
            id,
            record,
            access,
            manifest: None,
            error: String::new(),
            unlogged: false,
            prepared: false,
            pending: None,
            available: String::new(),
            updating: false,
            shown: Vec::new(),
            requests: Vec::new(),
            menus: Vec::new(),
            suggestion: String::new(),
            debugs: Vec::new(),
        };
        addon.refresh();
        addon
    }

    /// Reads its folder again, for a run that starts anew.
    fn refresh(&mut self) {
        self.error.clear();
        self.shown.clear();
        self.menus.clear();
        self.requests.clear();
        self.debugs.clear();
        let dir = self.path();
        let prepared = dir.join(PREPARED).exists();
        match Manifest::read(dir) {
            Ok(manifest) => self.manifest = Some(manifest),
            Err(error) => self.error = error.to_string(),
        }
        self.unlogged = !self.error.is_empty();
        self.prepared = prepared;
        if prepared {
            self.error = say("Couldn't load extension");
        }
    }

    fn text(&self, key: &str) -> &str {
        self.record
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    fn path(&self) -> &Path {
        Path::new(self.text("path"))
    }

    fn name(&self) -> &str {
        let manifest = self.manifest.as_ref();
        manifest.map_or_else(|| self.text("name"), |manifest| manifest.name.as_str())
    }

    fn enabled(&self) -> bool {
        self.record.get("enabled") != Some(&Value::Bool(false))
    }

    fn allows(&self, key: &str) -> bool {
        self.access.get(key) == Some(&Value::Bool(true))
    }

    fn private(&self) -> bool {
        self.allows("allowsPrivateAccess") && self.manifest.as_ref().is_some_and(|m| m.private)
    }

    fn hosts(&self) -> Option<Vec<String>> {
        let hosts = self.access.get("hosts")?.as_array()?.iter();
        Some(hosts.filter_map(Value::as_str).map(str::to_owned).collect())
    }

    /// Its load as `extensions::sync_extensions` takes it; none for one that does not run there.
    fn wanted(&self, private: bool, resume: bool) -> Option<Value<'static>> {
        if !self.enabled() || !self.error.is_empty() || private && !self.private() {
            return None;
        }
        let manifest = self.manifest.as_ref()?;
        let access = match self.hosts() {
            None => vec![("mode", string("all"))],
            Some(hosts) if hosts.is_empty() => vec![("mode", string("withheld"))],
            Some(mut hosts) => {
                for host in &mut hosts {
                    if !host.contains("://") {
                        *host = format!("*://{host}/*");
                    }
                }
                vec![("mode", string("sites")), ("sites", list(&hosts))]
            }
        };
        Some(object(vec![
            ("id", string(&self.id)),
            ("path", string(self.text("path"))),
            ("version", string(&manifest.version)),
            ("fileAccess", Value::Bool(self.allows("allowsFileAccess"))),
            ("incognito", Value::Bool(self.private())),
            ("userScripts", Value::Bool(self.allows("allowsUserScripts"))),
            // One Lilo itself installs again is not new to the user.
            (
                "resume",
                Value::Bool(resume || self.pending == Some("reinstall")),
            ),
            ("access", object(access)),
        ]))
    }

    fn row(&self, loaded: bool, profile: u64, tab: i32, store: &Path) -> Value<'static> {
        let status = match (self.error.is_empty(), loaded) {
            (false, _) => "failed",
            (true, true) => "loaded",
            (true, false) => "",
        };
        let error = match (self.prepared, self.is_store_copy(store)) {
            (true, true) => say(
                "Lilo is downloading it again from the Chrome Web Store, and tries again the next time it opens if it can't.",
            ),
            (true, false) => {
                say("An earlier version of Lilo changed it. Install it again to use it.")
            }
            (false, _) => self.error.clone(),
        };
        let unpacked = !self.path().starts_with(store);
        let page = if unpacked {
            String::new()
        } else {
            format!("https://chromewebstore.google.com/detail/{}", self.id)
        };
        let declined = self.access.get("declinedUpdateVersion");
        let asks = |(at, on, _): &(u64, i32, String)| (*at, *on) == (profile, tab);
        let mut row = object(vec![
            ("id", string(&self.id)),
            ("name", string(self.text("name"))),
            ("version", string(self.text("version"))),
            ("isEnabled", Value::Bool(self.enabled())),
            ("runtimeStatus", string(status)),
            ("error", string(&error)),
            ("availableUpdate", string(&self.available)),
            ("declinedUpdate", declined.cloned().unwrap_or(Value::Null)),
            ("webStoreURL", string(&page)),
            ("isUnpacked", Value::Bool(unpacked)),
            ("allowsPrivateAccess", Value::Bool(self.private())),
            (
                "allowsUserScripts",
                Value::Bool(self.allows("allowsUserScripts")),
            ),
            (
                "siteAccess",
                self.hosts().map_or(Value::Null, |hosts| list(&hosts)),
            ),
            (
                "hostAccessRequest",
                Value::Bool(self.requests.iter().any(asks)),
            ),
        ]);
        let mut icon = String::new();
        if let Some(manifest) = &self.manifest {
            for (key, value) in manifest.row() {
                put(&mut row, key, Some(value));
            }
            let chosen = self.access.get("commandShortcuts");
            put(&mut row, "commands", Some(manifest.command_rows(chosen)));
            icon.clone_from(&manifest.icon);
        }
        put(&mut row, "iconDataURL", Some(Value::String(icon.into())));
        // The tab's own state comes over what holds for every tab.
        for on in [-1, tab] {
            for shown in &self.shown {
                if (shown.profile, shown.tab) == (profile, on) {
                    put(&mut row, shown.field, Some(shown.value.clone()));
                }
            }
        }
        row
    }
}

type Rows = Vec<(String, Value<'static>)>;

pub(super) struct Catalog {
    home: Arc<AppCore>,
    /// The profile, as the records name it.
    owner: String,
    owner_id: Id,
    /// The copies Lilo installed; an unpacked extension stays where the user has it.
    store: PathBuf,
    items: Vec<Addon>,
    log: Vec<Value<'static>>,
    /// Extensions wait for the first window to paint.
    pub(super) started: bool,
}

impl Catalog {
    pub(super) fn open(home: &Arc<AppCore>, profile: Id) -> Self {
        let mut catalog = Self {
            home: Arc::clone(home),
            owner: format_id(profile),
            owner_id: profile,
            store: home.profile_dir(profile).join("Extensions"),
            items: Vec::new(),
            log: Vec::new(),
            started: false,
        };
        let mut access = catalog.records("access ");
        let inside = format!("/Profiles/{}/", catalog.owner);
        for (id, mut record) in catalog.records("extension ") {
            // The record holds a whole path; the folder of the profile may have been moved or copied since.
            if let Value::Object(fields) = &mut record
                && let Some((_, path)) = fields.iter_mut().find(|(name, _)| name == "path")
                && let Some(text) = path.as_str()
                && let Some((_, rest)) = text.rsplit_once(&*inside)
            {
                *path = string(&home.profile_dir(profile).join(rest).to_string_lossy());
            }
            let at = access.iter().position(|(known, _)| *known == id);
            let decided = at.map(|at| access.swap_remove(at).1);
            let decided = decided.filter(|value| value.as_object().is_some());
            let decided = decided.unwrap_or(Value::Object(Vec::new()));
            // An update killed between its two moves left the version before aside.
            let path = record.get("path").and_then(Value::as_str);
            if let Some(path) = path.map(Path::new).filter(|path| !path.exists()) {
                let _ = std::fs::rename(catalog.replaced(&id), path);
            }
            if record.as_object().is_some() {
                catalog.items.push(Addon::new(id, record, decided));
            }
        }
        catalog.items.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        catalog
    }

    pub(super) fn names(&self) -> Vec<&str> {
        self.items.iter().map(|item| item.text("name")).collect()
    }

    fn records(&self, prefix: &str) -> Rows {
        let ask = object(vec![
            ("action", string("state.list")),
            (
                "payload",
                object(vec![
                    ("owner", string(&self.owner)),
                    ("prefix", string(prefix)),
                ]),
            ),
        ]);
        let reply = self.home.handle(ask.to_string().as_bytes());
        let records = json::parse(&reply).map(Value::into_owned);
        let Ok(Value::Object(records)) = records else {
            return Vec::new();
        };
        let prefix = format!("{} {prefix}", self.owner);
        let records = records.into_iter();
        records
            .filter_map(|(key, value)| Some((key.strip_prefix(&prefix)?.to_owned(), value)))
            .collect()
    }

    fn write(&self, key: &str, value: Option<&Value<'_>>) {
        let mut payload = object(vec![("owner", string(&self.owner)), ("key", string(key))]);
        let value =
            value.filter(|value| value.as_object().is_some_and(|fields| !fields.is_empty()));
        put(&mut payload, "value", value.map(|v| string(&v.to_string())));
        let ask = object(vec![("action", string("state.set")), ("payload", payload)]);
        self.home.handle(ask.to_string().as_bytes());
    }

    fn get(&self, id: &str) -> Option<&Addon> {
        self.items.iter().find(|item| item.id == id)
    }

    fn get_mut(&mut self, id: &str) -> Option<&mut Addon> {
        self.items.iter_mut().find(|item| item.id == id)
    }

    /// Changes what the folder keeps of an extension.
    fn edit(&mut self, id: &str, change: impl FnOnce(&mut Addon)) {
        let Some(item) = self.get_mut(id) else { return };
        change(item);
        if let Some(item) = self.get(id) {
            self.write(&format!("extension {id}"), Some(&item.record));
            self.write(&format!("access {id}"), Some(&item.access));
        }
    }

    /// Adds the extension of a folder the user or a trusted caller names; the id of the one there if it is known.
    fn add(&mut self, dir: &Path) -> Result<String> {
        let dir = dir.canonicalize()?;
        let path = dir.to_str().ok_or("Invalid extension path")?;
        let known = self.items.iter().find(|item| item.text("path") == path);
        if let Some(id) = known.map(|item| item.id.clone()) {
            self.edit(&id, |item| {
                put(&mut item.record, "enabled", Some(Value::Bool(true)));
                if !item.error.is_empty() {
                    item.refresh();
                }
            });
            return Ok(id);
        }
        let manifest = Manifest::read(&dir)?;
        let numbers = self.items.iter().filter_map(|item| {
            let number = item.id.strip_prefix("unpacked-")?;
            number.parse::<u64>().ok()
        });
        let id = format!("unpacked-{}", numbers.max().unwrap_or_default() + 1);
        let record = object(vec![
            ("name", string(&manifest.name)),
            ("version", string(&manifest.version)),
            ("path", string(path)),
            ("enabled", Value::Bool(true)),
            ("installDate", Value::Number((now() * 1000.).trunc())),
        ]);
        let addon = Addon::new(id.clone(), record, Value::Object(Vec::new()));
        if !addon.error.is_empty() {
            return Err(addon.error.into());
        }
        self.items.push(addon);
        self.edit(&id, |_| {});
        Ok(id)
    }

    /// Forgets an extension, with Lilo's copy of it but never the user's own folder.
    fn remove(&mut self, id: &str) -> Option<Addon> {
        let at = self.items.iter().position(|item| item.id == id)?;
        let item = self.items.remove(at);
        self.write(&format!("extension {id}"), None);
        self.write(&format!("access {id}"), None);
        let copy = item.path().strip_prefix(&self.store).ok();
        if let Some(std::path::Component::Normal(folder)) = copy.and_then(|p| p.components().next())
        {
            let _ = std::fs::remove_dir_all(self.store.join(folder));
        }
        Some(item)
    }

    fn fail(&mut self, id: &str, error: String) {
        let entry = object(vec![
            ("id", string(&(now() * 1e6).to_string())),
            ("timestamp", Value::Number(now())),
            ("level", string("error")),
            ("source", string("extension")),
            ("extensionId", string(id)),
            ("message", string(&error)),
            ("metadata", Value::Object(Vec::new())),
        ]);
        self.log.push(entry);
        let extra = self.log.len().saturating_sub(LOGGED);
        self.log.drain(..extra);
        if let Some(item) = self.get_mut(id) {
            item.error = error;
            item.unlogged = false;
        }
    }

    fn wanted(&self, private: bool, resume: bool) -> Vec<u8> {
        let items = self.items.iter();
        let wanted = items.filter_map(|item| item.wanted(private, resume));
        Value::Array(wanted.collect()).to_string().into_bytes()
    }

    /// Every row, as seen from a tab of the session `profile`; `live` is the profile's regular session, if it is open.
    fn rows(&self, live: Option<u64>, profile: u64, tab: i32) -> Rows {
        let loaded = |id: &str| {
            let id = live.and_then(|live| extensions::stitch_id(live, id));
            id.is_some_and(|id| !id.is_empty())
        };
        let items = self.items.iter();
        items
            .map(|item| {
                let row = item.row(loaded(&item.id), profile, tab, &self.store);
                (item.id.clone(), row)
            })
            .collect()
    }
}

/// What a window's interface knows of the extensions.
#[derive(Default)]
pub(super) struct Listed {
    rows: RefCell<Rows>,
    /// The tab whose button states it shows.
    tab: Cell<i32>,
    /// The private space the rows were for.
    private: Cell<Option<Id>>,
    /// The state of the updates it shows.
    check: RefCell<Option<Value<'static>>>,
    /// Whether an extension hides the downloads' button.
    quiet: Cell<bool>,
    /// The other profile its settings list.
    other: Cell<Option<Id>>,
}

impl Listed {
    /// The event that brings it to `rows`; none when it is there.
    fn update(
        &self,
        rows: Rows,
        private: Option<Id>,
        space: Option<Id>,
        check: Value<'static>,
        downloads: bool,
    ) -> Option<Vec<u8>> {
        let mut moved = self.private.replace(private) != private;
        moved |= self.quiet.replace(!downloads) == downloads;
        moved |= self.check.replace(Some(check.clone())).as_ref() != Some(&check);
        let before = self.rows.replace(rows);
        let rows = self.rows.borrow();
        let mut changed = Vec::new();
        for (id, row) in rows.iter() {
            let known = before.iter().find(|(known, _)| known == id);
            let known = known.map(|(_, row)| row);
            if known == Some(row) {
                continue;
            }
            let mut row = row.clone();
            let same = |key| known.is_some_and(|known| known.get(key) == row.get(key));
            // The interface keeps the icon of an enabled extension until another comes.
            if same("iconDataURL") && row.get("isEnabled") == Some(&Value::Bool(true)) {
                put(&mut row, "iconDataURL", None);
            }
            changed.push(row);
        }
        let ids = || rows.iter().map(|(id, _)| id);
        if !moved && changed.is_empty() && ids().eq(before.iter().map(|(id, _)| id)) {
            return None;
        }
        let ids = ids().map(|id| string(id)).collect();
        drop(rows);
        Some(event(
            "extensionsChanged",
            vec![
                ("ids", Value::Array(ids)),
                ("extensions", Value::Array(changed)),
                ("updateCheck", check),
                ("downloadUiEnabled", Value::Bool(downloads)),
                ("spaceId", string(&space.map_or_default(format_id))),
            ],
        ))
    }
}

/// What the app keeps for extensions between two messages.
#[derive(Default)]
pub(super) struct Shared {
    /// Permission requests the user has not answered: their number and the engine's reply.
    asks: RefCell<Vec<(u64, u64)>>,
    asked: Cell<u64>,
    omnibox: RefCell<Option<omnibox::Session>>,
    look: RefCell<updates::Look>,
    /// Extensions on their way from the store, and who waits for them.
    pub(super) orders: RefCell<Vec<store::Order>>,
    /// The extensions that debug a tab, as the windows were told: name, then id with its profile's.
    debuggers: RefCell<Vec<(String, String)>>,
    held: calls::Held,
}

impl Profiles {
    /// Has the engine run what the records say, in the profile's session and those of its private spaces.
    pub fn sync_addons(&self, profile: &Profile, resume: bool) {
        let Some(web) = profile.web_handle() else {
            return;
        };
        let regular = web.raw();
        let mut catalog = profile.addons.borrow_mut();
        if resume {
            catalog.started = true;
        }
        if !catalog.started {
            return;
        }
        if let Some(webkit) = &self.webkit {
            for item in &catalog.items {
                if item.wanted(false, resume).is_some()
                    && extensions::stitch_id(regular, &item.id).is_none()
                {
                    profile.core.bring_webkit_storage(webkit, &item.id);
                }
            }
        }
        extensions::sync_extensions(regular, &catalog.wanted(false, resume));
        if resume {
            catalog.reinstall(web);
        }
        for (_, private) in self.privates(profile) {
            extensions::sync_extensions(private, &catalog.wanted(true, false));
        }
        let refused = |item: &&Addon| {
            item.wanted(false, false).is_some()
                && extensions::stitch_id(regular, &item.id).is_none()
        };
        let failure = |item: &Addon| {
            let error = if refused(&item) {
                say("Couldn't load extension")
            } else {
                item.unlogged.then(|| item.error.clone())?
            };
            Some((item.id.clone(), error))
        };
        let failed: Vec<_> = catalog.items.iter().filter_map(failure).collect();
        for (id, error) in failed {
            catalog.fail(&id, error);
        }
    }

    /// How many extensions each profile has, opened or not.
    pub fn extension_counts(&self) -> Vec<(Id, usize)> {
        let reply = self.home.handle(br#"{"action":"state.list"}"#);
        let Ok(Value::Object(state)) = json::parse(&reply) else {
            return Vec::new();
        };
        let mut counts: Vec<(Id, usize)> = Vec::new();
        for (key, _) in &state {
            if let Some(id) = key.strip_prefix("profile ").and_then(super::parse_id) {
                let mine = format!("{} extension ", format_id(id));
                let count = state.iter().filter(|(key, _)| key.starts_with(&mine));
                counts.push((id, count.count()));
            }
        }
        counts
    }
}

impl Browser {
    /// Installs an extension without the review.
    pub fn load_unpacked(&self, path: &Path) -> Result<String> {
        let host = self.front();
        let profile = host.profile();
        let id = profile.addons.borrow_mut().add(path)?;
        host.app.follow_addons(&profile);
        Ok(id)
    }

    /// Whether the extension runs in the session of the front window.
    pub fn extension_ready(&self, id: &str) -> bool {
        let session = self.front().session(self.front().private_space());
        let id = session
            .ok()
            .and_then(|p| extensions::stitch_id(p.raw(), id));
        id.is_some_and(|id| !id.is_empty())
    }

    /// Hands Lilo what the page of the store asks of the engine, with `args` as JSON. Its reply goes nowhere.
    pub fn store_page(&self, method: &str, args: &str) -> Result<()> {
        let host = self.front();
        let raw = host.session(host.private_space())?.raw();
        let store = "chrome-webstore";
        let directive = extensions::handle_event(raw, None, false, 0, store, method, args, -1);
        if !directive.is_empty() {
            let call = extensions::Call {
                notice: false,
                reply: 0,
                directive,
                method: method.to_owned(),
                args: args.to_owned(),
                tab: -1,
            };
            let private = host.private_space();
            host.app.serve(&host.profile(), private, raw, &call);
        }
        Ok(())
    }

    pub fn extension_view(&self) -> Option<ViewHandle> {
        self.front().extension.view()
    }

    /// The extension's row in the front window, as JSON.
    pub fn extension_row(&self, id: &str) -> Option<String> {
        let host = self.front();
        let rows = host.addons.rows.borrow();
        let row = rows.iter().find(|(known, _)| known == id);
        row.map(|(_, row)| row.to_string())
    }
}
