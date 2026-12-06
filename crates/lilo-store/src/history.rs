//! Browsing history: a memory-mapped file of pages, a token index and visits, plus the changes since it was
//! written, logged and held in memory. Visits fold into the next file on a background thread once enough pile
//! up; deletions and imports fold at once. Nothing runs between calls.
//!
//! Log `history-N.log` holds changes after the file of generation N - 1; a file of generation G holds every log
//! up to G, so opening replays only the logs above it.

mod build;
mod snapshot;

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;

use build::{Build, Change};
pub use build::{ImportedPage, MAX_PAGES, MAX_VISITS};
pub use snapshot::site_host;
use snapshot::{Page, Snapshot, tokens};

const FILE: &str = "history";
/// Changes that start a background fold: every search scans those still in memory.
const FOLD_AT: usize = 1024;
const HOUR_MS: i64 = 3_600_000;
const WEEK_MS: f64 = 7.0 * 24.0 * 3_600_000.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: u64,
    pub url: String,
    pub title: String,
    pub host: String,
    /// The terminal whose link last opened the page.
    pub opened_from: Option<String>,
    pub visit_count: u32,
    pub last_visited_ms: i64,
}

impl From<Page<'_>> for Entry {
    fn from(page: Page<'_>) -> Self {
        Self {
            id: page.id,
            url: page.url.to_owned(),
            title: page.title.to_owned(),
            host: page.host.to_owned(),
            opened_from: page.opened_from.map(str::to_owned),
            visit_count: page.visit_count,
            last_visited_ms: page.last_visited_ms,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Period {
    #[default]
    All,
    Today,
    Yesterday,
    Last7Days,
    Older,
}

/// What the History page shows: visits matching every term, of a site, opened from a terminal, in a period.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    pub query: String,
    pub period: Period,
    pub host: Option<String>,
    pub opened_from: Option<String>,
}

/// A History page row: one page on one local day, over the visits the filter keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayRow {
    pub page_id: u64,
    pub url: String,
    pub title: String,
    pub host: String,
    pub last_visit_ms: i64,
    pub visits: u32,
    pub day_start_ms: i64,
}

/// The History page's sidebar: pages visited in each recent period, the top sites and terminals of the last 30 days.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sidebar {
    pub today: usize,
    pub yesterday: usize,
    pub last_7_days: usize,
    pub sites: Vec<(String, u32)>,
    pub terminals: Vec<(String, u32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum PageRef {
    Snapshot(u32),
    Recent(usize),
}

#[derive(Debug)]
struct RecentPage {
    snapshot: Option<u32>,
    entry: Entry,
    tokens: Vec<String>,
}

/// The pages the changes since the file touch, merged with what the file holds of them, and their visits.
#[derive(Debug, Default)]
struct Recent {
    pages: Vec<RecentPage>,
    by_url: HashMap<String, usize>,
    by_snapshot: HashMap<u32, usize>,
    /// Oldest first: page, time, terminal.
    visits: Vec<(usize, i64, Option<String>)>,
}

impl Recent {
    /// The page `url` names, taken from the file if it holds it; a new page numbered `new_id` otherwise, none without one.
    fn page(&mut self, snapshot: &Snapshot, url: &str, new_id: Option<u64>) -> Option<usize> {
        if let Some(&index) = self.by_url.get(url) {
            return Some(index);
        }
        let stored = snapshot.find(url);
        let entry = match stored {
            Some(index) => Entry::from(snapshot.page(index)),
            None => Entry {
                id: new_id?,
                url: url.to_owned(),
                title: String::new(),
                host: site_host(url),
                opened_from: None,
                visit_count: 0,
                last_visited_ms: i64::MIN,
            },
        };
        let index = self.pages.len();
        self.pages.push(RecentPage {
            snapshot: stored,
            tokens: tokens(&entry.url).chain(tokens(&entry.title)).collect(),
            entry,
        });
        self.by_url.insert(url.to_owned(), index);
        if let Some(stored) = stored {
            self.by_snapshot.insert(stored, index);
        }
        Some(index)
    }

    fn apply(&mut self, index: usize, change: &Change) {
        let page = &mut self.pages[index];
        let title = match change {
            Change::Visit {
                title,
                at_ms,
                opened_from,
                ..
            } => {
                page.entry.visit_count += 1;
                page.entry.last_visited_ms = page.entry.last_visited_ms.max(*at_ms);
                if opened_from.is_some() {
                    page.entry.opened_from.clone_from(opened_from);
                }
                self.visits.push((index, *at_ms, opened_from.clone()));
                title
            }
            Change::Title { title, .. } => title,
        };
        if !title.is_empty() && *title != page.entry.title {
            page.entry.title.clone_from(title);
            page.tokens = tokens(&page.entry.url)
                .chain(tokens(&page.entry.title))
                .collect();
        }
    }

    fn replay(&mut self, snapshot: &Snapshot, change: &Change) {
        let new_id = match change {
            Change::Visit { id, .. } => Some(*id),
            Change::Title { .. } => None,
        };
        if let Some(index) = self.page(snapshot, change.url(), new_id) {
            self.apply(index, change);
        }
    }
}

fn matches_terms(tokens: &[String], terms: &[String]) -> bool {
    terms
        .iter()
        .all(|term| tokens.iter().any(|token| token.starts_with(term.as_str())))
}

/// Sorts `items` by `order` and keeps the first `limit`, without sorting the rest.
fn top<T>(items: &mut Vec<T>, limit: usize, order: impl Fn(&T, &T) -> Ordering + Copy) {
    if items.len() > limit {
        items.select_nth_unstable_by(limit, order);
        items.truncate(limit);
    }
    items.sort_unstable_by(order);
}

fn log_path(dir: &Path, number: u64) -> PathBuf {
    dir.join(format!("history-{number}.log"))
}

fn open_log(dir: &Path, number: u64) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path(dir, number))
}

