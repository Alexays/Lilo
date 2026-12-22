//! Profile store commands borrow strings from the incoming JSON. History and bookmark
//! changes reach the callback after the store lock is released. The log writer reports
//! save failures and recovery on the same callback. Sidebar patches go to chrome directly.

mod address;
pub mod agents;
pub mod app;
mod bookmarks;
mod browsers;
pub mod conversations;
pub(crate) mod copy;
mod downloads;
pub use downloads::{Change, Conflict, Hooks, Wish, on_downloads};
mod favicons;
mod home;
mod keyed;
mod legacy;
mod lifecycle;
pub mod media;
pub mod permissions;
mod private;
pub mod processes;
pub mod runtime;
pub mod search;
pub mod session;
mod sidebar;
mod spaces;
pub use spaces::Opening;
pub mod tabs;
pub mod ui;
mod visits;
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
    /// The folder the profile belongs to: its settings, and the index of every profile's spaces.
    home: Arc<app::AppCore>,
    profile: lilo_store::tabs::Id,
    pub settings: Arc<Settings>,
    permissions: Arc<Settings>,
    private: Mutex<HashMap<lilo_store::tabs::Id, private::Private>>,
    extension_settings: Settings,
    user_scripts: Settings,
    pub(crate) zoom: RwLock<Zoom>,
    partitions: zoom::Partitions,
    states: Mutex<States>,
    downloads: Mutex<downloads::Lists>,
    /// Each window's History page: what it shows, and the number of the last message it was sent.
    history_readers: Mutex<HashMap<u64, (u64, Option<Shown>)>>,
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

