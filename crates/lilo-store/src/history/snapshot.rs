//! The history file: pages, a sorted token index and the visits in one memory-mapped file, so a search reads
//! only the index entries and pages it touches and the history never has to be resident.
//!
//! Layout, little endian: the header, the pages (48 bytes each, newest last visit first), their indices sorted by
//! page id (4 bytes each), the tokens sorted by
//! text (16 bytes each), the postings (ascending page indices per token), the visits (16 bytes each, oldest
//! first), the terminal names visits were opened from (8 bytes each), then the strings.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::fs::File;
use std::io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Take, Write};
use std::path::Path;

use memmap2::Mmap;
use stitch_sdk::sync;

const MAGIC: u32 = 0x4c48_4932; // "LHI2"
/// Magic, page, token, posting, visit and name counts (u32), last log held, next page id, strings length (u64).
const HEADER: usize = 48;
const PAGE: usize = 48;
const TOKEN: usize = 16;
const VISIT: usize = 16;
const NAME: usize = 8;
const NONE: u32 = u32::MAX;
const EMPTY: [u8; HEADER] = {
    let mut header = [0; HEADER];
    let magic = MAGIC.to_le_bytes();
    let mut i = 0;
    while i < 4 {
        header[i] = magic[i];
        i += 1;
    }
    header
};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageData {
    pub id: u64,
    pub url: String,
    pub title: String,
    pub opened_from: Option<String>,
    pub visit_count: u32,
    pub last_visited_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisitData {
    pub page: u32,
    pub at_ms: i64,
    pub opened_from: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page<'a> {
    pub id: u64,
    pub url: &'a str,
    pub title: &'a str,
    pub host: &'a str,
    pub opened_from: Option<&'a str>,
    pub visit_count: u32,
    pub last_visited_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Visit<'a> {
    pub page: u32,
    pub at_ms: i64,
    pub opened_from: Option<&'a str>,
}

/// Lowercased runs of alphanumeric characters: what a query term is matched against, as a prefix.
pub fn tokens(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_lowercase)
}

/// The site a URL belongs to: its host, lowercased, port kept, without a leading `www.`.
pub fn site_host(url: &str) -> String {
    let Some((_, rest)) = url.split_once("://") else {
        return String::new();
    };
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = host.to_lowercase();
    match host.strip_prefix("www.") {
        Some(site) => site.to_owned(),
        None => host,
    }
}

/// Token and page pairs sorted in memory at once: each run of them is spilled, then the runs are merged.
const RUN_PAIRS: usize = 1 << 16;

fn len32(n: u64) -> io::Result<u32> {
    u32::try_from(n)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "history file over 4 GiB"))
}

/// A file written through a buffer, with the bytes written so far.
struct Out {
    file: BufWriter<File>,
    len: u64,
}

impl Out {
    fn create(path: &Path) -> io::Result<Self> {
        Ok(Self {
            file: BufWriter::new(File::create(path)?),
            len: 0,
        })
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file.write_all(bytes)?;
        self.len += bytes.len() as u64;
        Ok(())
    }

    /// Writes where `text` goes in `strings` and its length, then appends it there.
    fn put(&mut self, strings: &mut Self, text: &str) -> io::Result<()> {
        self.write(&len32(strings.len)?.to_le_bytes())?;
        self.write(&len32(text.len() as u64)?.to_le_bytes())?;
        strings.write(text.as_bytes())
    }

    /// Appends the file at `path`, then removes it.
    fn append(&mut self, path: &Path) -> io::Result<()> {
        self.len += io::copy(&mut File::open(path)?, &mut self.file)?;
        std::fs::remove_file(path)
    }

    fn finish(self) -> io::Result<File> {
        self.file
            .into_inner()
            .map_err(io::IntoInnerError::into_error)
    }
}

/// Sorts `pairs` into a run at the end of `runs`.
fn spill(
    pairs: &mut Vec<(String, u32)>,
    runs: &mut Out,
    bounds: &mut Vec<(u64, u64)>,
) -> io::Result<()> {
    pairs.sort_unstable();
    pairs.dedup();
    let start = runs.len;
    for (token, page) in pairs.drain(..) {
        runs.write(&len32(token.len() as u64)?.to_le_bytes())?;
        runs.write(token.as_bytes())?;
        runs.write(&page.to_le_bytes())?;
    }
    bounds.push((start, runs.len));
    Ok(())
}

