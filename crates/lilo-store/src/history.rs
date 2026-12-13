//! Browsing history: memory-mapped runs, each holding pages, a token index and visits, plus the changes since the
//! newest one, logged and held in memory. Every `FOLD_AT` changes flush on a background thread into a run of their
//! own, while another merges the newer runs up to twice their size, LSM style, streaming the runs' sorted sections: a
//! merge rewrites a tier, never the history. Past the caps' slack a merge takes every run and evicts; deletions and
//! imports rebuild every run at once. Nothing runs between calls.
//!
//! Run `history-A-B.run` holds logs A to B, and log `history-N.log` the changes in between. Opening keeps the widest
//! runs, drops the runs and logs they hold, and replays the logs above them.

mod build;
mod snapshot;

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;

use build::{Build, Change};
pub use build::{ImportedPage, MAX_PAGES, MAX_VISITS};
pub use snapshot::site_host;
use snapshot::{Page, Snapshot, tokens};

use crate::log::Log;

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
    /// The oldest day shown: no row before it.
    pub since: Option<i64>,
}

/// A History page row: one page on one local day, over the visits the filter keeps.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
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

/// A page of a run, maybe one a newer run or the changes hold a later state of, or of the changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum PageRef {
    Run(usize, u32),
    Recent(usize),
}

/// A run file. A page a newer run also holds has its state there, and its visits split between them.
#[derive(Debug, Clone)]
struct Run {
    file: Arc<Snapshot>,
    first: u64,
    last: u64,
    /// The pages a newer run holds.
    shadowed: Vec<bool>,
}

/// Marks in `older` the pages `newer` holds.
fn shadow(older: &mut [Run], newer: &Snapshot) {
    for index in 0..newer.len() {
        let id = newer.page(index).id;
        for run in &mut *older {
            if let Some(page) = run.file.by_id(id) {
                run.shadowed[page as usize] = true;
            }
        }
    }
}

#[derive(Debug)]
struct RecentPage {
    /// Whether a run holds the page.
    stored: bool,
    entry: Entry,
    /// The tokens of its URL and title, space separated.
    tokens: String,
}

/// The pages the changes since the runs touch, merged with what the runs hold of them, and their visits.
#[derive(Debug, Default)]
struct Recent {
    pages: Vec<RecentPage>,
    by_url: HashMap<String, usize>,
    by_id: HashMap<u64, usize>,
    /// Oldest first: page, time, terminal.
    visits: Vec<(usize, i64, Option<String>)>,
}

impl Recent {
    /// The page `url` names, taken from the runs if they hold it; a new page numbered `new_id` otherwise, none without one.
    fn page(&mut self, runs: &[Run], url: &str, new_id: Option<u64>) -> Option<usize> {
        if let Some(&index) = self.by_url.get(url) {
            return Some(index);
        }
        let stored = runs
            .iter()
            .rev()
            .find_map(|run| run.file.find(url).map(|index| run.file.page(index)));
        let entry = match stored {
            Some(page) => Entry::from(page),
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
        self.by_url.insert(url.to_owned(), index);
        self.by_id.insert(entry.id, index);
        self.pages.push(RecentPage {
            stored: stored.is_some(),
            tokens: page_tokens(&entry),
            entry,
        });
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
            page.tokens = page_tokens(&page.entry);
        }
    }

    fn replay(&mut self, runs: &[Run], change: &Change) {
        let new_id = match change {
            Change::Visit { id, .. } => Some(*id),
            Change::Title { .. } => None,
        };
        if let Some(index) = self.page(runs, change.url(), new_id) {
            self.apply(index, change);
        }
    }
}

fn page_tokens(entry: &Entry) -> String {
    let mut all = String::with_capacity(entry.url.len() + entry.title.len() + 1);
    for token in tokens(&entry.url).chain(tokens(&entry.title)) {
        if !all.is_empty() {
            all.push(' ');
        }
        all.push_str(&token);
    }
    all
}

