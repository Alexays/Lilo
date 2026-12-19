//! A profile's stores behind one entry point: a `{"action","payload"}` JSON message in, a JSON reply out, read in place
//! with no copy of its strings. Each action that changes a store also tells the change callback, after the lock. So does
//! the log writer, once when the stores stop being saved, `{"saved":false,"error"}`, and once when they are again,
//! `{"saved":true}`.

pub mod app;
mod bookmarks;
pub(crate) mod copy;
mod downloads;
mod favicons;
mod keyed;
mod legacy;
pub mod lifecycle;
pub mod permissions;
pub mod runtime;
pub mod search;
mod sidebar;
pub mod tabs;
pub mod zoom;

use std::collections::{HashMap, HashSet};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use lilo_store::bookmarks::Bookmarks;
use lilo_store::downloads::Downloads;
use lilo_store::favicons::{Favicons, List};
use lilo_store::history::{
    DayRow, Entry, Filter, History, ImportedPage, Period, Sidebar, local_day_start, site_host,
};
use lilo_store::settings::Settings;
use lilo_store::states::States;
use lilo_store::tabs::Tabs;
use lilo_store::zoom::Zoom;
use lilo_store::{Listening, listen};
use stitch_sdk::json::{self, Value};

/// Chrome's cap on `chrome.history.search` results.
const MAX_SEARCH_RESULTS: i64 = 1000;
const DAY_MS: i64 = 86_400_000;
/// The command bar's candidates: it re-ranks them by match quality and frecency, then keeps 8.
const RESULTS: usize = 24;

/// What a History page shows: its filter, rows and sidebar.
type Shown = (Filter, Vec<DayRow>, Sidebar);

/// Hears each change, as JSON.
type Changed = dyn Fn(&[u8]) + Send + Sync;

pub struct Core {
    dir: PathBuf,
    history: Mutex<History>,
    bookmarks: Mutex<Bookmarks>,
    favicons: Mutex<Favicons>,
    tabs: Mutex<Tabs>,
    runtime: Mutex<runtime::Overlay>,
    permissions: Settings,
    extension_settings: Settings,
    user_scripts: Settings,
    zoom: RwLock<Zoom>,
    partitions: zoom::Partitions,
    states: Mutex<States>,
    downloads: Mutex<downloads::Lists>,
    /// Each window's History page: what it shows, and the number of the last message it was sent.
    history_readers: Mutex<HashMap<u64, (u64, Option<Shown>)>>,
    /// Bumped when direct Rust chrome plugins reorder tabs (e.g. `bookmarkTab` / `unbookmarkTab`).
    tabs_reorder_version: AtomicU64,
    /// Owning regular (non-private) Stitch profile handle receiving non-private history & bookmark events.
    stitch_profile: AtomicU64,
    changed: Arc<Changed>,
    _saved: Listening,
}

impl std::fmt::Debug for Core {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Core").finish_non_exhaustive()
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "times and counts within i64"
)]
fn number(value: Option<&Value<'_>>) -> Option<i64> {
    value?.as_f64().filter(|n| n.is_finite()).map(|n| n as i64)
}

fn limit(payload: &Value<'_>) -> usize {
    number(payload.get("limit")).map_or(0, |n| usize::try_from(n).unwrap_or(0))
}

fn text<'v>(payload: &'v Value<'_>, key: &str) -> Option<&'v str> {
    payload.get(key)?.as_str()
}

fn time(out: &mut Vec<u8>, ms: i64) {
    let _ = write!(out, "{ms}");
}

/// A `chrome.history.HistoryItem`; `native` adds the terminal the page was opened from, which only the app reads.
fn entry(out: &mut Vec<u8>, entry: &Entry, native: bool) {
    out.extend_from_slice(b"{\"id\":\"");
    json::integer(out, entry.id);
    out.extend_from_slice(b"\",\"url\":");
    json::string(out, &entry.url);
    out.extend_from_slice(b",\"title\":");
    json::string(out, &entry.title);
    out.extend_from_slice(b",\"lastVisitTime\":");
    time(out, entry.last_visited_ms);
    out.extend_from_slice(b",\"visitCount\":");
    json::integer(out, entry.visit_count.into());
    out.extend_from_slice(b",\"typedCount\":0");
    if let (true, Some(opened_from)) = (native, &entry.opened_from) {
        out.extend_from_slice(b",\"openedFrom\":");
        json::string(out, opened_from);
    }
    out.push(b'}');
}

fn entries(out: &mut Vec<u8>, list: &[Entry], native: bool) {
    out.push(b'[');
    for (at, item) in list.iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        entry(out, item, native);
    }
    out.push(b']');
}

/// `{"removed":{"allHistory","urls"}}`, for `chrome.history.onVisitRemoved`; nothing when nothing went.
fn removed(changed: &mut Vec<u8>, all: bool, urls: &[String]) {
    if !all && urls.is_empty() {
        return;
    }
    changed.extend_from_slice(if all {
        b"{\"removed\":{\"allHistory\":true,\"urls\":["
    } else {
        b"{\"removed\":{\"allHistory\":false,\"urls\":["
    });
    for (at, url) in urls.iter().enumerate() {
        if at > 0 {
            changed.push(b',');
        }
        json::string(changed, url);
    }
    changed.extend_from_slice(b"]}}");
}

/// A History page deletion that removed no whole page still changes what the pages show.
fn page_deleted(changed: &mut Vec<u8>, urls: &[String]) {
    removed(changed, false, urls);
    if changed.is_empty() {
        changed.extend_from_slice(b"{}");
    }
}

fn day_rows<'r>(out: &mut Vec<u8>, key: &str, rows: impl IntoIterator<Item = &'r DayRow>) {
    out.extend_from_slice(b",\"");
    out.extend_from_slice(key.as_bytes());
    out.extend_from_slice(b"\":[");
    for (at, row) in rows.into_iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        out.extend_from_slice(b"{\"pageId\":\"");
        json::integer(out, row.page_id);
        out.extend_from_slice(b"\",\"url\":");
        json::string(out, &row.url);
        out.extend_from_slice(b",\"title\":");
        json::string(out, &row.title);
        out.extend_from_slice(b",\"host\":");
        json::string(out, &row.host);
        out.extend_from_slice(b",\"lastVisitAt\":");
        time(out, row.last_visit_ms);
        out.extend_from_slice(b",\"visits\":");
        json::integer(out, row.visits.into());
        out.extend_from_slice(b",\"dayStart\":");
        time(out, row.day_start_ms);
        out.push(b'}');
    }
    out.push(b']');
}

