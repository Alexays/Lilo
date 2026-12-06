//! Folding: a history file and the changes logged since, with deletions, imports and the caps, into the next file.
//!
//! Log record, little endian: tag (u8); a visit's page id (u64), time (i64), url, title, terminal; a title's url
//! and title. A string is its length (u32, `NONE` for no terminal) then its bytes.
#![expect(
    clippy::cast_possible_truncation,
    reason = "page and visit indices stay far below u32::MAX: the caps hold them to tens of thousands"
)]

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::Path;

use super::snapshot::{self, Page, PageData, Snapshot, VisitData};

/// Pages kept: nothing else bounds the history over a profile's lifetime.
pub const MAX_PAGES: usize = 50_000;
/// Visits kept for the History page: about a year of heavy browsing.
pub const MAX_VISITS: usize = 250_000;

const VISIT_TAG: u8 = 1;
const TITLE_TAG: u8 = 2;
const NONE: u32 = u32::MAX;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// `id` numbers the page when the visit creates it.
    Visit {
        id: u64,
        url: String,
        title: String,
        at_ms: i64,
        opened_from: Option<String>,
    },
    Title {
        url: String,
        title: String,
    },
}

fn put(out: &mut Vec<u8>, text: &str) {
    let len = u32::try_from(text.len()).expect("a history string under 4 GiB");
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(text.as_bytes());
}

impl Change {
    pub fn url(&self) -> &str {
        match self {
            Self::Visit { url, .. } | Self::Title { url, .. } => url,
        }
    }

    pub fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Visit {
                id,
                url,
                title,
                at_ms,
                opened_from,
            } => {
                out.push(VISIT_TAG);
                out.extend_from_slice(&id.to_le_bytes());
                out.extend_from_slice(&at_ms.to_le_bytes());
                put(out, url);
                put(out, title);
                match opened_from {
                    Some(name) => put(out, name),
                    None => out.extend_from_slice(&NONE.to_le_bytes()),
                }
            }
            Self::Title { url, title } => {
                out.push(TITLE_TAG);
                put(out, url);
                put(out, title);
            }
        }
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(taken)
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn text_of(&mut self, len: u32) -> Option<String> {
        String::from_utf8(self.take(len as usize)?.to_vec()).ok()
    }

    fn text(&mut self) -> Option<String> {
        let len = self.u32()?;
        self.text_of(len)
    }

    fn change(&mut self) -> Option<Change> {
        match self.take(1)? {
            [VISIT_TAG] => {
                let id = self.u64()?;
                let at_ms = self.u64()?.cast_signed();
                let url = self.text()?;
                let title = self.text()?;
                let opened_from = match self.u32()? {
                    NONE => None,
                    len => Some(self.text_of(len)?),
                };
                Some(Change::Visit {
                    id,
                    url,
                    title,
                    at_ms,
                    opened_from,
                })
            }
            [TITLE_TAG] => {
                let url = self.text()?;
                let title = self.text()?;
                Some(Change::Title { url, title })
            }
            _ => None,
        }
    }
}

/// The changes a log holds, and the length of its whole records: a crash can tear the last one.
pub fn decode(bytes: &[u8]) -> (Vec<Change>, usize) {
    let mut reader = Reader(bytes);
    let mut changes = Vec::new();
    let mut valid = 0;
    while let Some(change) = reader.change() {
        changes.push(change);
        valid = bytes.len() - reader.0.len();
    }
    (changes, valid)
}

/// A page from another browser or an older store, with the visits it brings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedPage {
    pub url: String,
    pub title: String,
    pub visit_count: u32,
    pub last_visited_ms: i64,
    pub opened_from: Option<String>,
    pub visits: Vec<(i64, Option<String>)>,
}

fn page_data(page: Page<'_>) -> PageData {
    PageData {
        id: page.id,
        url: page.url.to_owned(),
        title: page.title.to_owned(),
        opened_from: page.opened_from.map(str::to_owned),
        visit_count: page.visit_count,
        last_visited_ms: page.last_visited_ms,
    }
}

/// Runs decoded for editing, then written as one run.
#[derive(Debug)]
pub struct Build<'a> {
    /// The runs rewritten, newest first.
    merged: Vec<&'a Snapshot>,
    /// The older runs, left as they are, newest first: a page they hold comes in with its state, not its visits.
    kept: Vec<&'a Snapshot>,
    pages: Vec<PageData>,
    visits: Vec<VisitData>,
    alive: Vec<bool>,
    by_id: HashMap<u64, u32>,
    /// Pages the merged runs do not hold, by url.
    added: HashMap<String, u32>,
    next_id: u64,
}