fn matches_terms(tokens: &str, terms: &[String]) -> bool {
    terms.iter().all(|term| {
        tokens
            .split(' ')
            .any(|token| token.starts_with(term.as_str()))
    })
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

fn run_path(dir: &Path, first: u64, last: u64) -> PathBuf {
    dir.join(format!("history-{first}-{last}.run"))
}

fn remove(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Writes `runs[from..]` and what `edit` applies as one run holding the logs up to `last_log`, then drops the runs
/// and logs it holds. A page only the older runs hold comes in with its state. Only a fold of every run applies the caps.
fn build_run<R>(
    dir: &Path,
    runs: &[Run],
    from: usize,
    last_log: u64,
    next_id: u64,
    extra: usize,
    edit: impl FnOnce(&mut Build<'_>) -> R,
) -> io::Result<(Run, R)> {
    let folded = runs.last().map_or(0, |run| run.last);
    let first = runs.get(from).map_or(folded + 1, |run| run.first);
    let path = run_path(dir, first, last_log);
    let merged = runs[from..].iter().rev().map(|run| &*run.file).collect();
    let kept = runs[..from].iter().rev().map(|run| &*run.file).collect();
    let mut build = Build::new(merged, kept, next_id, extra);
    let result = edit(&mut build);
    build.write(&path, last_log)?;
    for run in &runs[from..] {
        remove(&run_path(dir, run.first, run.last))?;
    }
    for number in folded + 1..=last_log {
        remove(&log_path(dir, number))?;
    }
    Ok((open_run(&path, first, last_log)?, result))
}

/// Merges `runs` into one in a streaming pass, then drops them. A merge of every run applies the caps.
fn merge_runs(dir: &Path, runs: &[Run], cap: bool) -> io::Result<(Run, usize)> {
    let (first, last) = (runs[0].first, runs[runs.len() - 1].last);
    let path = run_path(dir, first, last);
    let files: Vec<&Snapshot> = runs.iter().map(|run| &*run.file).collect();
    let allocated = snapshot::merge(&path, last, &files, cap)?;
    for run in runs {
        // A lone run merged for the caps is replaced in place.
        if (run.first, run.last) != (first, last) {
            remove(&run_path(dir, run.first, run.last))?;
        }
    }
    Ok((open_run(&path, first, last)?, allocated))
}

fn open_run(path: &Path, first: u64, last: u64) -> io::Result<Run> {
    let file = Snapshot::open(path)?;
    Ok(Run {
        shadowed: vec![false; file.len() as usize],
        file: Arc::new(file),
        first,
        last,
    })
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

/// A background flush and the changes it writes.
type Flush = (JoinHandle<io::Result<Run>>, Arc<Vec<Change>>);
/// A background merge, the bytes its buffers took, and the runs it replaces.
type Merge = (JoinHandle<io::Result<(Run, usize)>>, Range<usize>);

#[derive(Debug)]
pub struct History {
    dir: PathBuf,
    /// Oldest first.
    runs: Vec<Run>,
    /// Every change the runs and a running flush do not hold yet, oldest first, each also in a log.
    changes: Vec<Change>,
    recent: Recent,
    log: Log,
    log_number: u64,
    next_id: u64,
    flush: Option<Flush>,
    merge: Option<Merge>,
    /// The bytes of each run written.
    #[cfg(test)]
    written: Vec<u64>,
    /// Per merge, the pages it read and the bytes its buffers took.
    #[cfg(test)]
    merged: Vec<(usize, usize)>,
}

impl Drop for History {
    fn drop(&mut self) {
        // A run is complete or not written at all; either way the logs and the runs it merges still hold it all.
        if let Some((thread, _)) = self.flush.take() {
            let _ = thread.join();
        }
        if let Some((thread, _)) = self.merge.take() {
            let _ = thread.join();
        }
    }
}

impl History {
    pub fn open(dir: &Path) -> io::Result<Self> {
        let mut numbers = Vec::new();
        let mut ranges = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            let name = entry?.file_name();
            let Some(name) = name.to_str().and_then(|name| name.strip_prefix("history-")) else {
                continue;
            };
            if let Some(number) = name
                .strip_suffix(".log")
                .and_then(|number| number.parse::<u64>().ok())
            {
                numbers.push(number);
            } else if let Some(range) = name
                .strip_suffix(".run")
                .and_then(|range| range.split_once('-'))
                .and_then(|(first, last)| {
                    Some((first.parse::<u64>().ok()?, last.parse::<u64>().ok()?))
                })
            {
                ranges.push(range);
            } else if [".part", ".runs", ".postings", ".strings"]
                .iter()
                .any(|spill| name.ends_with(spill))
            {
                // Left by a fold a crash cut short.
                remove(&dir.join(format!("history-{name}")))?;
            }
        }
        // A crash between a fold's write and its cleanup leaves the runs it merged inside the one it wrote.
        ranges.sort_unstable_by_key(|&(first, last)| (first, std::cmp::Reverse(last)));
        let mut runs: Vec<Run> = Vec::new();
        for (first, last) in ranges {
            let path = run_path(dir, first, last);
            if runs.last().is_some_and(|run| last <= run.last) {
                remove(&path)?;
                continue;
            }
            runs.push(open_run(&path, first, last)?);
        }
        for newer in 1..runs.len() {
            let (older, newer) = runs.split_at_mut(newer);
            shadow(older, &newer[0].file);
        }
        let folded = runs.last().map_or(0, |run| run.last);
        numbers.sort_unstable();
        let log_number = numbers
            .last()
            .copied()
            .filter(|&number| number > folded)
            .unwrap_or(folded + 1);
        let mut changes = Vec::new();
        let mut log_len = 0;
        for number in numbers {
            let path = log_path(dir, number);
            if number <= folded {
                remove(&path)?;
                continue;
            }
            let bytes = std::fs::read(&path)?;
            let (logged, valid) = build::decode(&bytes);
            changes.extend(logged);
            // A record torn by a crash ends the log: its writer cuts it off before appending.
            if number == log_number {
                log_len = valid as u64;
            }
        }
        let next_id = changes
            .iter()
            .filter_map(|change| match change {
                Change::Visit { id, .. } => Some(id + 1),
                Change::Title { .. } => None,
            })
            .chain(runs.iter().map(|run| run.file.next_id()))
            .fold(1, u64::max);
        let mut recent = Recent::default();
        for change in &changes {
            recent.replay(&runs, change);
        }
        let mut history = Self {
            log: Log::new(log_path(dir, log_number), log_len),
            dir: dir.to_owned(),
            runs,
            changes,
            recent,
            log_number,
            next_id,
            flush: None,
            merge: None,
            #[cfg(test)]
            written: Vec::new(),
            #[cfg(test)]
            merged: Vec::new(),
        };
        // The logs a burst left would otherwise wait for the next visit, and every search scans them.
        if !history.changes.is_empty() {
            history.start_flush()?;
        }
        history.start_merge()?;
        Ok(history)
    }

    /// Takes in finished background work, then starts a merge if one is due; with `wait`, waits for what runs.
    fn settle(&mut self, wait: bool) -> io::Result<()> {
        let (mut result, mut installed) = (Ok(()), false);
        if self
            .flush
            .as_ref()
            .is_some_and(|(thread, _)| wait || thread.is_finished())
        {
            let (thread, batch) = self.flush.take().expect("a flush");
            match thread
                .join()
                .unwrap_or_else(|_| Err(io::Error::other("the history flush panicked")))
            {
                Ok(run) => {
                    self.install(run);
                    installed = true;
                }
                Err(error) => {
                    // The next flush takes them in.
                    let mut changes = Arc::unwrap_or_clone(batch);
                    changes.append(&mut self.changes);
                    self.changes = changes;
                    result = Err(error);
                }
            }
        }
        if self
            .merge
            .as_ref()
            .is_some_and(|(thread, _)| wait || thread.is_finished())
        {
            let (thread, replaced) = self.merge.take().expect("a merge");
            match thread
                .join()
                .unwrap_or_else(|_| Err(io::Error::other("the history merge panicked")))
            {
                Ok((mut run, allocated)) => {
                    #[cfg(test)]
                    {
                        let pages = self.runs[replaced.clone()].iter();
                        self.merged
                            .push((pages.map(|run| run.file.len() as usize).sum(), allocated));
                        self.written.push(run.file.file_len());
                    }
                    #[cfg(not(test))]
                    let _ = allocated;
                    // The runs flushed meanwhile hold later states of its pages.
                    let newer = self.runs.split_off(replaced.end);
                    for later in &newer {
                        shadow(std::slice::from_mut(&mut run), &later.file);
                    }
                    self.runs.truncate(replaced.start);
                    self.runs.push(run);
                    self.runs.extend(newer);
                    installed = true;
                }
                // Its runs stay as they are.
                Err(error) => result = Err(error),
            }
        }
        result?;
        if installed {
            self.start_merge()?;
        }
        Ok(())
    }

    /// Takes in a run that holds every change but `changes`, newer than every other run.
    fn install(&mut self, run: Run) {
        #[cfg(test)]
        self.written.push(run.file.file_len());
        // An import numbers the pages it adds.
        self.next_id = self.next_id.max(run.file.next_id());
        shadow(&mut self.runs, &run.file);
        // The overlay already holds the state of the pages the changes left touch, and their visits are its last ones.
        let old = std::mem::take(&mut self.recent);
        for change in &self.changes {
            let url = change.url();
            if self.recent.by_url.contains_key(url) {
                continue;
            }
            let page = &old.pages[old.by_url[url]];
            let index = self.recent.pages.len();
            self.recent.by_url.insert(url.to_owned(), index);
            self.recent.by_id.insert(page.entry.id, index);
            self.recent.pages.push(RecentPage {
                stored: page.stored || run.file.find(url).is_some(),
                entry: page.entry.clone(),
                tokens: page.tokens.clone(),
            });
        }
        let visits = self
            .changes
            .iter()
            .filter(|change| matches!(change, Change::Visit { .. }))
            .count();
        let recent = &mut self.recent;
        recent
            .visits
            .extend(old.visits[old.visits.len() - visits..].iter().map(
                |(page, at, opened_from)| {
                    (
                        recent.by_url[&old.pages[*page].entry.url],
                        *at,
                        opened_from.clone(),
                    )
                },
            ));
        self.runs.push(run);
    }

    /// Waits for the background work, so the runs hold every change but `changes`.
    fn finish(&mut self) -> io::Result<()> {
        while self.flush.is_some() || self.merge.is_some() {
            self.settle(true)?;
        }
        Ok(())
    }

    /// Starts a new log, so the current one holds exactly what a fold started now takes in: its number and log.
    /// Dropping that log waits for its writes, which must land before a fold removes it.
    fn rotate(&mut self) -> (u64, Log) {
        self.log_number += 1;
        let path = log_path(&self.dir, self.log_number);
        (
            self.log_number - 1,
            std::mem::replace(&mut self.log, Log::new(path, 0)),
        )
    }

    fn append(&mut self, change: Change) -> io::Result<()> {
        self.log.append(false, |out| change.encode(out));
        self.changes.push(change);
        // A visit never waits: the changes queued while a flush runs all go to the next one.
        if self.changes.len() >= FOLD_AT && self.flush.is_none() {
            self.start_flush()?;
        }
        Ok(())
    }

    /// Writes the changes as a run of their own on a background thread, a merge running or not, so what a burst
    /// queues stays one batch.
    fn start_flush(&mut self) -> io::Result<()> {
        let (last_log, log) = self.rotate();
        let changes = Arc::new(std::mem::take(&mut self.changes));
        let (dir, runs, batch, next_id) = (
            self.dir.clone(),
            self.runs.clone(),
            Arc::clone(&changes),
            self.next_id,
        );
        let thread = std::thread::Builder::new()
            .name("lilo-history-flush".into())
            .spawn(move || {
                #[cfg(test)]
                let _gate = tests::FLUSH_GATE
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                drop(log);
                build_run(
                    &dir,
                    &runs,
                    runs.len(),
                    last_log,
                    next_id,
                    batch.len(),
                    |build| {
                        for change in batch.iter() {
                            build.apply(change);
                        }
                    },
                )
                .map(|(run, ())| run)
            })?;
        self.flush = Some((thread, changes));
        Ok(())
    }

    /// Starts merging the newest runs up to twice the size of those merged, so a record is rewritten a logarithmic
    /// number of times; every run once the runs pass the caps by a quarter, as only that merge applies them.
    fn start_merge(&mut self) -> io::Result<()> {
        if self.merge.is_some() || self.runs.is_empty() {
            return Ok(());
        }
        let size = |run: &Run| run.file.len() as usize + run.file.visit_count();
        let mut from = self.runs.len() - 1;
        let mut merged = size(&self.runs[from]);
        while from > 0 && size(&self.runs[from - 1]) <= 2 * merged {
            from -= 1;
            merged += size(&self.runs[from]);
        }
        let pages = self
            .runs
            .iter()
            .flat_map(|run| &run.shadowed)
            .filter(|shadowed| !**shadowed)
            .count();
        let visits: usize = self.runs.iter().map(|run| run.file.visit_count()).sum();
        if pages > MAX_PAGES + MAX_PAGES / 4 || visits > MAX_VISITS + MAX_VISITS / 4 {
            from = 0;
        } else if from + 1 == self.runs.len() {
            return Ok(());
        }
        let (dir, runs, cap) = (self.dir.clone(), self.runs[from..].to_vec(), from == 0);
        let thread = std::thread::Builder::new()
            .name("lilo-history-merge".into())
            .spawn(move || merge_runs(&dir, &runs, cap))?;
        self.merge = Some((thread, from..self.runs.len()));
        Ok(())
    }

    /// Merges every run and change, then `edit`, into one run now.
    fn fold_now<R>(&mut self, edit: impl FnOnce(&mut Build<'_>) -> R) -> io::Result<R> {
        // A background flush that failed left its changes here, which this fold takes in.
        let _ = self.finish();
        let (last_log, log) = self.rotate();
        drop(log);
        let changes = &self.changes;
        let (run, result) = build_run(
            &self.dir,
            &self.runs,
            0,
            last_log,
            self.next_id,
            changes.len(),
            |build| {
                for change in changes {
                    build.apply(change);
                }
                edit(build)
            },
        )?;
        self.runs.clear();
        self.changes.clear();
        self.install(run);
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
            .page(&self.runs, url, Some(self.next_id))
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
        let Some(index) = self.recent.page(&self.runs, url, None) else {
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
        self.fold_now(|build| build.import(pages))?;
        // An importer may drop its own copy once this returns, so the run's rename must be on disk too.
        stitch_sdk::sync(&File::open(&self.dir)?)
    }

    /// Whether the page at `index` of `run` is its current state: neither a newer run nor the changes hold it.
    fn live(&self, run: &Run, index: u32) -> bool {
        !run.shadowed[index as usize]
            && (self.recent.by_id.is_empty()
                || !self.recent.by_id.contains_key(&run.file.page(index).id))
    }

    /// The current state of `page`.
    fn current(&self, page: PageRef) -> PageRef {
        let PageRef::Run(run, index) = page else {
            return page;
        };
        let shadowed = self.runs[run].shadowed[index as usize];
        if !shadowed && self.recent.by_id.is_empty() {
            return page;
        }
        let id = self.runs[run].file.page(index).id;
        if let Some(&recent) = self.recent.by_id.get(&id) {
            return PageRef::Recent(recent);
        }
        if !shadowed {
            return page;
        }
        (run + 1..self.runs.len())
            .rev()
            .find_map(|newer| {
                self.runs[newer]
                    .file
                    .by_id(id)
                    .map(|index| PageRef::Run(newer, index))
            })
            .unwrap_or(page)
    }

    fn view(&self, page: PageRef) -> Page<'_> {
        match page {
            PageRef::Run(run, index) => self.runs[run].file.page(index),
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
        let mut ranked: Vec<(f64, i64, PageRef)> = Vec::new();
        for (at, run) in self.runs.iter().enumerate() {
            ranked.extend(
                run.file
                    .matching(&terms)
                    .into_iter()
                    .filter(|&index| !run.shadowed[index as usize])
                    .map(|index| rank(run.file.page(index), PageRef::Run(at, index))),
            );
        }
        // Pages the changes hold rank from their merged state below: the best `limit` of the others are among the
        // best `limit` plus as many as those.
        top(&mut ranked, limit + self.recent.pages.len(), order);
        ranked.retain(|(_, _, page)| !self.recent.by_id.contains_key(&self.view(*page).id));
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
        let mut entries: Vec<Entry> = Vec::new();
        for run in &self.runs {
            entries.extend(
                (0..run.file.len())
                    .filter(|&index| self.live(run, index))
                    .take(limit)
                    .map(|index| run.file.page(index).into()),
            );
        }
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
        let mut entries: Vec<Entry> = Vec::new();
        for run in &self.runs {
            let file = &run.file;
            let stored: Vec<u32> = if terms.is_empty() {
                (file.first_page_at_or_before(end_ms)..file.len())
                    .take_while(|&index| file.page(index).last_visited_ms >= start_ms)
                    .filter(|&index| self.live(run, index))
                    .take(limit)
                    .collect()
            } else {
                file.matching(&terms)
                    .into_iter()
                    .filter(|&index| {
                        self.live(run, index) && in_range(file.page(index).last_visited_ms)
                    })
                    .take(limit)
                    .collect()
            };
            entries.extend(stored.into_iter().map(|index| file.page(index).into()));
        }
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
        let this = &*self;
        let mut ranked: Vec<(u32, i64, PageRef)> = this
            .runs
            .iter()
            .enumerate()
            .flat_map(|(at, run)| {
                (0..run.file.len())
                    .filter(move |&index| this.live(run, index))
                    .map(move |index| PageRef::Run(at, index))
            })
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
            // The newest run holding the page holds its current state.
            None => self
                .runs
                .iter()
                .enumerate()
                .rev()
                .find_map(|(at, run)| run.file.find(url).map(|index| PageRef::Run(at, index))),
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
            || self.runs.iter().any(|run| {
                run.file
                    .holding(&site)
                    .into_iter()
                    .any(|index| run.file.page(index).url.starts_with(&site))
            })
    }

    /// The times of every visit to `url`, oldest first (`chrome.history.getVisits`).
    pub fn visits(&mut self, url: &str) -> Vec<i64> {
        let _ = self.settle(false);
        let mut times = Vec::new();
        for run in &self.runs {
            if let Some(stored) = run.file.find(url) {
                times.extend(
                    (0..run.file.visit_count())
                        .map(|index| run.file.visit(index))
                        .filter(|visit| visit.page == stored)
                        .map(|visit| visit.at_ms),
                );
            }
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

    /// Calls `visit` with each visit before `before`, newest first, until it returns false. The page is the state the
    /// visit's run holds, which `current` brings up to date.
    fn walk_visits<'a>(
        &'a self,
        before: Option<i64>,
        mut visit: impl FnMut(PageRef, i64, Option<&'a str>) -> bool,
    ) {
        // Per run, the visits left to walk.
        let mut ends: Vec<usize> = self
            .runs
            .iter()
            .map(|run| {
                before.map_or_else(
                    || run.file.visit_count(),
                    |before| run.file.first_visit_at_or_after(before),
                )
            })
            .collect();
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
            let stored = ends
                .iter()
                .enumerate()
                .filter(|(_, end)| **end > 0)
                .map(|(run, end)| (self.runs[run].file.visit(end - 1).at_ms, run))
                .max();
            let from_recent = match (stored, recent.peek()) {
                (_, None) => false,
                (None, Some(_)) => true,
                (Some((at, _)), Some(recent)) => recent.1 >= at,
            };
            let more = if from_recent {
                recent.next().is_some_and(|(page, at, opened_from)| {
                    visit(PageRef::Recent(*page), *at, opened_from.as_deref())
                })
            } else {
                stored.is_some_and(|(_, run)| {
                    ends[run] -= 1;
                    let stored = self.runs[run].file.visit(ends[run]);
                    visit(
                        PageRef::Run(run, stored.page),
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
        let (mut lower, mut upper) = (filter.since, before);
        match filter.period {
            Period::All => {}
            Period::Today => lower = lower.max(Some(today)),
            Period::Yesterday => {
                lower = lower.max(Some(days_ago(1)));
                upper = Some(upper.map_or(today, |upper| upper.min(today)));
            }
            Period::Last7Days => lower = lower.max(Some(days_ago(6))),
            Period::Older => {
                let older = days_ago(6);
                upper = Some(upper.map_or(older, |upper| upper.min(older)));
            }
        }
        let terms: Vec<String> = tokens(&filter.query).collect();
        let matched: Option<Vec<Vec<bool>>> = (!terms.is_empty()).then(|| {
            this.runs
                .iter()
                .map(|run| {
                    let mut matched = vec![false; run.file.len() as usize];
                    for index in run.file.matching(&terms) {
                        matched[index as usize] = true;
                    }
                    matched
                })
                .collect()
        });
        let keeps = |page: PageRef| {
            filter
                .host
                .as_ref()
                .is_none_or(|host| this.view(page).host == host)
                && matched.as_ref().is_none_or(|matched| match page {
                    PageRef::Run(run, index) => matched[run][index as usize],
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
            {
                return true;
            }
            let page = this.current(page);
            if !keeps(page) {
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
        let mut per_day: Vec<HashSet<u64>> = vec![HashSet::new(); 7];
        let mut sites: HashMap<&str, (u32, i64)> = HashMap::new();
        let mut terminals: HashMap<&str, (u32, i64)> = HashMap::new();
        this.walk_visits(None, |page, at, opened_from| {
            if at < month_ago {
                return false;
            }
            // Any state of a page has its URL, so its host.
            let page = this.view(page);
            if let Some(day) = (0..7).find(|&day| at >= starts[day + 1] && at < starts[day]) {
                per_day[day].insert(page.id);
            }
            if !page.host.is_empty() {
                sites.entry(page.host).or_insert((0, at)).0 += 1;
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

    /// Pages held and the bytes their runs and logs take.
    pub fn usage(&mut self) -> (usize, u64) {
        let _ = self.settle(false);
        let added = self.recent.pages.iter().filter(|page| !page.stored).count();
        let folded = self.runs.last().map_or(0, |run| run.last);
        let logs: u64 = (folded + 1..=self.log_number)
            .filter_map(|number| std::fs::metadata(log_path(&self.dir, number)).ok())
            .map(|metadata| metadata.len())
            .sum();
        (
            self.runs
                .iter()
                .flat_map(|run| &run.shadowed)
                .filter(|shadowed| !**shadowed)
                .count()
                + added,
            self.runs.iter().map(|run| run.file.file_len()).sum::<u64>() + logs,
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

    /// Waits for the background work, so a test sees the runs it writes.
    #[cfg(test)]
    fn wait(&mut self) {
        self.finish().unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Held by a test to keep flushes from finishing.
    pub(super) static FLUSH_GATE: std::sync::RwLock<()> = std::sync::RwLock::new(());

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
        drop(history);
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
        drop(history);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_burst_of_visits_never_waits_and_the_next_fold_takes_every_change_queued() {
        let dir = temp_dir("burst");
        let mut history = History::open(&dir).unwrap();
        let visits = 10 * FOLD_AT;
        let held = FLUSH_GATE.write().unwrap();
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
            history.flush.as_ref().map(|(_, batch)| batch.len()),
            Some(FOLD_AT)
        );
        assert_eq!(history.changes.len(), visits - FOLD_AT);
        drop(held);
        history.wait();
        visit(&mut history, "https://burst.example/last", "burst", 0);
        let queued = visits - FOLD_AT + 1;
        assert_eq!(
            history.flush.as_ref().map(|(_, batch)| batch.len()),
            Some(queued)
        );
        history.wait();
        assert!(history.changes.is_empty());
        assert_eq!(history.usage().0, visits + 1);
        assert_eq!(history.search("burst", 2 * visits, 0).len(), visits + 1);
        drop(history);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_fold_rewrites_a_tier_of_runs_never_the_whole_history() {
        let dir = temp_dir("tiers");
        let mut history = History::open(&dir).unwrap();
        let base: Vec<ImportedPage> = (0..i64::try_from(MAX_PAGES).unwrap())
            .map(|at| imported(&format!("https://base.example/{at}"), "base", 1, at))
            .collect();
        history.import(&base).unwrap();
        let base = Arc::clone(&history.runs[0].file);
        history.written.clear();
        let batch = i64::try_from(FOLD_AT).unwrap();
        for fold in 0..8 {
            for at in fold * batch..(fold + 1) * batch {
                visit(
                    &mut history,
                    &format!("https://tier.example/{at}"),
                    "tier",
                    1_000_000 + at,
                );
            }
            history.wait();
            let tiers: u64 = history.runs[1..]
                .iter()
                .map(|run| run.file.file_len())
                .sum();
            assert!(history.written.last().is_some_and(|&run| run <= tiers));
        }
        assert!(Arc::ptr_eq(&history.runs[0].file, &base));
        assert!(!history.merged.is_empty());
        // A merge's buffers grow with the pages it reads, not with their tokens.
        for &(pages, allocated) in &history.merged {
            assert!(
                allocated <= 32 * pages,
                "{allocated} bytes for {pages} pages"
            );
        }
        assert!(history.written.iter().sum::<u64>() < base.file_len());
        assert_eq!(history.usage().0, MAX_PAGES + 8 * FOLD_AT);
        assert_eq!(history.search("tier", 10_000, 0).len(), 8 * FOLD_AT);
        drop(history);
        let mut history = History::open(&dir).unwrap();
        assert_eq!(history.usage().0, MAX_PAGES + 8 * FOLD_AT);
        drop(history);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_merge_past_the_caps_keeps_the_newest_pages_and_visits() {
        let dir = temp_dir("caps");
        let mut history = History::open(&dir).unwrap();
        let old = |at: usize| format!("https://old.example/{at}");
        // Pages without visits, a busy one and a lonely one whose only visit is the oldest: the visit cap exactly.
        let mut pages: Vec<ImportedPage> = (0..MAX_PAGES - 2)
            .map(|at| ImportedPage {
                visits: Vec::new(),
                ..imported(&old(at), "old", 1, 10_000_000 + i64::try_from(at).unwrap())
            })
            .collect();
        pages.push(ImportedPage {
            visits: (1..i64::try_from(MAX_VISITS).unwrap())
                .map(|at| (at, None))
                .collect(),
            ..imported("https://busy.example/", "busy", 1, 30_000_000)
        });
        pages.push(ImportedPage {
            visits: vec![(0, Some("repo".into()))],
            ..imported("https://lonely.example/", "lonely", 1, 30_000_000)
        });
        history.import(&pages).unwrap();
        let revisited = old(MAX_PAGES - 3);
        let batch = i64::try_from(FOLD_AT).unwrap();
        for fold in 0..14 {
            for at in fold * batch..(fold + 1) * batch {
                let url = if at == 0 {
                    revisited.clone()
                } else {
                    format!("https://new.example/{at}")
                };
                visit(&mut history, &url, "new", 20_000_000 + at);
            }
            history.wait();
        }
        // The 13th batch passes the page cap by a quarter: the oldest pages go, then the oldest visits.
        let evicted = 13 * FOLD_AT - 1;
        assert!(history.entry(&old(evicted - 1)).is_none());
        assert!(history.entry(&old(evicted)).is_some());
        assert!(
            history.entry("https://lonely.example/").is_none(),
            "its only visit went"
        );
        assert_eq!(
            history.visits("https://busy.example/").len(),
            MAX_VISITS - 1 - (13 * FOLD_AT - 1)
        );
        let page = history.entry(&revisited).unwrap();
        assert_eq!((page.visit_count, page.title.as_str()), (2, "new"));
        assert_eq!(history.visits(&revisited), [20_000_000]);
        assert_eq!(history.search("new", 20_000, 0).len(), 14 * FOLD_AT);
        assert_eq!(history.usage().0, MAX_PAGES - 1 + FOLD_AT);
        for &(pages, allocated) in &history.merged {
            assert!(
                allocated <= 32 * pages,
                "{allocated} bytes for {pages} pages"
            );
        }
        drop(history);
        let mut history = History::open(&dir).unwrap();
        assert_eq!(history.usage().0, MAX_PAGES - 1 + FOLD_AT);
        drop(history);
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
        drop(history);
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
        let since = Filter {
            since: Some(9 * DAY),
            ..Filter::default()
        };
        let (rows, next) = history.day_rows(&since, None, usize::MAX, now, utc_day);
        assert_eq!(
            (rows.len(), next),
            (3, None),
            "no row before the oldest day shown"
        );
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
        drop(history);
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
        drop(history);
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
        drop(history);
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