fn sidebar(out: &mut Vec<u8>, sidebar: &Sidebar) {
    out.extend_from_slice(b",\"sidebar\":{\"today\":");
    json::integer(out, sidebar.today as u64);
    out.extend_from_slice(b",\"yesterday\":");
    json::integer(out, sidebar.yesterday as u64);
    out.extend_from_slice(b",\"last7Days\":");
    json::integer(out, sidebar.last_7_days as u64);
    counts(out, "sites", &sidebar.sites);
    counts(out, "terminals", &sidebar.terminals);
    out.push(b'}');
}

/// The command bar's `historyResults` but its favicons.
fn results(out: &mut Vec<u8>, query: &str, found: &[Entry]) {
    out.extend_from_slice(b"{\"event\":\"historyResults\",\"query\":");
    json::string(out, query);
    out.extend_from_slice(b",\"results\":[");
    for (at, entry) in found.iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        out.extend_from_slice(b"{\"id\":\"");
        json::integer(out, entry.id);
        out.extend_from_slice(b"\",\"url\":");
        json::string(out, &entry.url);
        out.extend_from_slice(b",\"title\":");
        json::string(out, &entry.title);
        out.extend_from_slice(b",\"visitCount\":");
        json::integer(out, entry.visit_count.into());
        out.extend_from_slice(b",\"lastVisitedAt\":");
        time(out, entry.last_visited_ms);
        if let Some(opened_from) = &entry.opened_from {
            out.extend_from_slice(b",\"openedFrom\":");
            json::string(out, opened_from);
        }
        out.push(b'}');
    }
    out.push(b']');
}

fn counts(out: &mut Vec<u8>, key: &str, list: &[(String, u32)]) {
    out.extend_from_slice(b",\"");
    out.extend_from_slice(key.as_bytes());
    out.extend_from_slice(b"\":[");
    let name = if key == "sites" { "host" } else { "openedFrom" };
    for (at, (value, visits)) in list.iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        out.extend_from_slice(b"{\"");
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(b"\":");
        json::string(out, value);
        out.extend_from_slice(b",\"visits\":");
        json::integer(out, (*visits).into());
        out.push(b'}');
    }
    out.push(b']');
}

fn imported(page: &Value<'_>) -> Option<ImportedPage> {
    let opened_from = |value: &Value<'_>| text(value, "openedFrom").map(str::to_owned);
    Some(ImportedPage {
        url: text(page, "url")?.to_owned(),
        title: text(page, "title").unwrap_or_default().to_owned(),
        visit_count: number(page.get("visitCount"))
            .map_or(1, |n| u32::try_from(n).unwrap_or(u32::MAX)),
        last_visited_ms: number(page.get("lastVisitTime"))?,
        opened_from: opened_from(page),
        visits: page
            .get("visits")
            .and_then(Value::as_array)
            .unwrap_or_default()
            .iter()
            .filter_map(|visit| Some((number(visit.get("time"))?, opened_from(visit))))
            .collect(),
    })
}

/// Runs a reader of another browser's files: its reply, or `{"error"}`.
pub fn import(message: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let result = json::parse(message)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
        .and_then(|message| {
            let action = text(&message, "action").unwrap_or_default();
            let payload = message.get("payload").unwrap_or(&Value::Null);
            if action.starts_with("lilo.") {
                return copy::run(action, payload, &mut out);
            }
            lilo_store::import::run(action, payload, &mut out)
        });
    if let Err(error) = result {
        out.clear();
        out.extend_from_slice(b"{\"error\":");
        json::string(&mut out, &error.to_string());
        out.push(b'}');
    }
    out
}

impl Core {
    /// Opens the stores kept in `dir`; `changed` hears each change, on the thread that made it. The files are read once
    /// every write handed over is written: a profile closed and opened again reads all its writes.
    pub fn open(dir: &Path, changed: impl Fn(&[u8]) + Send + Sync + 'static) -> io::Result<Self> {
        lilo_store::drain();
        let changed: Arc<Changed> = Arc::new(changed);
        let heard = Arc::clone(&changed);
        let saved = listen(move |error| {
            let mut json = Vec::new();
            if let Some(error) = error {
                json.extend_from_slice(b"{\"saved\":false,\"error\":");
                json::string(&mut json, &error.to_string());
                json.push(b'}');
            } else {
                json.extend_from_slice(b"{\"saved\":true}");
            }
            heard(&json);
        });
        Ok(Self {
            dir: dir.to_owned(),
            history: Mutex::new(History::open(dir)?),
            bookmarks: Mutex::new(Bookmarks::open(dir, now_ms())?),
            favicons: Mutex::new(Favicons::open(dir)?),
            tabs: Mutex::new(Tabs::open(dir, now_ms())?),
            runtime: Mutex::default(),
            permissions: Settings::open(dir, "permissions")?.0,
            extension_settings: Settings::open(dir, "extension-settings")?.0,
            user_scripts: Settings::open(dir, "user-scripts")?.0,
            zoom: RwLock::new(Zoom::open(dir)?),
            partitions: zoom::Partitions::default(),
            states: Mutex::new(States::open(dir)),
            downloads: Mutex::new(downloads::Lists {
                profile: Downloads::open(dir, downloads::now())?,
                private: HashMap::new(),
            }),
            history_readers: Mutex::default(),
            tabs_reorder_version: AtomicU64::new(0),
            stitch_profile: AtomicU64::new(0),
            changed,
            _saved: saved,
        })
    }

    /// The user's decision on `kind` for `origin`, from memory: see `permissions::decision`.
    pub fn permission(&self, origin: &str, kind: &str) -> Option<bool> {
        permissions::decision(&self.permissions, origin, kind)
    }