fn next_pair(run: &mut BufReader<Take<File>>) -> io::Result<Option<(String, u32)>> {
    if run.fill_buf()?.is_empty() {
        return Ok(None);
    }
    let mut word = [0; 4];
    run.read_exact(&mut word)?;
    let mut token = vec![0; u32::from_le_bytes(word) as usize];
    run.read_exact(&mut token)?;
    run.read_exact(&mut word)?;
    let token = String::from_utf8(token)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(Some((token, u32::from_le_bytes(word))))
}

/// Writes `pages` (newest last visit first) and `visits` (oldest first, indexing `pages`) to `path`, replacing it.
/// It streams: the sections whose size is known only at the end go to files beside it, appended once complete.
pub fn write<'a>(
    path: &Path,
    last_log: u64,
    next_id: u64,
    pages: &'a [PageData],
    visits: &'a [VisitData],
) -> io::Result<()> {
    let (part_path, strings_path, runs_path, postings_path) = (
        path.with_extension("part"),
        path.with_extension("strings"),
        path.with_extension("runs"),
        path.with_extension("postings"),
    );
    let mut names: Vec<&str> = Vec::new();
    let mut name_index: HashMap<&str, u32> = HashMap::new();
    let mut intern = |name: Option<&'a str>| -> io::Result<u32> {
        let Some(name) = name else { return Ok(NONE) };
        if let Some(&index) = name_index.get(name) {
            return Ok(index);
        }
        let index = len32(names.len() as u64)?;
        names.push(name);
        name_index.insert(name, index);
        Ok(index)
    };
    let mut out = Out::create(&part_path)?;
    let mut strings = Out::create(&strings_path)?;
    let mut runs = Out::create(&runs_path)?;
    out.write(&[0; HEADER])?;
    let mut pairs: Vec<(String, u32)> = Vec::with_capacity(RUN_PAIRS);
    let mut page_pairs: Vec<(String, u32)> = Vec::new();
    let mut bounds = Vec::new();
    for (index, page) in pages.iter().enumerate() {
        let index = len32(index as u64)?;
        out.put(&mut strings, &page.url)?;
        out.put(&mut strings, &page.title)?;
        out.put(&mut strings, &site_host(&page.url))?;
        out.write(&page.visit_count.to_le_bytes())?;
        out.write(&intern(page.opened_from.as_deref())?.to_le_bytes())?;
        out.write(&page.id.to_le_bytes())?;
        out.write(&page.last_visited_ms.to_le_bytes())?;
        page_pairs.extend(tokens(&page.url).map(|t| (t, index)));
        page_pairs.extend(tokens(&page.title).map(|t| (t, index)));
        // Only between pages: with each page's pairs in one run, no pair repeats across runs.
        if pairs.len() + page_pairs.len() > RUN_PAIRS {
            spill(&mut pairs, &mut runs, &mut bounds)?;
        }
        pairs.append(&mut page_pairs);
    }
    spill(&mut pairs, &mut runs, &mut bounds)?;
    drop(pairs);
    drop(runs.finish()?);
    let mut by_id: Vec<u32> = Vec::with_capacity(pages.len().next_power_of_two());
    by_id.extend(0..len32(pages.len() as u64)?);
    by_id.sort_unstable_by_key(|&index| pages[index as usize].id);
    for index in by_id {
        out.write(&index.to_le_bytes())?;
    }

    let mut readers = Vec::with_capacity(bounds.len());
    let mut heap = BinaryHeap::new();
    for (run, &(start, end)) in bounds.iter().enumerate() {
        let mut file = File::open(&runs_path)?;
        file.seek(SeekFrom::Start(start))?;
        let mut reader = BufReader::new(file.take(end - start));
        if let Some((token, page)) = next_pair(&mut reader)? {
            heap.push(Reverse((token, page, run)));
        }
        readers.push(reader);
    }
    let mut postings = Out::create(&postings_path)?;
    let (mut token_count, mut posting_count) = (0u32, 0u32);
    let mut current: Option<(String, u32)> = None;
    let mut end_token = |out: &mut Out, strings: &mut Out, token: &str, start: u32, end: u32| {
        token_count += 1;
        out.put(strings, token)?;
        out.write(&start.to_le_bytes())?;
        out.write(&end.to_le_bytes())
    };
    while let Some(Reverse((token, page, run))) = heap.pop() {
        if let Some((next, next_page)) = next_pair(&mut readers[run])? {
            heap.push(Reverse((next, next_page, run)));
        }
        if current.as_ref().is_none_or(|(text, _)| *text != token) {
            if let Some((text, start)) = current.take() {
                end_token(&mut out, &mut strings, &text, start, posting_count)?;
            }
            current = Some((token, posting_count));
        }
        postings.write(&page.to_le_bytes())?;
        posting_count += 1;
    }
    if let Some((text, start)) = current {
        end_token(&mut out, &mut strings, &text, start, posting_count)?;
    }
    drop(readers);
    std::fs::remove_file(&runs_path)?;
    drop(postings.finish()?);
    out.append(&postings_path)?;

    for visit in visits {
        out.write(&visit.page.to_le_bytes())?;
        out.write(&intern(visit.opened_from.as_deref())?.to_le_bytes())?;
        out.write(&visit.at_ms.to_le_bytes())?;
    }
    for name in &names {
        out.put(&mut strings, name)?;
    }
    let strings_len = strings.len;
    drop(strings.finish()?);
    out.append(&strings_path)?;

    let mut header = Vec::with_capacity(HEADER);
    for count in [
        MAGIC,
        len32(pages.len() as u64)?,
        token_count,
        posting_count,
        len32(visits.len() as u64)?,
        len32(names.len() as u64)?,
    ] {
        header.extend_from_slice(&count.to_le_bytes());
    }
    for word in [last_log, next_id, strings_len] {
        header.extend_from_slice(&word.to_le_bytes());
    }
    let mut file = out.finish()?;
    file.seek(SeekFrom::Start(0))?;
    file.write_all(&header)?;
    sync(&file)?;
    drop(file);
    std::fs::rename(part_path, path)
}