fn remove(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Writes the file of `generation` from `snapshot` as `edit` leaves it, drops the logs it holds, and opens it.
fn fold<R>(
    dir: &Path,
    extra: usize,
    snapshot: &Snapshot,
    generation: u64,
    next_id: u64,
    edit: impl FnOnce(&mut Build<'_>) -> R,
) -> io::Result<(Snapshot, R)> {
    #[cfg(test)]
    let _gate = tests::FOLD_GATE
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut build = Build::new(snapshot, next_id, extra);
    let result = edit(&mut build);
    build.write(&dir.join(FILE), generation)?;
    for number in snapshot.generation() + 1..=generation {
        remove(&log_path(dir, number))?;
    }
    Ok((Snapshot::open(&dir.join(FILE))?, result))
}

/// The start of the local day holding `ms`, in the system's time zone.
#[expect(unsafe_code, reason = "localtime_r and mktime are C calls")]
pub fn local_day_start(ms: i64) -> i64 {
    let seconds: libc::time_t = ms.div_euclid(1000);
    // SAFETY: `tm` is plain data, all zeros a valid value.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers are valid for the call.
    if unsafe { libc::localtime_r(&raw const seconds, &raw mut tm) }.is_null() {
        return ms;
    }
    (tm.tm_hour, tm.tm_min, tm.tm_sec, tm.tm_isdst) = (0, 0, 0, -1);
    // SAFETY: `tm` is valid for the call. Where a day starts in a skipped hour, mktime moves it to the first one that exists.
    let start = unsafe { libc::mktime(&raw mut tm) };
    if start == -1 { ms } else { start * 1000 }
}

#[derive(Debug)]
pub struct History {
    dir: PathBuf,
    snapshot: Arc<Snapshot>,
    /// Every change the file does not hold yet, oldest first, each also in a log.
    changes: Vec<Change>,
    recent: Recent,
    log: File,
    log_number: u64,
    next_id: u64,
    /// The background fold and how many of `changes` it holds.
    fold: Option<(JoinHandle<io::Result<Snapshot>>, usize)>,
}

impl Drop for History {
    fn drop(&mut self) {
        if let Some((thread, _)) = self.fold.take() {
            // Its file is complete or not written at all; either way the logs still hold its changes.
            let _ = thread.join();
        }
    }
}

impl History {
    pub fn open(dir: &Path) -> io::Result<Self> {
        let snapshot = Snapshot::open(&dir.join(FILE))?;
        let generation = snapshot.generation();
        let mut numbers = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            let name = entry?.file_name();
            if let Some(number) = name
                .to_str()
                .and_then(|name| name.strip_prefix("history-"))
                .and_then(|name| name.strip_suffix(".log"))
                .and_then(|number| number.parse::<u64>().ok())
            {
                numbers.push(number);
            }
        }
        numbers.sort_unstable();
        let log_number = numbers
            .last()
            .copied()
            .filter(|&number| number > generation)
            .unwrap_or(generation + 1);
        let mut changes = Vec::new();
        for number in numbers {
            let path = log_path(dir, number);
            if number <= generation {
                remove(&path)?;
                continue;
            }
            let bytes = std::fs::read(&path)?;
            let (logged, valid) = build::decode(&bytes);
            changes.extend(logged);
            if valid < bytes.len() {
                // A record torn by a crash: appending after it would hide every later one.
                OpenOptions::new()
                    .write(true)
                    .open(&path)?
                    .set_len(valid as u64)?;
            }
        }
        let next_id = changes
            .iter()
            .filter_map(|change| match change {
                Change::Visit { id, .. } => Some(id + 1),
                Change::Title { .. } => None,
            })
            .fold(snapshot.next_id().max(1), u64::max);
        let mut recent = Recent::default();
        for change in &changes {
            recent.replay(&snapshot, change);
        }
        Ok(Self {
            log: open_log(dir, log_number)?,
            dir: dir.to_owned(),
            snapshot: Arc::new(snapshot),
            changes,
            recent,
            log_number,
            next_id,
            fold: None,
        })
    }

    /// Takes in a finished background fold; with `wait`, waits for one still running.
    fn settle(&mut self, wait: bool) -> io::Result<()> {
        if !wait
            && !self
                .fold
                .as_ref()
                .is_some_and(|(thread, _)| thread.is_finished())
        {
            return Ok(());
        }
        let Some((thread, folded)) = self.fold.take() else {
            return Ok(());
        };
        let snapshot = thread
            .join()
            .map_err(|_| io::Error::other("the history fold panicked"))??;
        self.install(snapshot, folded);
        Ok(())
    }

    fn install(&mut self, snapshot: Snapshot, folded: usize) {
        self.snapshot = Arc::new(snapshot);
        self.changes.drain(..folded);
        self.recent = Recent::default();
        for change in &self.changes {
            self.recent.replay(&self.snapshot, change);
        }
    }

    /// Starts a new log, so the current one holds exactly what a fold started now takes in.
    fn rotate(&mut self) -> io::Result<u64> {
        self.log = open_log(&self.dir, self.log_number + 1)?;
        self.log_number += 1;
        Ok(self.log_number - 1)
    }

    fn append(&mut self, change: Change) -> io::Result<()> {
        let mut record = Vec::new();
        change.encode(&mut record);
        self.changes.push(change);
        self.log.write_all(&record)?;
        if self.changes.len() < FOLD_AT {
            return Ok(());
        }
        // A visit never waits: the changes queued while a fold runs all go to the next one.
        if self.changes.len() < FOLD_AT || self.fold.is_some() {
            return Ok(());
        }
        let generation = self.rotate()?;
        let (dir, snapshot, changes) = (
            self.dir.clone(),
            Arc::clone(&self.snapshot),
            self.changes.clone(),
        );
        let next_id = self.next_id;
        let folded = changes.len();
        let thread = std::thread::Builder::new()
            .name("lilo-history".into())
            .spawn(move || {
                fold(
                    &dir,
                    changes.len(),
                    &snapshot,
                    generation,
                    next_id,
                    |build| {
                        for change in &changes {
                            build.apply(change);
                        }
                    },
                )
                .map(|(snapshot, ())| snapshot)
            })?;
        self.fold = Some((thread, folded));
        Ok(())
    }

    /// Folds every change, then `edit`, into the next file now.
    fn fold_now<R>(&mut self, edit: impl FnOnce(&mut Build<'_>) -> R) -> io::Result<R> {
        // A background fold that failed left its changes here, which this fold takes in.
        let _ = self.settle(true);
        let generation = self.rotate()?;
        let changes = &self.changes;
        let (snapshot, result) = fold(
            &self.dir,
            changes.len(),
            &self.snapshot,
            generation,
            self.next_id,
            |build| {
                for change in changes {
                    build.apply(change);
                }
                edit(build)
            },
        )?;
        let folded = self.changes.len();
        self.install(snapshot, folded);
        Ok(result)
    }

    /// Records a visit to `url` at `at_ms`, and returns its page as the visit leaves it.
    pub fn record_visit(
        &mut self,
        url: &str,
        title: &str,
        opened_from: Option<&str>,
        at_ms: i64,
    ) -> io::Result<Option<Entry>> {
        let url = url.trim();
        if url.is_empty() {
            return Ok(None);
        }
        // A failed fold keeps its changes, and the next one takes them in.
        let _ = self.settle(false);
        let index = self
            .recent
            .page(&self.snapshot, url, Some(self.next_id))
            .expect("a new id makes a page");
        let id = self.recent.pages[index].entry.id;
        if id == self.next_id {
            self.next_id += 1;
        }
        let change = Change::Visit {
            id,
            url: url.to_owned(),
            title: title.to_owned(),
            at_ms,
            opened_from: opened_from.map(str::to_owned),
        };
        self.recent.apply(index, &change);
        let entry = self.recent.pages[index].entry.clone();
        self.append(change)?;
        Ok(Some(entry))
    }

    /// Gives a page the title it set after its visit, without counting a visit. A page never visited is left out.
    pub fn update_title(&mut self, url: &str, title: &str) -> io::Result<()> {
        let url = url.trim();
        if url.is_empty() || title.is_empty() {
            return Ok(());
        }
        let _ = self.settle(false);
        let Some(index) = self.recent.page(&self.snapshot, url, None) else {
            return Ok(());
        };
        if self.recent.pages[index].entry.title == title {
            return Ok(());
        }
        let change = Change::Title {
            url: url.to_owned(),
            title: title.to_owned(),
        };
        self.recent.apply(index, &change);
        self.append(change)
    }

    /// Merges pages from another browser or an older store; only the newest `MAX_PAGES` are kept.
    pub fn import(&mut self, pages: &[ImportedPage]) -> io::Result<()> {
        self.fold_now(|build| build.import(pages))
    }

    fn overlaid(&self, index: u32) -> bool {
        !self.recent.by_snapshot.is_empty() && self.recent.by_snapshot.contains_key(&index)
    }

    fn reference(&self, index: u32) -> PageRef {
        match self.recent.by_snapshot.get(&index) {
            Some(&recent) => PageRef::Recent(recent),
            None => PageRef::Snapshot(index),
        }
    }

    fn view(&self, page: PageRef) -> Page<'_> {
        match page {
            PageRef::Snapshot(index) => self.snapshot.page(index),
            PageRef::Recent(index) => {
                let entry = &self.recent.pages[index].entry;
                Page {
                    id: entry.id,
                    url: &entry.url,
                    title: &entry.title,
                    host: &entry.host,
                    opened_from: entry.opened_from.as_deref(),
                    visit_count: entry.visit_count,
                    last_visited_ms: entry.last_visited_ms,
                }
            }
        }
    }

    /// Pages matching every term of `query` as a token prefix, best first by frecency: visits divided by one plus the
    /// weeks since the last one. A one-character query lists the most recent pages instead.
    pub fn search(&mut self, query: &str, limit: usize, now_ms: i64) -> Vec<Entry> {
        let query = query.trim();
        match query.chars().count() {
            0 => return Vec::new(),
            1 => return self.recent_entries(limit),
            _ => {}
        }
        let _ = self.settle(false);
        let terms: Vec<String> = tokens(query).collect();
        if terms.is_empty() {
            return Vec::new();
        }
        let rank = |page: Page<'_>, at: PageRef| {
            let weeks = ((now_ms - page.last_visited_ms) as f64 / WEEK_MS).max(0.0);
            (
                f64::from(page.visit_count) / (1.0 + weeks),
                page.last_visited_ms,
                at,
            )
        };
        let order = |a: &(f64, i64, PageRef), b: &(f64, i64, PageRef)| {
            b.0.total_cmp(&a.0).then(b.1.cmp(&a.1))
        };
        let mut ranked: Vec<(f64, i64, PageRef)> = self
            .snapshot
            .matching(&terms)
            .into_iter()
            .map(|index| rank(self.snapshot.page(index), PageRef::Snapshot(index)))
            .collect();
        // Pages changed since the file rank from their merged state below: the best `limit` of the others
        // are among the best `limit` plus as many as those.
        top(&mut ranked, limit + self.recent.by_snapshot.len(), order);
        ranked.retain(|(_, _, page)| match page {
            PageRef::Snapshot(index) => !self.overlaid(*index),
            PageRef::Recent(_) => true,
        });
        for (index, page) in self.recent.pages.iter().enumerate() {
            if matches_terms(&page.tokens, &terms) {
                ranked.push(rank(
                    self.view(PageRef::Recent(index)),
                    PageRef::Recent(index),
                ));
            }
        }
        top(&mut ranked, limit, order);
        ranked
            .into_iter()
            .map(|(_, _, page)| self.view(page).into())
            .collect()
    }

    /// The most recently visited pages, newest first.
    pub fn recent_entries(&mut self, limit: usize) -> Vec<Entry> {
        let _ = self.settle(false);
        let mut entries: Vec<Entry> = (0..self.snapshot.len())
            .filter(|&index| !self.overlaid(index))
            .take(limit)
            .map(|index| self.snapshot.page(index).into())
            .collect();
        entries.extend(self.recent.pages.iter().map(|page| page.entry.clone()));
        top(&mut entries, limit, |a, b| {
            b.last_visited_ms
                .cmp(&a.last_visited_ms)
                .then(a.id.cmp(&b.id))
        });
        entries
    }

    /// Pages last visited within `[start_ms, end_ms]`, newest first, narrowed to those matching every term of
    /// `text` unless it has none (`chrome.history.search`).
    pub fn entries_in(
        &mut self,
        text: &str,
        start_ms: i64,
        end_ms: i64,
        limit: usize,
    ) -> Vec<Entry> {
        let _ = self.settle(false);
        let terms: Vec<String> = tokens(text).collect();
        let in_range = |last: i64| last >= start_ms && last <= end_ms;
        let stored: Vec<u32> = if terms.is_empty() {
            (self.snapshot.first_page_at_or_before(end_ms)..self.snapshot.len())
                .take_while(|&index| self.snapshot.page(index).last_visited_ms >= start_ms)
                .filter(|&index| !self.overlaid(index))
                .take(limit)
                .collect()
        } else {
            self.snapshot
                .matching(&terms)
                .into_iter()
                .filter(|&index| {
                    !self.overlaid(index) && in_range(self.snapshot.page(index).last_visited_ms)
                })
                .take(limit)
                .collect()
        };
        let mut entries: Vec<Entry> = stored
            .into_iter()
            .map(|index| self.snapshot.page(index).into())
            .collect();
        entries.extend(
            self.recent
                .pages
                .iter()
                .filter(|page| {
                    in_range(page.entry.last_visited_ms)
                        && (terms.is_empty() || matches_terms(&page.tokens, &terms))
                })
                .map(|page| page.entry.clone()),
        );
        top(&mut entries, limit, |a, b| {
            b.last_visited_ms
                .cmp(&a.last_visited_ms)
                .then(a.id.cmp(&b.id))
        });
        entries
    }

    /// The most visited pages first, the most recent among equals (`chrome.topSites`).
    pub fn top_visited(&mut self, limit: usize) -> Vec<Entry> {
        let _ = self.settle(false);
        let mut ranked: Vec<(u32, i64, PageRef)> = (0..self.snapshot.len())
            .filter(|&index| !self.overlaid(index))
            .map(PageRef::Snapshot)
            .chain((0..self.recent.pages.len()).map(PageRef::Recent))
            .map(|at| {
                let page = self.view(at);
                (page.visit_count, page.last_visited_ms, at)
            })
            .collect();
        top(&mut ranked, limit, |a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
        ranked
            .into_iter()
            .map(|(_, _, page)| self.view(page).into())
            .collect()
    }

    fn find(&self, url: &str) -> Option<PageRef> {
        match self.recent.by_url.get(url) {
            Some(&index) => Some(PageRef::Recent(index)),
            None => self.snapshot.find(url).map(PageRef::Snapshot),
        }
    }

    pub fn entry(&mut self, url: &str) -> Option<Entry> {
        let _ = self.settle(false);
        self.find(url).map(|page| self.view(page).into())
    }

    /// Whether history holds a page of `https://www.<host>/`, where a typed bare domain goes.
    pub fn knows_www_site(&mut self, host: &str) -> bool {
        let _ = self.settle(false);
        let site = format!("https://www.{}/", host.to_lowercase());
        self.recent
            .pages
            .iter()
            .any(|page| page.entry.url.starts_with(&site))
            || self
                .snapshot
                .holding(&site)
                .into_iter()
                .any(|index| self.snapshot.page(index).url.starts_with(&site))
    }

    /// The times of every visit to `url`, oldest first (`chrome.history.getVisits`).
    pub fn visits(&mut self, url: &str) -> Vec<i64> {
        let _ = self.settle(false);
        let mut times = Vec::new();
        if let Some(stored) = self.snapshot.find(url) {
            times.extend(
                (0..self.snapshot.visit_count())
                    .map(|index| self.snapshot.visit(index))
                    .filter(|visit| visit.page == stored)
                    .map(|visit| visit.at_ms),
            );
        }
        if let Some(&page) = self.recent.by_url.get(url) {
            times.extend(
                self.recent
                    .visits
                    .iter()
                    .filter(|visit| visit.0 == page)
                    .map(|visit| visit.1),
            );
        }
        times.sort_unstable();
        times
    }

    /// Calls `visit` with each visit before `before`, newest first, until it returns false.
    fn walk_visits<'a>(
        &'a self,
        before: Option<i64>,
        mut visit: impl FnMut(PageRef, i64, Option<&'a str>) -> bool,
    ) {
        let end = before.map_or_else(
            || self.snapshot.visit_count(),
            |before| self.snapshot.first_visit_at_or_after(before),
        );
        let mut stored = (0..end)
            .rev()
            .map(|index| self.snapshot.visit(index))
            .peekable();
        // Recorded in call order, which a clock change or an import of older visits can leave unsorted.
        let mut recent: Vec<&(usize, i64, Option<String>)> = self
            .recent
            .visits
            .iter()
            .filter(|visit| before.is_none_or(|before| visit.1 < before))
            .collect();
        recent.sort_by_key(|visit| std::cmp::Reverse(visit.1));
        let mut recent = recent.into_iter().peekable();
        loop {
            let from_recent = match (stored.peek(), recent.peek()) {
                (_, None) => false,
                (None, Some(_)) => true,
                (Some(stored), Some(recent)) => recent.1 >= stored.at_ms,
            };
            let more = if from_recent {
                recent.next().is_some_and(|(page, at, opened_from)| {
                    visit(PageRef::Recent(*page), *at, opened_from.as_deref())
                })
            } else {
                stored.next().is_some_and(|stored| {
                    visit(
                        self.reference(stored.page),
                        stored.at_ms,
                        stored.opened_from,
                    )
                })
            };
            if !more {
                return;
            }
        }
    }

    /// Rows of whole local days, newest first, from `before` (exclusive) down until at least `minimum_rows`, and where
    /// the next batch starts: none once nothing older matches. `day_start` gives the start of a time's local day.
    pub fn day_rows(
        &mut self,
        filter: &Filter,
        before: Option<i64>,
        minimum_rows: usize,
        now_ms: i64,
        day_start: impl Fn(i64) -> i64,
    ) -> (Vec<DayRow>, Option<i64>) {
        let _ = self.settle(false);
        let this = &*self;
        let today = day_start(now_ms);
        let days_ago = |days: usize| (0..days).fold(today, |day, _| day_start(day - 1));
        let (mut lower, mut upper) = (None, before);
        match filter.period {
            Period::All => {}
            Period::Today => lower = Some(today),
            Period::Yesterday => {
                lower = Some(days_ago(1));
                upper = Some(upper.map_or(today, |upper| upper.min(today)));
            }
            Period::Last7Days => lower = Some(days_ago(6)),
            Period::Older => {
                let older = days_ago(6);
                upper = Some(upper.map_or(older, |upper| upper.min(older)));
            }
        }
        let terms: Vec<String> = tokens(&filter.query).collect();
        let matched: Option<Vec<bool>> = (!terms.is_empty()).then(|| {
            let mut matched = vec![false; this.snapshot.len() as usize];
            for index in this.snapshot.matching(&terms) {
                matched[index as usize] = true;
            }
            matched
        });
        let keeps = |page: PageRef| {
            filter
                .host
                .as_ref()
                .is_none_or(|host| this.view(page).host == host)
                && matched.as_ref().is_none_or(|matched| match page {
                    PageRef::Snapshot(index) => matched[index as usize],
                    PageRef::Recent(index) => {
                        matches_terms(&this.recent.pages[index].tokens, &terms)
                    }
                })
        };
        let mut rows: Vec<DayRow> = Vec::new();
        let mut row_of_page: HashMap<PageRef, usize> = HashMap::new();
        let mut day = i64::MAX;
        let mut next = None;
        this.walk_visits(upper, |page, at, opened_from| {
            if lower.is_some_and(|lower| at < lower) {
                return false;
            }
            if filter
                .opened_from
                .as_deref()
                .is_some_and(|wanted| opened_from != Some(wanted))
                || !keeps(page)
            {
                return true;
            }
            if at < day {
                if !rows.is_empty() && rows.len() >= minimum_rows {
                    next = Some(day);
                    return false;
                }
                day = day_start(at);
                row_of_page.clear();
            }
            if let Some(&row) = row_of_page.get(&page) {
                rows[row].visits += 1;
            } else {
                row_of_page.insert(page, rows.len());
                let view = this.view(page);
                rows.push(DayRow {
                    page_id: view.id,
                    url: view.url.to_owned(),
                    title: view.title.to_owned(),
                    host: view.host.to_owned(),
                    last_visit_ms: at,
                    visits: 1,
                    day_start_ms: day,
                });
            }
            true
        });
        (rows, next)
    }

    pub fn sidebar(&mut self, now_ms: i64, day_start: impl Fn(i64) -> i64) -> Sidebar {
        let _ = self.settle(false);
        let this = &*self;
        let today = day_start(now_ms);
        // starts[0] is tomorrow: day d spans [starts[d + 1], starts[d]).
        let mut starts = vec![day_start(today + 30 * HOUR_MS), today];
        while starts.len() < 8 {
            starts.push(day_start(starts[starts.len() - 1] - 1));
        }
        let month_ago = (0..30).fold(today, |day, _| day_start(day - 1));
        let mut per_day: Vec<HashSet<PageRef>> = vec![HashSet::new(); 7];
        let mut sites: HashMap<&str, (u32, i64)> = HashMap::new();
        let mut terminals: HashMap<&str, (u32, i64)> = HashMap::new();
        this.walk_visits(None, |page, at, opened_from| {
            if at < month_ago {
                return false;
            }
            if let Some(day) = (0..7).find(|&day| at >= starts[day + 1] && at < starts[day]) {
                per_day[day].insert(page);
            }
            let host = this.view(page).host;
            if !host.is_empty() {
                sites.entry(host).or_insert((0, at)).0 += 1;
            }
            if let Some(name) = opened_from {
                terminals.entry(name).or_insert((0, at)).0 += 1;
            }
            true
        });
        let mut sites: Vec<(&str, (u32, i64))> = sites.into_iter().collect();
        top(&mut sites, 5, |a, b| {
            b.1.0.cmp(&a.1.0).then(b.1.1.cmp(&a.1.1))
        });
        let mut terminals: Vec<(&str, (u32, i64))> = terminals.into_iter().collect();
        top(&mut terminals, 5, |a, b| b.1.1.cmp(&a.1.1));
        let named = |list: Vec<(&str, (u32, i64))>| -> Vec<(String, u32)> {
            list.into_iter()
                .map(|(name, (visits, _))| (name.to_owned(), visits))
                .collect()
        };
        Sidebar {
            today: per_day[0].len(),
            yesterday: per_day[1].len(),
            last_7_days: per_day.iter().map(HashSet::len).sum(),
            sites: named(sites),
            terminals: named(terminals),
        }
    }

    /// Pages held and the bytes their file and logs take.
    pub fn usage(&mut self) -> (usize, u64) {
        let _ = self.settle(false);
        let added = self
            .recent
            .pages
            .iter()
            .filter(|page| page.snapshot.is_none())
            .count();
        let logs: u64 = (self.snapshot.generation() + 1..=self.log_number)
            .filter_map(|number| std::fs::metadata(log_path(&self.dir, number)).ok())
            .map(|metadata| metadata.len())
            .sum();
        (
            self.snapshot.len() as usize + added,
            self.snapshot.file_len() + logs,
        )
    }

    /// Deletes the page at `url` with its visits. Returns its URL when it was there.
    pub fn delete_url(&mut self, url: &str) -> io::Result<Vec<String>> {
        if self.entry(url).is_none() {
            return Ok(Vec::new());
        }
        self.fold_now(|build| build.drop_pages(|page| page.url == url))
    }

    pub fn clear_all(&mut self) -> io::Result<()> {
        self.fold_now(|build| {
            build.drop_pages(|_| true);
        })
    }

    /// Deletes the visits in `[start_ms, end_ms]` (`chrome.history.deleteRange`): a page also visited outside it stays
    /// with its other visits. Returns the URLs of the pages removed entirely.
    pub fn delete_range(&mut self, start_ms: i64, end_ms: i64) -> io::Result<Vec<String>> {
        if start_ms > end_ms {
            return Ok(Vec::new());
        }
        self.fold_now(|build| {
            build.drop_visits(|_, visit| visit.at_ms >= start_ms && visit.at_ms <= end_ms)
        })
    }

    /// Deletes what History page rows stand for: each page's visits on that row's local day, only those opened from
    /// `opened_from` when given. Returns the URLs of the pages removed entirely.
    pub fn delete_day_rows(
        &mut self,
        rows: &[(u64, i64)],
        opened_from: Option<&str>,
        day_start: impl Fn(i64) -> i64,
    ) -> io::Result<Vec<String>> {
        let mut days: HashMap<u64, Vec<(i64, i64)>> = HashMap::new();
        for &(page, start) in rows {
            // The next day's start, not 24 hours on: where DST starts at midnight, a day starts at 01:00.
            days.entry(page)
                .or_default()
                .push((start, day_start(start + 30 * HOUR_MS)));
        }
        self.fold_now(|build| {
            build.drop_visits(|page, visit| {
                opened_from.is_none_or(|wanted| visit.opened_from.as_deref() == Some(wanted))
                    && days.get(&page.id).is_some_and(|days| {
                        days.iter()
                            .any(|&(start, end)| visit.at_ms >= start && visit.at_ms < end)
                    })
            })
        })
    }

    /// Deletes every page of a site (`site_host`), with their visits. Returns their URLs.
    pub fn delete_site(&mut self, host: &str) -> io::Result<Vec<String>> {
        self.fold_now(|build| build.drop_pages(|page| site_host(&page.url) == host))
    }

    /// Waits for a background fold, so a test sees the file it writes.
    #[cfg(test)]
    fn wait(&mut self) {
        self.settle(true).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Held by a test to keep folds from finishing.
    pub(super) static FOLD_GATE: std::sync::RwLock<()> = std::sync::RwLock::new(());

    const DAY: i64 = 86_400_000;
    const WEEK: i64 = 7 * DAY;

    fn utc_day(ms: i64) -> i64 {
        ms - ms.rem_euclid(DAY)
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lilo-history-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn urls(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|entry| entry.url.as_str()).collect()
    }

    fn visit(history: &mut History, url: &str, title: &str, at: i64) {
        history.record_visit(url, title, None, at).unwrap();
    }

    fn imported(url: &str, title: &str, visit_count: u32, last: i64) -> ImportedPage {
        ImportedPage {
            url: url.into(),
            title: title.into(),
            visit_count,
            last_visited_ms: last,
            opened_from: None,
            visits: vec![(last, None)],
        }
    }

    #[test]
    fn search_matches_every_term_as_a_token_prefix_and_ranks_by_frecency() {
        let dir = temp_dir("search");
        let mut history = History::open(&dir).unwrap();
        history
            .import(&[
                imported(
                    "https://example.com/rust/book",
                    "The Rust Book",
                    10,
                    10 * WEEK,
                ),
                imported("https://example.org/rusty", "Rusty hinges", 50, 0),
                imported("https://example.net/go", "Go tour", 100, 10 * WEEK),
            ])
            .unwrap();
        let now = 10 * WEEK;
        assert_eq!(
            urls(&history.search("rust", 10, now)),
            ["https://example.com/rust/book", "https://example.org/rusty"]
        );
        assert_eq!(
            urls(&history.search("RUST book", 10, now)),
            ["https://example.com/rust/book"]
        );
        assert_eq!(
            urls(&history.search("example", 10, now)),
            [
                "https://example.net/go",
                "https://example.com/rust/book",
                "https://example.org/rusty"
            ]
        );
        assert!(history.search("python", 10, now).is_empty());
        assert!(history.search("  ", 10, now).is_empty());
        assert_eq!(history.search("example", 1, now).len(), 1);
        assert_eq!(
            urls(&history.search("e", 10, now)),
            [
                "https://example.com/rust/book",
                "https://example.net/go",
                "https://example.org/rusty"
            ]
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn visits_since_the_file_merge_into_its_pages_before_and_after_a_fold() {
        let dir = temp_dir("merge");
        let mut history = History::open(&dir).unwrap();
        history
            .import(&[
                imported("https://a.example/", "alpha old", 5, 0),
                imported("https://b.example/", "alpha beta", 3, 0),
            ])
            .unwrap();
        // b passes a in memory, and its new title replaces the one the file indexes.
        for at in 1..=4 {
            visit(&mut history, "https://b.example/", "", at);
        }
        history.update_title("https://b.example/", "gamma").unwrap();
        visit(&mut history, "https://c.example/", "alpha new", 5);
        let check = |history: &mut History| {
            let found = history.search("alpha", 10, 10);
            assert_eq!(urls(&found), ["https://a.example/", "https://c.example/"]);
            let found = history.search("gamma", 10, 10);
            assert_eq!(urls(&found), ["https://b.example/"]);
            assert_eq!(found[0].visit_count, 7);
            assert!(history.search("beta", 10, 10).is_empty());
            assert_eq!(
                urls(&history.search("example", 10, 10)),
                [
                    "https://b.example/",
                    "https://a.example/",
                    "https://c.example/"
                ]
            );
        };
        check(&mut history);
        // Enough visits to fold in the background, more while it runs; then a reopen replays only the logs left.
        for at in 0..i64::try_from(FOLD_AT).unwrap() {
            visit(
                &mut history,
                &format!("https://filler.example/{at}"),
                "filler",
                -1_000_000 + at,
            );
        }
        for at in 6..=9 {
            visit(&mut history, "https://a.example/", "", at);
        }
        history.wait();
        assert_eq!(
            history.changes.len(),
            10,
            "the fold took in the changes before it"
        );
        let a = history.entry("https://a.example/").unwrap();
        assert_eq!((a.visit_count, a.last_visited_ms), (9, 9));
        assert_eq!(history.search("alpha", 10, 10)[0].url, "https://a.example/");
        assert_eq!(history.search("filler", 2000, 10).len(), FOLD_AT);
        drop(history);
        let mut history = History::open(&dir).unwrap();
        assert_eq!(history.entry("https://a.example/").unwrap().visit_count, 9);
        assert_eq!(history.entry("https://b.example/").unwrap().visit_count, 7);
        assert_eq!(history.search("gamma", 10, 10).len(), 1);
        assert_eq!(history.search("filler", 2000, 10).len(), FOLD_AT);
        assert_eq!(history.visits("https://b.example/"), [0, 1, 2, 3, 4]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_burst_of_visits_never_waits_and_the_next_fold_takes_every_change_queued() {
        let dir = temp_dir("burst");
        let mut history = History::open(&dir).unwrap();
        let visits = 10 * FOLD_AT;
        let held = FOLD_GATE.write().unwrap();
        let (recorded, returned) = std::sync::mpsc::channel();
        let recorder = std::thread::spawn(move || {
            for at in 0..i64::try_from(visits).unwrap() {
                visit(
                    &mut history,
                    &format!("https://burst.example/{at}"),
                    "burst",
                    at,
                );
            }
            recorded.send(()).unwrap();
            history
        });
        // Only a hang guard: a record that waited for the held fold would never return.
        returned
            .recv_timeout(std::time::Duration::from_mins(10))
            .expect("every record returns while the fold is held");
        let mut history = recorder.join().unwrap();
        assert_eq!(
            history.fold.as_ref().map(|(_, folded)| *folded),
            Some(FOLD_AT)
        );
        assert_eq!(history.changes.len(), visits);
        drop(held);
        history.wait();
        visit(&mut history, "https://burst.example/last", "burst", 0);
        let queued = visits - FOLD_AT + 1;
        assert_eq!(
            history.fold.as_ref().map(|(_, folded)| *folded),
            Some(queued)
        );
        history.wait();
        assert!(history.changes.is_empty());
        assert_eq!(history.usage().0, visits + 1);
        assert_eq!(history.search("burst", 2 * visits, 0).len(), visits + 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_reopen_replays_the_log_and_drops_a_torn_record() {
        let dir = temp_dir("reopen");
        let mut history = History::open(&dir).unwrap();
        let first = history
            .record_visit(" https://a.example/ ", "A", Some("repo"), 1)
            .unwrap()
            .unwrap();
        assert_eq!(
            (first.url.as_str(), first.host.as_str()),
            ("https://a.example/", "a.example")
        );
        assert!(history.record_visit("  ", "", None, 1).unwrap().is_none());
        visit(&mut history, "https://b.example/", "B", 2);
        drop(history);
        let log = log_path(&dir, 1);
        let mut bytes = std::fs::read(&log).unwrap();
        bytes.extend_from_slice(&[1, 0, 0]);
        std::fs::write(&log, &bytes).unwrap();
        let mut history = History::open(&dir).unwrap();
        visit(&mut history, "https://c.example/", "C", 3);
        let b = history
            .record_visit("https://b.example/", "", None, 4)
            .unwrap()
            .unwrap();
        assert_ne!(b.id, first.id);
        drop(history);
        let mut history = History::open(&dir).unwrap();
        assert_eq!(
            urls(&history.recent_entries(10)),
            [
                "https://b.example/",
                "https://c.example/",
                "https://a.example/"
            ]
        );
        let a = history.entry("https://a.example/").unwrap();
        assert_eq!(
            (a.id, a.title.as_str(), a.opened_from.as_deref()),
            (first.id, "A", Some("repo"))
        );
        assert_eq!(history.entry("https://b.example/").unwrap().id, b.id);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn deletions_remove_pages_or_fall_back_to_their_remaining_visits() {
        let dir = temp_dir("delete");
        let mut history = History::open(&dir).unwrap();
        history
            .record_visit("https://a.example/", "A", Some("repo"), 10)
            .unwrap();
        visit(&mut history, "https://a.example/", "", 20);
        visit(&mut history, "https://b.example/", "B", 15);
        visit(&mut history, "https://www.c.example/x", "C", 30);
        visit(&mut history, "https://c.example/y", "C", 31);
        assert_eq!(
            history.delete_range(15, 25).unwrap(),
            ["https://b.example/"]
        );
        let a = history.entry("https://a.example/").unwrap();
        assert_eq!(
            (a.visit_count, a.last_visited_ms, a.opened_from.as_deref()),
            (1, 10, Some("repo"))
        );
        assert!(history.delete_range(5, 1).unwrap().is_empty());
        let mut removed = history.delete_site("c.example").unwrap();
        removed.sort();
        assert_eq!(removed, ["https://c.example/y", "https://www.c.example/x"]);
        assert!(
            history
                .delete_url("https://none.example/")
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            history.delete_url("https://a.example/").unwrap(),
            ["https://a.example/"]
        );
        assert!(history.recent_entries(10).is_empty());
        visit(&mut history, "https://d.example/", "D", 40);
        history.clear_all().unwrap();
        assert!(history.recent_entries(10).is_empty());
        drop(history);
        assert!(History::open(&dir).unwrap().recent_entries(10).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn day_rows_page_through_whole_days_with_filters_and_delete_by_row() {
        let dir = temp_dir("days");
        let mut history = History::open(&dir).unwrap();
        let now = 10 * DAY + 12 * HOUR_MS;
        history
            .record_visit(
                "https://a.example/",
                "Alpha",
                Some("repo"),
                10 * DAY + HOUR_MS,
            )
            .unwrap();
        visit(
            &mut history,
            "https://a.example/",
            "",
            10 * DAY + 2 * HOUR_MS,
        );
        visit(
            &mut history,
            "https://b.example/",
            "Beta",
            10 * DAY + 3 * HOUR_MS,
        );
        visit(&mut history, "https://a.example/", "", 9 * DAY + HOUR_MS);
        visit(&mut history, "https://b.example/", "", 2 * DAY);
        let all = Filter::default();
        let (rows, next) = history.day_rows(&all, None, 1, now, utc_day);
        assert_eq!(
            rows.iter()
                .map(|r| (r.url.as_str(), r.visits, r.day_start_ms))
                .collect::<Vec<_>>(),
            [
                ("https://b.example/", 1, 10 * DAY),
                ("https://a.example/", 2, 10 * DAY)
            ]
        );
        assert_eq!(rows[1].last_visit_ms, 10 * DAY + 2 * HOUR_MS);
        assert_eq!(next, Some(10 * DAY));
        let (rows, next) = history.day_rows(&all, next, 1, now, utc_day);
        assert_eq!(
            (rows.len(), rows[0].day_start_ms, next),
            (1, 9 * DAY, Some(9 * DAY))
        );
        let (rows, next) = history.day_rows(&all, next, 1, now, utc_day);
        assert_eq!((rows.len(), rows[0].day_start_ms, next), (1, 2 * DAY, None));
        let filtered = |filter: Filter, history: &mut History| {
            history
                .day_rows(&filter, None, 100, now, utc_day)
                .0
                .iter()
                .map(|r| (r.url.clone(), r.visits))
                .collect::<Vec<_>>()
        };
        let row = |url: &str, visits| (url.to_owned(), visits);
        assert_eq!(
            filtered(
                Filter {
                    query: "alp".into(),
                    ..Filter::default()
                },
                &mut history
            ),
            [row("https://a.example/", 2), row("https://a.example/", 1)]
        );
        assert_eq!(
            filtered(
                Filter {
                    opened_from: Some("repo".into()),
                    ..Filter::default()
                },
                &mut history
            ),
            [row("https://a.example/", 1)]
        );
        assert_eq!(
            filtered(
                Filter {
                    host: Some("b.example".into()),
                    ..Filter::default()
                },
                &mut history
            ),
            [row("https://b.example/", 1), row("https://b.example/", 1)]
        );
        assert_eq!(
            filtered(
                Filter {
                    period: Period::Yesterday,
                    ..Filter::default()
                },
                &mut history
            ),
            [row("https://a.example/", 1)]
        );
        assert_eq!(
            filtered(
                Filter {
                    period: Period::Older,
                    ..Filter::default()
                },
                &mut history
            ),
            [row("https://b.example/", 1)]
        );
        assert_eq!(
            filtered(
                Filter {
                    period: Period::Today,
                    ..Filter::default()
                },
                &mut history
            )
            .len(),
            2
        );

        let sidebar = history.sidebar(now, utc_day);
        assert_eq!(
            (sidebar.today, sidebar.yesterday, sidebar.last_7_days),
            (2, 1, 3)
        );
        assert_eq!(
            sidebar.sites,
            [("a.example".to_owned(), 3), ("b.example".to_owned(), 2)]
        );
        assert_eq!(sidebar.terminals, [("repo".to_owned(), 1)]);

        let a = history.entry("https://a.example/").unwrap().id;
        assert!(
            history
                .delete_day_rows(&[(a, 10 * DAY)], Some("other"), utc_day)
                .unwrap()
                .is_empty()
        );
        assert!(
            history
                .delete_day_rows(&[(a, 10 * DAY)], None, utc_day)
                .unwrap()
                .is_empty()
        );
        let left = history.entry("https://a.example/").unwrap();
        assert_eq!(
            (left.visit_count, left.last_visited_ms, left.opened_from),
            (1, 9 * DAY + HOUR_MS, None)
        );
        assert_eq!(
            history
                .delete_day_rows(&[(a, 9 * DAY)], None, utc_day)
                .unwrap(),
            ["https://a.example/"]
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn chrome_queries_read_ranges_counts_visits_and_sites() {
        let dir = temp_dir("chrome");
        let mut history = History::open(&dir).unwrap();
        history
            .import(&[imported("https://www.old.example/page", "Old news", 9, 100)])
            .unwrap();
        visit(&mut history, "https://new.example/", "New news", 200);
        visit(&mut history, "https://new.example/", "", 300);
        visit(&mut history, "https://other.example/", "Other", 250);
        assert_eq!(
            urls(&history.entries_in("", 0, 1000, 10)),
            [
                "https://new.example/",
                "https://other.example/",
                "https://www.old.example/page"
            ]
        );
        assert_eq!(
            urls(&history.entries_in("", 150, 260, 10)),
            ["https://other.example/"]
        );
        assert_eq!(
            urls(&history.entries_in("news", 0, 1000, 10)),
            ["https://new.example/", "https://www.old.example/page"]
        );
        assert_eq!(
            urls(&history.entries_in("news", 0, 1000, 1)),
            ["https://new.example/"]
        );
        assert_eq!(
            urls(&history.top_visited(2)),
            ["https://www.old.example/page", "https://new.example/"]
        );
        assert_eq!(history.visits("https://new.example/"), [200, 300]);
        assert!(history.visits("https://none.example/").is_empty());
        assert!(history.knows_www_site("OLD.example"));
        assert!(!history.knows_www_site("new.example"));
        visit(&mut history, "https://www.new.example/", "", 400);
        assert!(history.knows_www_site("new.example"));
        assert_eq!(history.usage().0, 4);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn imports_merge_once_and_the_caps_keep_the_newest() {
        let dir = temp_dir("import");
        let mut history = History::open(&dir).unwrap();
        visit(&mut history, "https://a.example/", "Mine", 50);
        let page = imported("https://a.example/", "", 4, 10);
        history.import(std::slice::from_ref(&page)).unwrap();
        history.import(&[page]).unwrap();
        let a = history.entry("https://a.example/").unwrap();
        assert_eq!(
            (a.visit_count, a.last_visited_ms, a.title.as_str()),
            (4, 50, "Mine")
        );
        assert_eq!(history.visits("https://a.example/"), [10, 50]);

        let pages: Vec<ImportedPage> = (0..=i64::try_from(MAX_PAGES).unwrap())
            .map(|at| imported(&format!("https://p.example/{at}"), "", 1, 100 + at))
            .collect();
        history.import(&pages).unwrap();
        assert_eq!(history.usage().0, MAX_PAGES);
        assert!(history.entry("https://a.example/").is_none());
        assert!(history.entry("https://p.example/0").is_none());
        let many = ImportedPage {
            visits: (0..i64::try_from(MAX_VISITS).unwrap())
                .map(|at| (1_000_000 + at, None))
                .collect(),
            ..imported("https://busy.example/", "", 1, 2_000_000)
        };
        history.import(&[many]).unwrap();
        let newest = format!("https://p.example/{MAX_PAGES}");
        assert!(
            history.entry(&newest).is_none(),
            "its only visit fell off the journal"
        );
        assert_eq!(history.visits("https://busy.example/").len(), MAX_VISITS);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn local_days_start_at_a_local_midnight_on_or_before_the_time() {
        let now = 1_800_000_000_123;
        let start = local_day_start(now);
        assert!(start <= now && now - start < 25 * HOUR_MS);
        assert_eq!(local_day_start(start), start);
        assert_eq!(
            local_day_start(start - 1),
            local_day_start(start - 12 * HOUR_MS)
        );
    }
}