impl<'a> Build<'a> {
    /// Room for `extra` more pages and visits. The system allocator keeps a freed large block resident until a
    /// request fits it, so the vectors of each fold take power-of-two sizes, which repeat, and never grow.
    pub fn new(
        merged: Vec<&'a Snapshot>,
        kept: Vec<&'a Snapshot>,
        next_id: u64,
        extra: usize,
    ) -> Self {
        let page_count: usize = merged.iter().map(|run| run.len() as usize).sum();
        let visit_count: usize = merged.iter().map(|run| run.visit_count()).sum();
        let mut pages = Vec::with_capacity((page_count + extra).next_power_of_two());
        let mut by_id = HashMap::with_capacity(page_count + extra);
        // Newest first: a page's newest version, which shadows the older ones, is the one kept.
        for run in &merged {
            for index in 0..run.len() {
                let page = run.page(index);
                if let std::collections::hash_map::Entry::Vacant(slot) = by_id.entry(page.id) {
                    slot.insert(pages.len() as u32);
                    pages.push(page_data(page));
                }
            }
        }
        let mut visits = Vec::with_capacity((visit_count + extra).next_power_of_two());
        for run in &merged {
            visits.extend((0..run.visit_count()).map(|index| {
                let visit = run.visit(index);
                VisitData {
                    page: by_id[&run.page(visit.page).id],
                    at_ms: visit.at_ms,
                    opened_from: visit.opened_from.map(str::to_owned),
                }
            }));
        }
        let mut alive = Vec::with_capacity(pages.capacity());
        alive.resize(pages.len(), true);
        let next_id = merged
            .iter()
            .chain(&kept)
            .map(|run| run.next_id())
            .fold(next_id, u64::max);
        Self {
            merged,
            kept,
            alive,
            pages,
            visits,
            by_id,
            added: HashMap::with_capacity(extra),
            next_id,
        }
    }

    /// The page numbered `id`, taken in from the kept runs if only they hold it.
    fn find_id(&mut self, id: u64) -> Option<u32> {
        if let Some(&index) = self.by_id.get(&id) {
            return Some(index);
        }
        let page = self
            .kept
            .iter()
            .find_map(|run| run.by_id(id).map(|index| run.page(index)))?;
        let index = self.pages.len() as u32;
        self.added.insert(page.url.to_owned(), index);
        self.by_id.insert(id, index);
        self.pages.push(page_data(page));
        self.alive.push(true);
        Some(index)
    }

    fn find(&mut self, url: &str) -> Option<u32> {
        if let Some(&index) = self.added.get(url) {
            return Some(index);
        }
        let id = self
            .merged
            .iter()
            .chain(&self.kept)
            .find_map(|run| run.find(url).map(|index| run.page(index).id))?;
        self.find_id(id)
    }

    fn add_page(&mut self, id: u64, url: &str, at_ms: i64) -> u32 {
        let index = self.pages.len() as u32;
        self.pages.push(PageData {
            id,
            url: url.to_owned(),
            title: String::new(),
            opened_from: None,
            visit_count: 0,
            last_visited_ms: at_ms,
        });
        self.alive.push(true);
        self.added.insert(url.to_owned(), index);
        self.by_id.insert(id, index);
        self.next_id = self.next_id.max(id + 1);
        index
    }

    pub fn apply(&mut self, change: &Change) {
        match change {
            Change::Visit {
                id,
                url,
                title,
                at_ms,
                opened_from,
            } => {
                let index = match self.find_id(*id) {
                    Some(index) => index,
                    None => self.add_page(*id, url, *at_ms),
                };
                let page = &mut self.pages[index as usize];
                page.visit_count += 1;
                page.last_visited_ms = page.last_visited_ms.max(*at_ms);
                if !title.is_empty() {
                    page.title.clone_from(title);
                }
                if opened_from.is_some() {
                    page.opened_from.clone_from(opened_from);
                }
                self.visits.push(VisitData {
                    page: index,
                    at_ms: *at_ms,
                    opened_from: opened_from.clone(),
                });
            }
            Change::Title { url, title } => {
                if let Some(index) = self.find(url) {
                    self.pages[index as usize].title.clone_from(title);
                }
            }
        }
    }

    /// Merges `pages`: the larger visit count, the latest visit, a non-empty title, and each visit once, so
    /// importing the same history twice changes nothing.
    pub fn import(&mut self, pages: &[ImportedPage]) {
        self.pages.reserve(pages.len());
        self.alive.reserve(pages.len());
        self.visits
            .reserve(pages.iter().map(|page| page.visits.len()).sum());
        let mut known: HashSet<(u32, i64)> =
            self.visits.iter().map(|v| (v.page, v.at_ms)).collect();
        for imported in pages {
            let index = match self.find(&imported.url) {
                Some(index) => index,
                None => self.add_page(self.next_id, &imported.url, imported.last_visited_ms),
            };
            let page = &mut self.pages[index as usize];
            page.visit_count = page.visit_count.max(imported.visit_count.max(1));
            page.last_visited_ms = page.last_visited_ms.max(imported.last_visited_ms);
            if !imported.title.is_empty() {
                page.title.clone_from(&imported.title);
            }
            if imported.opened_from.is_some() {
                page.opened_from.clone_from(&imported.opened_from);
            }
            for (at_ms, opened_from) in &imported.visits {
                if known.insert((index, *at_ms)) {
                    self.visits.push(VisitData {
                        page: index,
                        at_ms: *at_ms,
                        opened_from: opened_from.clone(),
                    });
                }
            }
        }
    }