/// A history file, mapped; an empty history when there is none.
#[derive(Debug)]
pub struct Snapshot {
    map: Option<Mmap>,
    pages: u32,
    tokens: usize,
    visits: usize,
    token_records: usize,
    postings: usize,
    visit_records: usize,
    name_records: usize,
    strings: usize,
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes"))
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().expect("8 bytes"))
}

fn usize_at(bytes: &[u8], at: usize) -> usize {
    u32_at(bytes, at) as usize
}

impl Snapshot {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(Self::layout(None, &EMPTY));
            }
            Err(error) => return Err(error),
        };
        // SAFETY: the file is only ever replaced by rename, never written in place, so the mapping stays valid.
        #[expect(unsafe_code, reason = "a memory map has no safe constructor")]
        let map = unsafe { Mmap::map(&file)? };
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "not a history file");
        if map.len() < HEADER || u32_at(&map, 0) != MAGIC {
            return Err(invalid());
        }
        let header: [u8; HEADER] = map[..HEADER].try_into().expect("header");
        let snapshot = Self::layout(None, &header);
        let strings_len = usize::try_from(u64_at(&map, 40)).map_err(|_| invalid())?;
        if map.len() != snapshot.strings + strings_len {
            return Err(invalid());
        }
        Ok(Self {
            map: Some(map),
            ..snapshot
        })
    }

    fn layout(map: Option<Mmap>, header: &[u8; HEADER]) -> Self {
        let (pages, tokens, postings) =
            (u32_at(header, 4), usize_at(header, 8), usize_at(header, 12));
        let (visits, names) = (usize_at(header, 16), usize_at(header, 20));
        let token_records = HEADER + pages as usize * (PAGE + 4);
        let posting_records = token_records + tokens * TOKEN;
        let visit_records = posting_records + postings * 4;
        let name_records = visit_records + visits * VISIT;
        Self {
            map,
            pages,
            tokens,
            visits,
            token_records,
            postings: posting_records,
            visit_records,
            name_records,
            strings: name_records + names * NAME,
        }
    }

    fn bytes(&self) -> &[u8] {
        self.map.as_deref().unwrap_or(&EMPTY)
    }

    pub fn next_id(&self) -> u64 {
        u64_at(self.bytes(), 32)
    }

    pub fn file_len(&self) -> u64 {
        self.bytes().len() as u64
    }

    pub const fn len(&self) -> u32 {
        self.pages
    }

    pub const fn visit_count(&self) -> usize {
        self.visits
    }

    fn str_at(&self, record: usize) -> &str {
        let bytes = self.bytes();
        let (offset, len) = (usize_at(bytes, record), usize_at(bytes, record + 4));
        let start = self.strings + offset;
        std::str::from_utf8(&bytes[start..start + len]).unwrap_or_default()
    }

    fn name(&self, index: u32) -> Option<&str> {
        (index != NONE).then(|| self.str_at(self.name_records + index as usize * NAME))
    }

    pub fn page(&self, index: u32) -> Page<'_> {
        let record = HEADER + index as usize * PAGE;
        let bytes = self.bytes();
        Page {
            url: self.str_at(record),
            title: self.str_at(record + 8),
            host: self.str_at(record + 16),
            visit_count: u32_at(bytes, record + 24),
            opened_from: self.name(u32_at(bytes, record + 28)),
            id: u64_at(bytes, record + 32),
            last_visited_ms: u64_at(bytes, record + 40).cast_signed(),
        }
    }

    /// The index of the page numbered `id`.
    pub fn by_id(&self, id: u64) -> Option<u32> {
        let table = HEADER + self.pages as usize * PAGE;
        let at = |slot: u32| u32_at(self.bytes(), table + slot as usize * 4);
        let (mut low, mut high) = (0, self.pages);
        while low < high {
            let mid = u32::midpoint(low, high);
            match self.page(at(mid)).id.cmp(&id) {
                std::cmp::Ordering::Less => low = mid + 1,
                std::cmp::Ordering::Greater => high = mid,
                std::cmp::Ordering::Equal => return Some(at(mid)),
            }
        }
        None
    }

    pub fn visit(&self, index: usize) -> Visit<'_> {
        let record = self.visit_records + index * VISIT;
        let bytes = self.bytes();
        Visit {
            page: u32_at(bytes, record),
            opened_from: self.name(u32_at(bytes, record + 4)),
            at_ms: u64_at(bytes, record + 8).cast_signed(),
        }
    }

    /// The first page whose last visit is at or before `at_ms`.
    pub fn first_page_at_or_before(&self, at_ms: i64) -> u32 {
        let (mut low, mut high) = (0, self.pages);
        while low < high {
            let mid = u32::midpoint(low, high);
            if self.page(mid).last_visited_ms > at_ms {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        low
    }

    /// The first visit at or after `at_ms`.
    pub fn first_visit_at_or_after(&self, at_ms: i64) -> usize {
        let (mut low, mut high) = (0, self.visits);
        while low < high {
            let mid = usize::midpoint(low, high);
            if self.visit(mid).at_ms < at_ms {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        low
    }

    fn token(&self, index: usize) -> &str {
        self.str_at(self.token_records + index * TOKEN)
    }

    fn lower_bound(&self, term: &str) -> usize {
        let (mut low, mut high) = (0, self.tokens);
        while low < high {
            let mid = usize::midpoint(low, high);
            if self.token(mid) < term {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        low
    }

    fn postings_of(&self, token: usize) -> impl ExactSizeIterator<Item = u32> + '_ {
        let record = self.token_records + token * TOKEN;
        let bytes = self.bytes();
        let (start, end) = (usize_at(bytes, record + 8), usize_at(bytes, record + 12));
        (start..end).map(move |p| u32_at(bytes, self.postings + p * 4))
    }

    /// The pages whose tokens start with `term`, ascending and deduplicated.
    fn matches(&self, term: &str) -> Vec<u32> {
        let low = self.lower_bound(term);
        let mut pages = Vec::new();
        let mut index = low;
        while index < self.tokens && self.token(index).starts_with(term) {
            pages.extend(self.postings_of(index));
            index += 1;
        }
        if index - low > 1 {
            pages.sort_unstable();
            pages.dedup();
        }
        pages
    }

    /// The pages matching every term as a token prefix, ascending: newest last visit first.
    pub fn matching(&self, terms: &[String]) -> Vec<u32> {
        let mut hits: Option<Vec<u32>> = None;
        for term in terms {
            let pages = self.matches(term);
            hits = Some(match hits {
                None => pages,
                Some(previous) => previous
                    .into_iter()
                    .filter(|p| pages.binary_search(p).is_ok())
                    .collect(),
            });
        }
        hits.unwrap_or_default()
    }

    /// The pages that may hold `text` whole: those with its rarest token, or every page when it has none.
    pub fn holding(&self, text: &str) -> Vec<u32> {
        let mut rarest: Option<(usize, usize)> = None;
        for term in tokens(text) {
            let index = self.lower_bound(&term);
            if index == self.tokens || self.token(index) != term {
                return Vec::new();
            }
            let size = self.postings_of(index).len();
            if rarest.is_none_or(|(_, best)| size < best) {
                rarest = Some((index, size));
            }
        }
        match rarest {
            Some((index, _)) => self.postings_of(index).collect(),
            None => (0..self.pages).collect(),
        }
    }

    pub fn find(&self, url: &str) -> Option<u32> {
        self.holding(url)
            .into_iter()
            .find(|&index| self.page(index).url == url)
    }
}