pub(crate) fn now_ms() -> i64 {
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
    /// Drain pending writes before reopening a profile. Callbacks run on the notifying thread.
    pub fn open(dir: &Path, changed: impl Fn(&[u8]) + Send + Sync + 'static) -> io::Result<Self> {
        Self::open_in(Arc::new(app::AppCore::open(dir)?), 1, dir, changed)
    }

    fn open_in(
        home: Arc<app::AppCore>,
        profile: lilo_store::tabs::Id,
        dir: &Path,
        changed: impl Fn(&[u8]) + Send + Sync + 'static,
    ) -> io::Result<Self> {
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
        let mut tabs = Tabs::open(dir, now_ms())?;
        tabs.profile = profile;
        Ok(Self {
            dir: dir.to_owned(),
            history: Mutex::new(History::open(dir)?),
            bookmarks: Mutex::new(Bookmarks::open(dir, now_ms())?),
            favicons: Mutex::new(Favicons::open(dir)?),
            tabs: Mutex::new(tabs),
            runtime: Mutex::default(),
            settings: Arc::clone(&home.settings),
            home,
            profile,
            permissions: Arc::new(Settings::open(dir, "permissions")?.0),
            private: Mutex::default(),
            extension_settings: Settings::open(dir, "extension-settings")?.0,
            user_scripts: Settings::open(dir, "user-scripts")?.0,
            zoom: RwLock::new(Zoom::open(dir)?),
            partitions: zoom::Partitions::default(),
            states: Mutex::new(States::open(dir)),
            downloads: Mutex::new(downloads::Lists {
                profile: Downloads::open(dir, downloads::now())?,
                ..downloads::Lists::default()
            }),
            history_readers: Mutex::default(),
            stitch_profile: AtomicU64::new(0),
            changed,
            _saved: saved,
        })
    }

    /// The user's decision on `kind` for `origin`, from memory: see `permissions::decision`.
    pub fn permission(&self, origin: &str, kind: &str) -> Option<bool> {
        permissions::decision(&self.permissions, origin, kind)
    }

    /// Binds this profile's regular (non-private) Stitch profile handle for direct extension data-event publishing.
    pub fn attach_stitch_profile(&self, profile: u64) {
        self.stitch_profile.store(profile, Ordering::Release);
    }

    pub(crate) fn runtime(&self) -> std::sync::MutexGuard<'_, runtime::Overlay> {
        self.runtime.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn states(&self) -> std::sync::MutexGuard<'_, States> {
        self.states.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Serialize runtime changes with tab closure so a late event cannot recreate a discarded overlay.
    fn update_runtime(&self, action: &str, payload: &Value<'_>) {
        let Some(tab) = text(payload, "tab").and_then(tabs::parse_id) else {
            return;
        };
        self.patch_runtime(tab, |diff| {
            self.runtime
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .update(tab, (action == "tabs.runtime").then_some(payload), diff);
        });
    }

    /// Whether the tab makes sound, and whether it is muted.
    pub fn sound(&self, tab: lilo_store::tabs::Id) -> (bool, bool) {
        let runtime = self.runtime.lock().unwrap_or_else(PoisonError::into_inner);
        let sound = runtime
            .get(tab)
            .map(|tab| (tab.is_audio_playing, tab.is_muted));
        drop(runtime);
        sound.unwrap_or_default()
    }

    pub(crate) fn patch_runtime(
        &self,
        tab: lilo_store::tabs::Id,
        update: impl FnOnce(Option<&mut Vec<u8>>),
    ) {
        let store = self.tabs.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(node) = store.node(tab).filter(|node| node.open_tab()) else {
            return;
        };
        let space = node.space;
        let mut windows = store
            .shown()
            .filter_map(|(window, shown)| (shown == space).then_some(window));
        let Some(first) = windows.next() else {
            update(None);
            return;
        };
        let mut patch = Vec::with_capacity(256);
        patch.extend_from_slice(br#"{"event":"browserStatePatch","changedSpaceId":"#);
        tabs::write_id(&mut patch, space);
        patch.extend_from_slice(br#","operations":[{"kind":"tabUpdated","spaceId":"#);
        tabs::write_id(&mut patch, space);
        patch.extend_from_slice(br#","tab":{"id":"#);
        tabs::write_id(&mut patch, tab);
        let start = patch.len();
        update(Some(&mut patch));
        if patch.len() == start {
            return;
        }
        let windows: Vec<_> = windows.collect();
        drop(store);
        patch.extend_from_slice(b"}}]}");
        crate::chrome::post(first, &patch);
        for window in windows {
            crate::chrome::post(window, &patch);
        }
    }

    /// Runs one message and returns its reply, empty when it has none, or `{"error"}` when it failed. A `window` beside
    /// the action names the window the reply goes to: the favicons joined in are those it does not hold yet.
    pub fn handle(&self, message: &[u8]) -> Vec<u8> {
        self.dispatch(None, json::parse(message))
    }

    pub fn dispatch(&self, host: Option<u64>, message: Result<Value<'_>, String>) -> Vec<u8> {
        let mut out = Vec::new();
        let mut changed = Vec::new();
        let result = match message {
            Ok(message) => {
                let action = text(&message, "action").unwrap_or_default();
                let payload = message.get("payload").unwrap_or(&Value::Null);
                let window = host.or_else(|| tabs::window(&message));
                if ui::ACTIONS.contains(&action) {
                    ui::run(&self.settings, action, payload, &mut out);
                    Ok(())
                } else if action == "tabs.runtime" || action == "tabs.runtimeDiscard" {
                    self.update_runtime(action, payload);
                    Ok(())
                } else if action == "tabs.lifecycle" && payload.get("mode").is_none() {
                    let tabs = self.tabs.lock().unwrap_or_else(PoisonError::into_inner);
                    let runtime = self.runtime.lock().unwrap_or_else(PoisonError::into_inner);
                    lifecycle::inspect(&tabs, &runtime, &self.permissions, payload, &mut out);
                    drop(runtime);
                    drop(tabs);
                    Ok(())
                } else if tabs::SIDEBAR_ACTIONS.contains(&action) {
                    self.edit_tabs(|tabs, now| {
                        if matches!(action, "moveSpace" | "updateSpace") {
                            self.edit_space(tabs, window, action, payload, &mut out, now);
                            return Ok(());
                        }
                        tabs::sidebar_action(tabs, window, action, payload, now)
                    })
                } else if [
                    "tabs.", "spaces.", "folders.", "closed.", "archive.", "windows.",
                ]
                .iter()
                .any(|prefix| action.starts_with(prefix))
                {
                    tabs::run(
                        &mut self.tabs.lock().unwrap_or_else(PoisonError::into_inner),
                        &mut self.favicons.lock().unwrap_or_else(PoisonError::into_inner),
                        &mut self.runtime.lock().unwrap_or_else(PoisonError::into_inner),
                        &message,
                        &mut out,
                    )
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
                    zoom::run(self, action, payload)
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
                    downloads::run(&mut self.lists(), action, payload, &mut out)
                } else if action.starts_with("extensionSettings.") {
                    keyed::run(&self.extension_settings, action, payload, &mut out)
                } else if action.starts_with("userScripts.") {
                    keyed::run(&self.user_scripts, action, payload, &mut out)
                } else if action == "legacy.moveIn" {
                    self.move_in(payload)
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
            self.publish(&changed);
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
        let mut readers = self
            .history_readers
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if readers.is_empty() {
            return;
        }
        self.with_tabs(|tabs| readers.retain(|window, _| tabs.shown_space(*window).is_some()));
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
            let source = text(payload, "openedFrom");
            if let Some(item) = history.record_visit(url, title, source, now)? {
                visits::visited(changed, item);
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
        crate::chrome::attach(1, stitch_sdk::app::UiPageHandle::from_raw(11));
        crate::chrome::attach(2, stitch_sdk::app::UiPageHandle::from_raw(12));
        assert!(
            core.handle(br#"{"window":2,"action":"closeHistoryPage","payload":{}}"#)
                .is_empty()
        );
        let read_diff = br#"{"window":1,"action":"loadHistoryDiff","payload":{}}"#;
        assert!(core.handle(read_diff).is_empty(), "nothing changed");
        call(&core, "visit", r#"{"url":"https://example.org/"}"#);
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
    fn the_recent_pages_lose_the_one_deleted() {
        let dir = std::env::temp_dir().join(format!("lilo-recent-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let core = Core::open(&dir, |_| {}).unwrap();
        for url in ["https://a.example/", "https://b.example/"] {
            call(&core, "visit", &format!(r#"{{"url":"{url}"}}"#));
        }
        let recent = call(&core, "getRecentHistory", "{}");
        assert!(
            recent.starts_with(r#"{"event":"historyResults""#),
            "{recent}"
        );
        assert!(recent.contains("a.example") && recent.contains("b.example"));
        let left = call(
            &core,
            "deleteHistoryEntry",
            r#"{"url":"https://a.example/","query":""}"#,
        );
        assert!(!left.contains("a.example") && left.contains("b.example"));
        assert_eq!(call(&core, "getRecentHistory", "{}"), left);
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
