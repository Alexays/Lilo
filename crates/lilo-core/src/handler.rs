//! A profile's stores behind one entry point: a `{"action","payload"}` JSON message in, a JSON reply out, read in place
//! with no copy of its strings. Each action that changes a store also tells the change callback, after the lock. So does
//! the log writer, once when the stores stop being saved, `{"saved":false,"error"}`, and once when they are again,
//! `{"saved":true}`.

pub mod app;
mod bookmarks;
mod downloads;
mod favicons;
mod keyed;
mod legacy;
pub mod permissions;
mod sidebar;
pub mod tabs;
pub mod zoom;

use std::collections::{HashMap, HashSet};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use lilo_store::bookmarks::Bookmarks;
use lilo_store::downloads::Downloads;
use lilo_store::favicons::{Favicons, List};
use lilo_store::history::{
    DayRow, Entry, Filter, History, ImportedPage, Period, local_day_start, site_host,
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

/// Hears each change, as JSON.
type Changed = dyn Fn(&[u8]) + Send + Sync;

pub struct Core {
    dir: PathBuf,
    history: Mutex<History>,
    bookmarks: Mutex<Bookmarks>,
    favicons: Mutex<Favicons>,
    tabs: Mutex<Tabs>,
    permissions: Settings,
    extension_settings: Settings,
    user_scripts: Settings,
    zoom: RwLock<Zoom>,
    partitions: zoom::Partitions,
    states: Mutex<States>,
    downloads: Mutex<downloads::Lists>,
    /// The windows whose history page read the history since they last heard it changed: each hears it once.
    history_readers: Mutex<HashSet<u64>>,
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

/// A History page deletion that removed no whole page tells the page itself: no change reaches it otherwise.
fn page_deleted(out: &mut Vec<u8>, changed: &mut Vec<u8>, urls: &[String]) {
    if urls.is_empty() {
        out.extend_from_slice(b"{\"event\":\"historyChanged\"}");
    }
    removed(changed, false, urls);
}

fn day_rows(out: &mut Vec<u8>, request_id: i64, rows: &[DayRow], next_before: Option<i64>) {
    out.extend_from_slice(b"{\"event\":\"historyPage\",\"requestId\":");
    time(out, request_id);
    out.extend_from_slice(b",\"rows\":[");
    for (at, row) in rows.iter().enumerate() {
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
    if let Some(next) = next_before {
        out.extend_from_slice(b",\"nextBefore\":");
        time(out, next);
    }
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
            lilo_store::import::run(
                action,
                message.get("payload").unwrap_or(&Value::Null),
                &mut out,
            )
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
                if [
                    "tabs.", "spaces.", "folders.", "closed.", "archive.", "windows.",
                ]
                .iter()
                .any(|prefix| action.starts_with(prefix))
                    || tabs::SIDEBAR_ACTIONS.contains(&action)
                {
                    let mut tabs = self.tabs.lock().unwrap_or_else(PoisonError::into_inner);
                    let mut favicons = self.favicons.lock().unwrap_or_else(PoisonError::into_inner);
                    let result = tabs::run(&mut tabs, &mut favicons, &message, &mut out, &mut held);
                    drop(favicons);
                    drop(tabs);
                    result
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
                } else if action.starts_with("favicons.") {
                    let mut favicons = self.favicons.lock().unwrap_or_else(PoisonError::into_inner);
                    let result = favicons::run(&mut favicons, window, action, payload, &mut out);
                    drop(favicons);
                    result
                } else if action == "closeHistoryPage" {
                    self.history_readers
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .remove(&window.unwrap_or(0));
                    Ok(())
                } else if action == "history.changed" {
                    // Told on the chrome's thread, where its pages are.
                    let readers = std::mem::take(
                        &mut *self
                            .history_readers
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner),
                    );
                    for reader in readers {
                        crate::chrome::send(reader, b"{\"event\":\"historyChanged\"}");
                    }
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
                    if let ("loadHistoryPage" | "loadHistorySidebar", Some(window)) =
                        (action, window)
                    {
                        self.history_readers
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .insert(window);
                    }
                    let mut history = self.history.lock().unwrap_or_else(PoisonError::into_inner);
                    let result = run(&mut history, action, payload, &mut out, &mut changed);
                    drop(history);
                    result.map(|join| {
                        let Some((list, sites)) = join else { return };
                        let mut favicons =
                            self.favicons.lock().unwrap_or_else(PoisonError::into_inner);
                        out.extend_from_slice(b",\"favicons\":");
                        favicons.join(
                            &mut out,
                            window,
                            list,
                            None,
                            sites.iter().map(String::as_str),
                        );
                        drop(favicons);
                        out.push(b'}');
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
            (self.changed)(&changed);
        }
        for notice in &held {
            (self.changed)(notice);
        }
        out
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
                "searchHistory" => history.search(query, RESULTS, now),
                "getRecentHistory" => history.recent_entries(RESULTS),
                _ => {
                    removed(changed, false, &history.delete_url(url)?);
                    match query.trim() {
                        "" => history.recent_entries(RESULTS),
                        trimmed => history.search(trimmed, RESULTS, now),
                    }
                }
            };
            results(out, query, &found);
            let sites = found.iter().map(|entry| site_host(&entry.url)).collect();
            return Ok(Some((List::HistoryResults, sites)));
        }
        "loadHistoryPage" => {
            let period = match text(payload, "period").unwrap_or_default() {
                "today" => Period::Today,
                "yesterday" => Period::Yesterday,
                "last7Days" => Period::Last7Days,
                "older" => Period::Older,
                _ => Period::All,
            };
            let filter = Filter {
                query: text(payload, "query").unwrap_or_default().to_owned(),
                period,
                host: text(payload, "host").map(str::to_owned),
                opened_from: text(payload, "openedFrom").map(str::to_owned),
            };
            let minimum =
                number(payload.get("minimumRows")).map_or(200, |n| usize::try_from(n).unwrap_or(0));
            let (rows, next) = history.day_rows(
                &filter,
                number(payload.get("before")),
                minimum,
                now,
                local_day_start,
            );
            day_rows(
                out,
                number(payload.get("requestId")).unwrap_or(0),
                &rows,
                next,
            );
            let sites = rows.into_iter().map(|row| row.host).collect();
            return Ok(Some((List::HistoryPage, sites)));
        }
        "loadHistorySidebar" => {
            let sidebar = history.sidebar(now, local_day_start);
            out.extend_from_slice(b"{\"event\":\"historySidebar\",\"today\":");
            json::integer(out, sidebar.today as u64);
            out.extend_from_slice(b",\"yesterday\":");
            json::integer(out, sidebar.yesterday as u64);
            out.extend_from_slice(b",\"last7Days\":");
            json::integer(out, sidebar.last_7_days as u64);
            counts(out, "sites", &sidebar.sites);
            counts(out, "terminals", &sidebar.terminals);
            out.push(b'}');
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
            page_deleted(out, changed, &urls);
        }
        "deleteHistorySite" => {
            let host = text(payload, "host").unwrap_or_default();
            let urls = if host.is_empty() {
                Vec::new()
            } else {
                history.delete_site(host)?
            };
            page_deleted(out, changed, &urls);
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
        // A window that read its page hears of a change once, until it reads again; a closed page hears nothing.
        crate::chrome::lilo_chrome_attach(1, 11);
        crate::chrome::lilo_chrome_attach(2, 12);
        let changed = br#"{"action":"history.changed","payload":{}}"#;
        assert!(
            core.handle(br#"{"window":2,"action":"closeHistoryPage","payload":{}}"#)
                .is_empty()
        );
        assert!(core.handle(changed).is_empty());
        assert!(core.handle(changed).is_empty());
        let heard = (11, r#"{"event":"historyChanged"}"#.to_owned());
        assert_eq!(crate::chrome::take_posted(), std::slice::from_ref(&heard));
        open(1);
        assert!(core.handle(changed).is_empty());
        assert_eq!(crate::chrome::take_posted(), [heard]);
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
        let sidebar = call(&core, "loadHistorySidebar", "{}");
        assert!(
            sidebar.contains(r#""today":1,"#)
                && sidebar.contains(r#""sites":[{"host":"example.com","visits":2}]"#),
            "{sidebar}"
        );

        // A row of another day removes no page: the page hears it from the reply, extensions from no change.
        let page_id = rows[0].get("pageId").and_then(Value::as_str).unwrap();
        let other_day = r#"{"rows":[{"pageId":"PAGE","dayStart":0}]}"#.replace("PAGE", page_id);
        assert_eq!(
            call(&core, "deleteHistoryRows", &other_day),
            r#"{"event":"historyChanged"}"#
        );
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
        assert_eq!(changes.len(), 4, "{changes:?}");
        assert!(changes[0].starts_with(r#"{"visited":{"id":"#));
        assert!(changes[1].contains(r#""visitCount":2,"#));
        assert_eq!(
            changes[2],
            r#"{"removed":{"allHistory":false,"urls":["https://example.com/a"]}}"#
        );
        assert_eq!(changes[3], r#"{"removed":{"allHistory":true,"urls":[]}}"#);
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