    /// Removes the pages `doomed` picks, with their visits. Returns their URLs.
    pub fn drop_pages(&mut self, doomed: impl Fn(&PageData) -> bool) -> Vec<String> {
        let mut urls = Vec::new();
        for (page, alive) in self.pages.iter().zip(&mut self.alive) {
            if *alive && doomed(page) {
                *alive = false;
                urls.push(page.url.clone());
            }
        }
        urls
    }

    /// Removes the visits `doomed` picks, then settles their pages: a page left without visits goes, the others fall
    /// back to their newest remaining visit. Returns the URLs of the pages removed entirely.
    pub fn drop_visits(&mut self, doomed: impl Fn(&PageData, &VisitData) -> bool) -> Vec<String> {
        let Self {
            pages,
            visits,
            alive,
            ..
        } = self;
        let mut removed = vec![0u32; pages.capacity()];
        visits.retain(|visit| {
            let page = visit.page as usize;
            let gone = alive[page] && doomed(&pages[page], visit);
            removed[page] += u32::from(gone);
            !gone
        });
        let mut latest: Vec<Option<i64>> = vec![None; pages.capacity()];
        let mut terminal: Vec<Option<(i64, usize)>> = vec![None; pages.capacity()];
        for (index, visit) in visits.iter().enumerate() {
            let page = visit.page as usize;
            if removed[page] == 0 {
                continue;
            }
            latest[page] = latest[page].max(Some(visit.at_ms));
            if visit.opened_from.is_some() && terminal[page].is_none_or(|(at, _)| at <= visit.at_ms)
            {
                terminal[page] = Some((visit.at_ms, index));
            }
        }
        let mut urls = Vec::new();
        for (index, page) in pages.iter_mut().enumerate() {
            if removed[index] == 0 {
                continue;
            }
            let Some(last) = latest[index] else {
                alive[index] = false;
                urls.push(page.url.clone());
                continue;
            };
            // Pages older than the visit journal count visits it never held: the count only drops, never below one.
            page.visit_count = page.visit_count.saturating_sub(removed[index]).max(1);
            page.last_visited_ms = last;
            page.opened_from =
                terminal[index].and_then(|(_, visit)| visits[visit].opened_from.clone());
        }
        urls
    }

    /// Applies the caps when every run is folded, then writes the run holding logs up to `last_log`.
    pub fn write(mut self, path: &Path, last_log: u64) -> io::Result<()> {
        // Only a fold of every run applies the caps.
        let full = self.kept.is_empty();
        let mut lasts: Vec<i64> = Vec::with_capacity(self.pages.capacity());
        lasts.extend(
            self.pages
                .iter()
                .zip(&self.alive)
                .filter(|(_, alive)| **alive)
                .map(|(page, _)| page.last_visited_ms),
        );
        if full && lasts.len() > MAX_PAGES {
            let cutoff = *lasts
                .select_nth_unstable_by(MAX_PAGES - 1, |a, b| b.cmp(a))
                .1;
            for (page, alive) in self.pages.iter().zip(&mut self.alive) {
                *alive &= page.last_visited_ms >= cutoff;
            }
        }
        let alive = &mut self.alive;
        self.visits.retain(|visit| alive[visit.page as usize]);
        if full && self.visits.len() > MAX_VISITS {
            let mut ats: Vec<i64> = Vec::with_capacity(self.visits.capacity());
            ats.extend(self.visits.iter().map(|v| v.at_ms));
            let cutoff = *ats
                .select_nth_unstable_by(MAX_VISITS - 1, |a, b| b.cmp(a))
                .1;
            let mut pruned = vec![false; self.pages.capacity()];
            self.visits.retain(|visit| {
                let keep = visit.at_ms >= cutoff;
                pruned[visit.page as usize] |= !keep;
                keep
            });
            for visit in &self.visits {
                pruned[visit.page as usize] = false;
            }
            for (alive, pruned) in alive.iter_mut().zip(pruned) {
                *alive &= !pruned;
            }
        }

        let mut order: Vec<u32> = Vec::with_capacity(self.pages.capacity());
        order.extend((0..self.pages.len() as u32).filter(|&index| alive[index as usize]));
        let pages = &self.pages;
        order.sort_unstable_by(|&a, &b| {
            let (a, b) = (&pages[a as usize], &pages[b as usize]);
            b.last_visited_ms
                .cmp(&a.last_visited_ms)
                .then(a.id.cmp(&b.id))
        });
        let mut remap = vec![NONE; self.pages.capacity()];
        for (new, &old) in order.iter().enumerate() {
            remap[old as usize] = new as u32;
        }
        let mut pages = Vec::with_capacity(self.pages.capacity());
        pages.extend(
            order
                .iter()
                .map(|&old| std::mem::take(&mut self.pages[old as usize])),
        );
        self.visits
            .retain(|visit| remap[visit.page as usize] != NONE);
        for visit in &mut self.visits {
            visit.page = remap[visit.page as usize];
        }
        // Unstable: a stable sort allocates a buffer of half the journal.
        self.visits
            .sort_unstable_by_key(|visit| (visit.at_ms, visit.page));
        snapshot::write(path, last_log, self.next_id, &pages, &self.visits)
    }
}