    /// The zoom kept for `host`, a private space's over the profile's, from memory: see `zoom::level`.
    pub fn zoom(&self, host: &str, partition: Option<&str>) -> Option<f64> {
        zoom::level(&self.zoom, &self.partitions, host, partition)
    }

    /// The space `window` currently shows and whether it is private, if any.
    pub(crate) fn shown_space(&self, window: u64) -> Option<(lilo_store::tabs::Id, bool)> {
        let store = self.tabs.lock().unwrap_or_else(PoisonError::into_inner);
        let (_, space) = store.shown().find(|&(w, _)| w == window)?;
        let private = store.space(space).is_some_and(|s| s.props.private);
        drop(store);
        Some((space, private))
    }

    /// Every window currently showing `space`.
    pub(crate) fn windows_showing(&self, space: lilo_store::tabs::Id) -> Vec<u64> {
        self.tabs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .shown()
            .filter_map(|(w, s)| (s == space).then_some(w))
            .collect()
    }

    /// Whether this profile's tab store owns `space`.
    pub(crate) fn has_space(&self, space: lilo_store::tabs::Id) -> bool {
        self.tabs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .space(space)
            .is_some()
    }

    /// Updates `space`'s metadata props directly in this profile's tab store (zero JSON round-trip).
    pub(crate) fn put_space_props(
        &self,
        space: lilo_store::tabs::Id,
        props: lilo_store::tabs::SpaceProps,
    ) {
        self.tabs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .put_space_props(space, props);
    }

    /// Monotonic counter bumped when a direct chrome plugin reorders tabs in this profile.
    pub fn tabs_reorder_version(&self) -> u64 {
        self.tabs_reorder_version.load(Ordering::Acquire)
    }

    /// Binds this profile's regular (non-private) Stitch profile handle for direct extension data-event publishing.
    pub fn attach_stitch_profile(&self, profile: u64) {
        self.stitch_profile.store(profile, Ordering::Release);
    }

    /// True when `bookmarkTab` / `unbookmarkTab` on `tab_id` in `window` is pure data (open tab in the window's
    /// shown space, outside any split, agent-owned, or locked folder), requiring no AppKit side effects.
    pub(crate) fn can_bookmark_directly(&self, window: u64, tab_id: lilo_store::tabs::Id) -> bool {
        let store = self.tabs.lock().unwrap_or_else(PoisonError::into_inner);
        let Some((_, space)) = store.shown().find(|&(w, _)| w == window) else {
            return false;
        };
        let Some(node) = store.node(tab_id) else {
            return false;
        };
        if node.space != space || node.tab().is_none_or(lilo_store::tabs::Tab::closed) {
            return false;
        }
        let mut parent = node.parent;
        while let Some(folder_id) = parent {
            let Some(folder_node) = store.node(folder_id) else {
                return false;
            };
            if let Some(folder) = folder_node.folder()
                && (folder.split.is_some()
                    || folder.agent_owned
                    || (folder.lock.is_some() && !folder.unlocked))
            {
                return false;
            }
            parent = folder_node.parent;
        }
        drop(store);
        true
    }

    /// Applies `tabs.bookmark` directly in `lilo-core` (emitting `browserStatePatch` to every attached window)
    /// and bumps `tabs_reorder_version`.
    pub(crate) fn bookmark_tab_directly(&self, tab_id: lilo_store::tabs::Id, bookmarked: bool) {
        let mut msg = br#"{"action":"tabs.bookmark","payload":{"tab":"#.to_vec();
        tabs::write_id(&mut msg, tab_id);
        msg.extend_from_slice(if bookmarked {
            br#","bookmarked":true}}"#
        } else {
            br#","bookmarked":false}}"#
        });
        let _ = self.handle(&msg);
        self.tabs_reorder_version.fetch_add(1, Ordering::Release);
    }

    /// Builds `{"event":"archivedTabs",...}` for `window`'s view of `space`.
    pub(crate) fn archive_state_json(
        &self,
        window: u64,
        space: lilo_store::tabs::Id,
        private: bool,
    ) -> Vec<u8> {
        let mut msg = br#"{"action":"archive.state","payload":{"space":"#.to_vec();
        tabs::write_id(&mut msg, space);
        msg.extend_from_slice(br#","window":"#);
        json::integer(&mut msg, window);
        if private {
            msg.extend_from_slice(br#","partition":"#);
            tabs::write_id(&mut msg, space);
        }
        msg.extend_from_slice(b"}}");
        self.handle(&msg)
    }

    /// Writes `{"event":"downloadsSnapshot","items":[...]}` for `window`'s active space (private partition when
    /// private, else profile list). Returns `false` when an `inProgress` download needs Swift's live speed/ETA.
    pub(crate) fn downloads_snapshot_json(
        &self,
        window: u64,
        payload: &Value<'_>,
        out: &mut Vec<u8>,
    ) -> bool {
        let partition = self
            .shown_space(window)
            .filter(|&(_, private)| private)
            .map(|(space, _)| tabs::format_id(space));
        let lists = self
            .downloads
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        downloads::snapshot_json(&lists, partition.as_deref(), payload, out)
    }

    /// Erases a completed (or absent) download in `window`'s private space directly in Rust, returning the windows
    /// showing that space so callers can broadcast `downloadErased`. Returns `None` when Swift must run `DownloadManager.erase`.
    pub(crate) fn erase_private_download_direct(&self, window: u64, id: i64) -> Option<Vec<u64>> {
        let (space, true) = self.shown_space(window)? else {
            return None;
        };
        let partition = tabs::format_id(space);
        let erased = {
            let mut lists = self
                .downloads
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            downloads::erase_private_direct(&mut lists, &partition, id)?
        };
        Some(if erased {
            self.windows_showing(space)
        } else {
            Vec::new()
        })
    }

    /// Writes `{"event":"sitePermissionsLoaded","permissions":[...]}` (optionally filtered by normalized `origin`).
    pub(crate) fn permissions_state(&self, origin: Option<&str>, out: &mut Vec<u8>) {
        permissions::write_state(&self.permissions, origin, out);
    }

    /// Sets a site permission decision directly in `self.permissions`.
    pub(crate) fn set_permission(&self, origin: &str, kind: &str, allow: bool) {
        permissions::set(&self.permissions, origin, kind, allow);
    }

    /// Revokes a site permission by `"<type> <origin>"` id directly in `self.permissions`.
    pub(crate) fn revoke_permission(&self, id: &str) -> bool {
        permissions::revoke(&self.permissions, id)
    }

    /// Makes `states` the saved page states of `space`'s tabs, or with `import` fills a space never written with an
    /// older store's, synced: see `States`.
    pub fn put_states(
        &self,
        space: &str,
        states: &[(&str, &[u8])],
        import: bool,
    ) -> io::Result<()> {
        let mut store = self.states.lock().unwrap_or_else(PoisonError::into_inner);
        if import {
            store.import(space, states)
        } else {
            store.replace(space, states)
        }
    }

    /// Posts the loading, history and error of `tab`'s page, read from the engine, to every window's chrome, `lost`
    /// the URL no page could be made for, empty for none. A chrome that does not hold the tab drops it.
    pub fn page_changed(&self, tab: lilo_store::tabs::Id, lost: &str) {
        let (space, windows): (_, Vec<u64>) = {
            let store = self.tabs.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(space) = store.node(tab).map(|node| node.space) else {
                return;
            };
            (space, store.shown().map(|(window, _)| window).collect())
        };
        crate::page::lose(tab, lost);
        let mut patch = b"{\"event\":\"browserStatePatch\",\"changedSpaceId\":".to_vec();
        tabs::write_id(&mut patch, space);
        patch.extend_from_slice(b",\"operations\":[{\"kind\":\"tabUpdated\",\"spaceId\":");
        tabs::write_id(&mut patch, space);
        patch.extend_from_slice(b",\"tab\":{\"id\":");
        tabs::write_id(&mut patch, tab);
        if !crate::page::write_runtime(&mut patch, tab) {
            crate::page::runtime(&mut patch, &crate::page::NONE);
        }
        patch.extend_from_slice(b"}}]}");
        for window in windows {
            crate::chrome::post(window, &patch);
        }
    }

    /// Updates the in-memory per-tab runtime overlay (zero disk writes) and posts an exact `browserStatePatch`
    /// with only the changed chrome-visible fields to every attached window.
    fn update_runtime(&self, action: &str, payload: &Value<'_>) {
        let Some(tab) = text(payload, "tab").and_then(tabs::parse_id) else {
            return;
        };
        let mut diff = Vec::new();
        let changed = {
            let mut runtime = self.runtime.lock().unwrap_or_else(PoisonError::into_inner);
            if action == "tabs.runtimeDiscard" {
                runtime.discard(tab, &mut diff)
            } else {
                runtime.apply(tab, payload, &mut diff)
            }
        };
        if !changed {
            return;
        }
        let (space, windows): (_, Vec<u64>) = {
            let store = self.tabs.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(space) = store.node(tab).map(|node| node.space) else {
                return;
            };
            (space, store.shown().map(|(window, _)| window).collect())
        };
        let mut patch = Vec::with_capacity(128 + diff.len());
        patch.extend_from_slice(br#"{"event":"browserStatePatch","changedSpaceId":"#);
        tabs::write_id(&mut patch, space);
        patch.extend_from_slice(br#","operations":[{"kind":"tabUpdated","spaceId":"#);
        tabs::write_id(&mut patch, space);
        patch.extend_from_slice(br#","tab":{"id":"#);
        tabs::write_id(&mut patch, tab);
        patch.extend_from_slice(&diff);
        patch.extend_from_slice(b"}}]}");
        for window in windows {
            crate::chrome::post(window, &patch);
        }
    }

    /// Runs one message and returns its reply, empty when it has none, or `{"error"}` when it failed. A `window` beside
    /// the action names the window the reply goes to: the favicons joined in are those it does not hold yet.
    pub fn handle(&self, message: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut changed = Vec::new();
        let mut held = Vec::new();
        let result = match json::parse(message) {
            Ok(message) => {
                let action = text(&message, "action").unwrap_or_default();
                let payload = message.get("payload").unwrap_or(&Value::Null);
                let window = number(message.get("window")).and_then(|n| u64::try_from(n).ok());
                if action == "tabs.runtime" || action == "tabs.runtimeDiscard" {
                    self.update_runtime(action, payload);
                    Ok(())
                } else if action == "tabs.runtime.get" {
                    if let Some(tab) = text(payload, "tab").and_then(tabs::parse_id) {
                        self.runtime
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .write_object(&mut out, tab);
                    } else {
                        out.extend_from_slice(b"{}");
                    }
                    Ok(())
                } else if action == "tabs.lifecycle" {
                    let tabs = self.tabs.lock().unwrap_or_else(PoisonError::into_inner);
                    let runtime = self.runtime.lock().unwrap_or_else(PoisonError::into_inner);
                    lifecycle::run_core(&tabs, &runtime, &self.permissions, payload, &mut out);
                    drop(runtime);
                    drop(tabs);
                    Ok(())
                } else if [
                    "tabs.", "spaces.", "folders.", "closed.", "archive.", "windows.",
                ]
                .iter()
                .any(|prefix| action.starts_with(prefix))
                    || tabs::SIDEBAR_ACTIONS.contains(&action)
                {
                    let mut tabs = self.tabs.lock().unwrap_or_else(PoisonError::into_inner);
                    let mut favicons = self.favicons.lock().unwrap_or_else(PoisonError::into_inner);
                    let mut runtime = self.runtime.lock().unwrap_or_else(PoisonError::into_inner);
                    let result = tabs::run(
                        &mut tabs,
                        &mut favicons,
                        &mut runtime,
                        &message,
                        &mut out,
                        &mut held,
                    );
                    drop(runtime);
                    drop(favicons);
                    drop(tabs);
                    result
                } else if action == "searchCandidates" {
                    let tabs = self.tabs.lock().unwrap_or_else(PoisonError::into_inner);
                    let runtime = self.runtime.lock().unwrap_or_else(PoisonError::into_inner);
                    let bookmarks = self
                        .bookmarks
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    let mut history = self.history.lock().unwrap_or_else(PoisonError::into_inner);
                    let sites = search::write_candidates_head(
                        &tabs,
                        &runtime,
                        &bookmarks,
                        &mut history,
                        window,
                        payload,
                        now_ms(),
                        &mut out,
                    );
                    drop(history);
                    drop(bookmarks);
                    drop(runtime);
                    drop(tabs);
                    self.favicons(
                        &mut out,
                        window,
                        List::HistoryResults,
                        sites.iter().map(String::as_str),
                    );
                    Ok(())
                } else if action.starts_with("zoom.") {
                    zoom::run(&self.zoom, &self.partitions, action, payload, &mut out)
                } else if action == "states.retain" {
                    // The spaces whose pages' states stay: every other's go.
                    let spaces: HashSet<&str> = payload
                        .get("spaces")
                        .and_then(Value::as_array)
                        .unwrap_or_default()
                        .iter()
                        .filter_map(Value::as_str)
                        .collect();
                    self.states
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .retain(&spaces)
                } else if action == "dropPartition" {
                    // A private space closed: its icons and levels go.
                    let partition = text(payload, "partition").unwrap_or_default();
                    zoom::drop_partition(&self.partitions, partition);
                    self.favicons
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .drop_partition(partition);
                    Ok(())
                } else if action.starts_with("downloads.") {
                    let mut lists = self
                        .downloads
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    let result = downloads::run(&mut lists, action, payload, &mut out);
                    drop(lists);
                    result
                } else if action.starts_with("extensionSettings.") {
                    keyed::run(&self.extension_settings, action, payload, &mut out)
                } else if action.starts_with("userScripts.") {
                    keyed::run(&self.user_scripts, action, payload, &mut out)
                } else if action == "legacy.moveIn" {
                    self.move_in(payload)
                } else if action.starts_with("permissions.") {
                    permissions::run(&self.permissions, action, payload, &mut out)
                } else if action == "favicons.push" {
                    let tabs = self.tabs.lock().unwrap_or_else(PoisonError::into_inner);
                    let mut favicons = self.favicons.lock().unwrap_or_else(PoisonError::into_inner);
                    let result = favicons::push(&tabs, &mut favicons, payload);
                    drop(favicons);
                    drop(tabs);
                    result
                } else if action.starts_with("favicons.") {
                    let mut favicons = self.favicons.lock().unwrap_or_else(PoisonError::into_inner);
                    let result = favicons::run(&mut favicons, window, action, payload, &mut out);
                    drop(favicons);
                    result
                } else if action == "closeHistoryPage" {
                    self.history_readers
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .entry(window.unwrap_or(0))
                        .or_default()
                        .1 = None;
                    Ok(())
                } else if action == "history.changed" {
                    // Told on the chrome's thread, where its pages are: each asks for its diff, read off it.
                    self.tell_history_readers();
                    Ok(())
                } else if action == "loadHistoryDiff" {
                    self.history_diff(window, &mut out);
                    Ok(())
                } else if action == "loadHistoryPage" {
                    self.load_history_page(window, payload, &mut out);
                    Ok(())
                } else if action.starts_with("bookmarks.") {
                    let mut bookmarks = self
                        .bookmarks
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    let result =
                        bookmarks::run(&mut bookmarks, action, payload, &mut out, &mut changed);
                    drop(bookmarks);
                    result
                } else {
                    let mut history = self.history.lock().unwrap_or_else(PoisonError::into_inner);
                    let result = run(&mut history, action, payload, &mut out, &mut changed);
                    drop(history);
                    result.map(|join| {
                        if let Some((list, sites)) = join {
                            self.favicons(&mut out, window, list, sites.iter().map(String::as_str));
                        }
                    })
                }
            }
            Err(error) => Err(io::Error::new(io::ErrorKind::InvalidData, error)),
        };
        if let Err(error) = result {
            out.clear();
            out.extend_from_slice(b"{\"error\":");
            json::string(&mut out, &error.to_string());
            out.push(b'}');
        } else if !changed.is_empty() {
            let stitch_profile = self.stitch_profile.load(Ordering::Acquire);
            if stitch_profile != 0 {
                crate::extensions::publish_core_change(stitch_profile, &changed);
            }
            (self.changed)(&changed);
        }
        for notice in &held {
            (self.changed)(notice);
        }
        out
    }

    /// Replies with the page's rows (a first batch adds the sidebar) and keeps what the page shows.
    fn load_history_page(&self, window: Option<u64>, payload: &Value<'_>, out: &mut Vec<u8>) {
        let mut readers = self
            .history_readers
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let (seq, page) = readers.entry(window.unwrap_or(0)).or_default();
        let mut history = self.history.lock().unwrap_or_else(PoisonError::into_inner);
        let mut filter = Filter {
            query: text(payload, "query").unwrap_or_default().to_owned(),
            period: match text(payload, "period").unwrap_or_default() {
                "today" => Period::Today,
                "yesterday" => Period::Yesterday,
                "last7Days" => Period::Last7Days,
                "older" => Period::Older,
                _ => Period::All,
            },
            host: text(payload, "host").map(str::to_owned),
            opened_from: text(payload, "openedFrom").map(str::to_owned),
            since: None,
        };
        let before = number(payload.get("before"));
        let now = now_ms();
        let (rows, next) = history.day_rows(&filter, before, 200, now, local_day_start);
        filter.since = next;
        *seq += 1;
        out.extend_from_slice(b"{\"event\":\"historyPage\",\"requestId\":");
        time(out, number(payload.get("requestId")).unwrap_or(0));
        out.extend_from_slice(b",\"seq\":");
        json::integer(out, *seq);
        day_rows(out, "rows", &rows);
        if let Some(next) = next {
            out.extend_from_slice(b",\"nextBefore\":");
            time(out, next);
        }
        if before.is_none() {
            let shown = history.sidebar(now, local_day_start);
            sidebar(out, &shown);
            *page = Some((Filter::default(), Vec::new(), shown));
        }
        drop(history);
        let sites = rows.iter().map(|row| row.host.as_str());
        self.favicons(out, window, List::HistoryPage, sites);
        if let Some((shown, shown_rows, _)) = page {
            *shown = filter;
            shown_rows.extend(rows);
        }
        drop(readers);
    }

    /// Tells each open History page the history changed. A window this core no longer shows (closed, or on another
    /// profile) drops its page.
    fn tell_history_readers(&self) {
        let tabs = self.tabs.lock().unwrap_or_else(PoisonError::into_inner);
        let windows: HashSet<u64> = tabs.shown().map(|(window, _)| window).collect();
        drop(tabs);
        let mut readers = self
            .history_readers
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        readers.retain(|window, _| windows.contains(window));
        for (&window, (_, page)) in readers.iter() {
            if page.is_some() {
                crate::chrome::send(window, b"{\"event\":\"historyChanged\"}");
            }
        }
    }

    /// Replies with the rows of the window's History page that changed, went or came, numbered after the last message
    /// it was sent; nothing when none did. The walk runs without the readers lock, which the main thread takes.
    fn history_diff(&self, window: Option<u64>, out: &mut Vec<u8>) {
        let window = window.unwrap_or(0);
        let readers = || {
            self.history_readers
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
        };
        // Only this window's read queue changes its page: the rows are back before its next message runs.
        let Some((filter, rows, shown)) = readers()
            .get_mut(&window)
            .and_then(|(_, page)| page.as_mut())
            .map(|(filter, rows, shown)| (filter.clone(), std::mem::take(rows), shown.clone()))
        else {
            return;
        };
        let mut history = self.history.lock().unwrap_or_else(PoisonError::into_inner);
        let now = now_ms();
        let (now_rows, _) = history.day_rows(&filter, None, usize::MAX, now, local_day_start);
        let now_sidebar = history.sidebar(now, local_day_start);
        drop(history);
        // A changed row is both gone and new.
        let (old, new): (HashSet<_>, HashSet<_>) =
            (rows.iter().collect(), now_rows.iter().collect());
        let changed: Vec<_> = now_rows.iter().filter(|row| !old.contains(row)).collect();
        let gone: Vec<_> = rows.iter().filter(|row| !new.contains(row)).collect();
        let mut body = Vec::new();
        if !changed.is_empty() || !gone.is_empty() || now_sidebar != shown {
            day_rows(&mut body, "rows", changed.iter().copied());
            day_rows(&mut body, "removed", gone);
            if now_sidebar != shown {
                sidebar(&mut body, &now_sidebar);
            }
        }
        let sites: Vec<&str> = changed.iter().map(|row| row.host.as_str()).collect();
        let mut readers = readers();
        let Some((seq, Some((_, rows, shown)))) = readers.get_mut(&window) else {
            return;
        };
        if !body.is_empty() {
            *seq += 1;
            out.extend_from_slice(b"{\"event\":\"historyDiff\",\"seq\":");
            json::integer(out, *seq);
            out.append(&mut body);
            self.favicons(out, Some(window), List::HistoryPage, sites);
        }
        *rows = now_rows;
        *shown = now_sidebar;
        drop(readers);
    }

    /// Ends a reply with the icons of `sites` the window's `list` does not hold yet.
    fn favicons<'s>(
        &self,
        out: &mut Vec<u8>,
        window: Option<u64>,
        list: List,
        sites: impl IntoIterator<Item = &'s str>,
    ) {
        out.extend_from_slice(b",\"favicons\":");
        let mut favicons = self.favicons.lock().unwrap_or_else(PoisonError::into_inner);
        favicons.join(out, window, list, None, sites);
        drop(favicons);
        out.push(b'}');
    }
}

/// Runs a history action. A reply listing pages ends before its favicons, for the sites returned.
fn run(
    history: &mut History,
    action: &str,
    payload: &Value<'_>,
    out: &mut Vec<u8>,
    changed: &mut Vec<u8>,
) -> io::Result<Option<(List, Vec<String>)>> {
    let url = text(payload, "url").unwrap_or_default();
    let now = now_ms();
    match action {
        "visit" | "history.addUrl" => {
            let title = text(payload, "title").unwrap_or_default();
            if let Some(visited) =
                history.record_visit(url, title, text(payload, "openedFrom"), now)?
            {
                changed.extend_from_slice(b"{\"visited\":");
                entry(changed, &visited, false);
                changed.push(b'}');
            }
        }
        "title" => history.update_title(url, text(payload, "title").unwrap_or_default())?,
        "import" => {
            let pages: Vec<ImportedPage> = payload
                .get("pages")
                .and_then(Value::as_array)
                .unwrap_or_default()
                .iter()
                .filter_map(imported)
                .collect();
            history.import(&pages)?;
        }
        "search" => entries(
            out,
            &history.search(
                text(payload, "query").unwrap_or_default(),
                limit(payload),
                now,
            ),
            true,
        ),
        "recent" => entries(out, &history.recent_entries(limit(payload)), true),
        "topVisited" => entries(out, &history.top_visited(limit(payload)), true),
        "entry" => match history.entry(url) {
            Some(found) => entry(out, &found, true),
            None => out.extend_from_slice(b"null"),
        },
        "knowsWwwSite" => out.extend_from_slice(
            if history.knows_www_site(text(payload, "host").unwrap_or_default()) {
                b"true"
            } else {
                b"false"
            },
        ),
        "usage" => {
            let (pages, bytes) = history.usage();
            out.extend_from_slice(b"{\"entries\":");
            json::integer(out, pages as u64);
            out.extend_from_slice(b",\"bytes\":");
            json::integer(out, bytes);
            out.push(b'}');
        }
        // Chrome's defaults: 100 results of the last 24 hours; a non-positive maxResults reads up to the cap.
        "history.search" => {
            let max = number(payload.get("maxResults")).map_or(100, |n| {
                if n > 0 {
                    n.min(MAX_SEARCH_RESULTS)
                } else {
                    MAX_SEARCH_RESULTS
                }
            });
            let found = history.entries_in(
                text(payload, "text").unwrap_or_default(),
                number(payload.get("startTime")).unwrap_or(now - DAY_MS),
                number(payload.get("endTime")).unwrap_or(now),
                usize::try_from(max).unwrap_or(0),
            );
            entries(out, &found, false);
        }
        "history.getVisits" => {
            out.push(b'[');
            if let Some(page) = history.entry(url) {
                for (at, visited) in history.visits(url).into_iter().enumerate() {
                    if at > 0 {
                        out.push(b',');
                    }
                    // A visit is known by its time: a page has one visit per millisecond.
                    out.extend_from_slice(b"{\"visitId\":\"");
                    time(out, visited);
                    out.extend_from_slice(b"\",\"id\":\"");
                    json::integer(out, page.id);
                    out.extend_from_slice(b"\",\"visitTime\":");
                    time(out, visited);
                    out.extend_from_slice(
                        b",\"referringVisitId\":\"0\",\"transition\":\"link\",\"isLocal\":true}",
                    );
                }
            }
            out.push(b']');
        }
        "history.deleteUrl" => removed(changed, false, &history.delete_url(url)?),
        "history.deleteRange" => {
            let urls = history.delete_range(
                number(payload.get("startTime")).unwrap_or(0),
                number(payload.get("endTime")).unwrap_or(i64::MAX),
            )?;
            removed(changed, false, &urls);
        }
        "history.deleteAll" => {
            history.clear_all()?;
            removed(changed, true, &[]);
        }
        "searchHistory" | "getRecentHistory" | "deleteHistoryEntry" => {
            let query = text(payload, "query").unwrap_or_default();
            let found = match action {
                "searchHistory" => {
                    search::rank_history(history.search(query, RESULTS, now), query, now)
                }
                "getRecentHistory" => history.recent_entries(RESULTS),
                _ => {
                    removed(changed, false, &history.delete_url(url)?);
                    match query.trim() {
                        "" => history.recent_entries(RESULTS),
                        trimmed => search::rank_history(
                            history.search(trimmed, RESULTS, now),
                            trimmed,
                            now,
                        ),
                    }
                }
            };
            results(out, query, &found);
            let sites = found.iter().map(|entry| site_host(&entry.url)).collect();
            return Ok(Some((List::HistoryResults, sites)));
        }
        "deleteHistoryRows" => {
            let rows: Vec<(u64, i64)> = payload
                .get("rows")
                .and_then(Value::as_array)
                .unwrap_or_default()
                .iter()
                .filter_map(|row| {
                    Some((
                        text(row, "pageId")?.parse().ok()?,
                        number(row.get("dayStart"))?,
                    ))
                })
                .collect();
            let urls =
                history.delete_day_rows(&rows, text(payload, "openedFrom"), local_day_start)?;
            page_deleted(changed, &urls);
        }
        "deleteHistorySite" => {
            let host = text(payload, "host").unwrap_or_default();
            let urls = if host.is_empty() {
                Vec::new()
            } else {
                history.delete_site(host)?
            };
            page_deleted(changed, &urls);
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("unknown action {action}"),
            ));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    fn call(core: &Core, action: &str, payload: &str) -> String {
        let message = format!(r#"{{"action":"{action}","payload":{payload}}}"#);
        String::from_utf8(core.handle(message.as_bytes())).unwrap()
    }

    #[test]
    fn messages_round_trip_through_the_store_and_report_their_changes() {
        let dir = std::env::temp_dir().join(format!("lilo-core-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let changes = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::clone(&changes);
        // The save report comes from the process's one log writer, so the other tests' stores raise it too.
        let core = Core::open(&dir, move |json| {
            if !json.starts_with(br#"{"saved""#) {
                heard
                    .lock()
                    .unwrap()
                    .push(String::from_utf8(json.to_vec()).unwrap());
            }
        })
        .unwrap();

        let visit = r#"{"url":"https://example.com/a","title":"Café \"one\""}"#;
        assert_eq!(call(&core, "visit", visit), "");
        let terminal =
            r#"{"url":"https://example.com/a","title":"","openedFrom":"project · main"}"#;
        assert_eq!(call(&core, "visit", terminal), "");
        let search = call(&core, "search", r#"{"query":"caf one","limit":5}"#);
        assert!(search.starts_with(r#"[{"id":"#), "{search}");
        assert!(
            search.contains(r#""title":"Café \"one\"","#) && search.contains(r#""visitCount":2,"#),
            "{search}"
        );
        assert!(
            search.ends_with(r#""typedCount":0,"openedFrom":"project · main"}]"#),
            "{search}"
        );
        assert_eq!(
            call(&core, "knowsWwwSite", r#"{"host":"example.com"}"#),
            "false"
        );
        assert_eq!(
            call(&core, "entry", r#"{"url":"https://example.com/none"}"#),
            "null"
        );
        let visits = call(
            &core,
            "history.getVisits",
            r#"{"url":"https://example.com/a"}"#,
        );
        assert_eq!(visits.matches("visitId").count(), 2, "{visits}");

        let icon = r##"{"url":"https://www.example.com/","dataURL":"data:image/png;base64,QQ","color":"#112233"}"##;
        assert_eq!(call(&core, "favicons.put", icon), "");
        let open = |window: u64| {
            let message = format!(
                r#"{{"window":{window},"action":"loadHistoryPage","payload":{{"query":"","period":"all","requestId":7}}}}"#
            );
            String::from_utf8(core.handle(message.as_bytes())).unwrap()
        };
        let page = open(1);
        assert!(
            page.ends_with(r#""favicons":{"example.com":"data:image/png;base64,QQ=="}}"#),
            "{page}"
        );
        assert!(open(1).ends_with(r#""favicons":{}}"#), "once per window");
        assert!(open(2).ends_with(r#""favicons":{"example.com":"data:image/png;base64,QQ=="}}"#));
        let forget = br#"{"window":1,"action":"favicons.forget","payload":{}}"#;
        assert!(core.handle(forget).is_empty());
        assert!(open(1).ends_with(r#""favicons":{"example.com":"data:image/png;base64,QQ=="}}"#));
        let parsed = json::parse(&page).unwrap();
        assert_eq!(
            parsed.get("event").and_then(Value::as_str),
            Some("historyPage")
        );
        assert_eq!(parsed.get("requestId").and_then(Value::as_i64), Some(7));
        let rows = parsed.get("rows").and_then(Value::as_array).unwrap();
        assert_eq!(rows[0].get("visits").and_then(Value::as_i64), Some(2));
        assert!(
            page.contains(r#""sidebar":{"today":1,"#)
                && page.contains(r#""sites":[{"host":"example.com","visits":2}]"#),
            "{page}"
        );
        // An open page hears the history changed and reads what changed on it, numbered after its third reply; a closed
        // page hears nothing, nor does a window this core no longer shows.
        let show = r#"{"action":"windows.show","payload":{"window":W,"space":S}}"#;
        let space = r#""11111111-1111-1111-1111-111111111111""#;
        core.handle(show.replace('W', "1").replace('S', space).as_bytes());
        core.handle(show.replace('W', "2").replace('S', space).as_bytes());
        crate::chrome::lilo_chrome_attach(1, 11);
        crate::chrome::lilo_chrome_attach(2, 12);
        let changed = br#"{"action":"history.changed","payload":{}}"#;
        assert!(
            core.handle(br#"{"window":2,"action":"closeHistoryPage","payload":{}}"#)
                .is_empty()
        );
        let read_diff = br#"{"window":1,"action":"loadHistoryDiff","payload":{}}"#;
        assert!(core.handle(read_diff).is_empty(), "nothing changed");
        call(&core, "visit", r#"{"url":"https://example.org/"}"#);
        assert!(core.handle(changed).is_empty());
        let told = (11, r#"{"event":"historyChanged"}"#.to_owned());
        assert_eq!(crate::chrome::take_posted(), [told]);
        let diff = String::from_utf8(core.handle(read_diff)).unwrap();
        let new_row = r#"{"event":"historyDiff","seq":4,"rows":[{"pageId":"#;
        let row = r#""url":"https://example.org/","title":"","#;
        assert!(diff.starts_with(new_row) && diff.contains(row), "{diff}");
        assert!(
            diff.contains(r#""removed":[],"sidebar":{"today":2,"#),
            "{diff}"
        );
        core.handle(show.replace('W', "1").replace('S', "null").as_bytes());
        call(&core, "visit", r#"{"url":"https://example.org/b"}"#);
        assert!(core.handle(changed).is_empty());
        assert!(crate::chrome::take_posted().is_empty(), "window 1 left");
        let results = call(&core, "searchHistory", r#"{"query":"caf"}"#);
        let results = json::parse(&results).unwrap();
        assert_eq!(
            results.get("event").and_then(Value::as_str),
            Some("historyResults")
        );
        let found = &results.get("results").and_then(Value::as_array).unwrap()[0];
        assert_eq!(found.get("visitCount").and_then(Value::as_i64), Some(2));
        assert_eq!(
            found.get("openedFrom").and_then(Value::as_str),
            Some("project · main")
        );
        assert!(found.get("lastVisitedAt").and_then(Value::as_f64).is_some());
        let icons = call(
            &core,
            "favicons.get",
            r#"{"urls":["https://example.com/a","https://none.example/","https://www.example.com/"]}"#,
        );
        let icons = json::parse(&icons).unwrap();
        let stored = icons.get("example.com").unwrap();
        assert_eq!(stored.get("color").and_then(Value::as_str), Some("#112233"));
        assert!(stored.get("checked").and_then(Value::as_i64).unwrap() > 0);
        assert!(icons.get("none.example").is_none());
        assert_eq!(
            call(
                &core,
                "favicons.get",
                r#"{"urls":["https://example.com/"],"partition":"space"}"#
            ),
            "{}",
            "a private space never takes the profile's icons"
        );
        let private = r#"{"url":"https://example.org/","partition":"space","dataURL":"data:image/png;base64,QQ"}"#;
        assert_eq!(call(&core, "favicons.put", private), "");
        let get_private = r#"{"urls":["https://example.org/"],"partition":"space"}"#;
        assert_ne!(call(&core, "favicons.get", get_private), "{}");
        assert_eq!(call(&core, "dropPartition", r#"{"partition":"space"}"#), "");
        assert_eq!(
            call(&core, "favicons.get", get_private),
            "{}",
            "a closed private space frees its icons"
        );
        // A row of another day removes no page: still a change, for the pages, that no extension hears.
        let page_id = rows[0].get("pageId").and_then(Value::as_str).unwrap();
        let other_day = r#"{"rows":[{"pageId":"PAGE","dayStart":0}]}"#.replace("PAGE", page_id);
        assert_eq!(call(&core, "deleteHistoryRows", &other_day), "");
        assert_eq!(
            call(&core, "deleteHistorySite", r#"{"host":"example.com"}"#),
            ""
        );
        assert_eq!(call(&core, "history.deleteAll", "{}"), "");
        assert_eq!(
            call(&core, "nope", "{}"),
            r#"{"error":"unknown action nope"}"#
        );
        assert!(
            String::from_utf8(core.handle(b"{"))
                .unwrap()
                .starts_with(r#"{"error":"#)
        );

        let changes = changes.lock().unwrap();
        assert_eq!(changes.len(), 7, "{changes:?}");
        assert!(changes[0].starts_with(r#"{"visited":{"id":"#));
        assert!(changes[1].contains(r#""visitCount":2,"#));
        assert_eq!(changes[4], "{}");
        assert_eq!(
            changes[5],
            r#"{"removed":{"allHistory":false,"urls":["https://example.com/a"]}}"#
        );
        assert_eq!(changes[6], r#"{"removed":{"allHistory":true,"urls":[]}}"#);
        drop(changes);
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_store_opened_again_at_once_reads_every_write_of_the_one_before() {
        let dir = std::env::temp_dir().join(format!("lilo-core-reopen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for round in 0..20 {
            let space = format!("11111111-1111-1111-1111-{round:012}");
            let core = Core::open(&dir, |_| {}).unwrap();
            call(
                &core,
                "spaces.put",
                &format!(r#"{{"id":"{space}","name":"Work","sortOrder":0}}"#),
            );
            let again = Core::open(&dir, |_| {}).unwrap();
            let reply = call(&again, "tabs.space", &format!(r#"{{"space":"{space}"}}"#));
            assert!(reply.starts_with(r#"{"space":"#), "round {round}: {reply}");
            drop((core, again));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
