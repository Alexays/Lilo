//! History search: the pages and a sorted token index in one memory-mapped file, so a search reads only
//! the index entries and pages it touches and the history never has to be resident.
//!
//! Layout, little endian: a 24-byte header (magic, page, token and posting counts, strings length), the
//! pages (32 bytes each), the tokens sorted by text (16 bytes each), the postings (ascending page indices
//! per token), then the strings (urls, titles, token texts).

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;

use memmap2::Mmap;

const MAGIC: u32 = 0x4c48_4931; // "LHI1"
const HEADER: usize = 24;
const PAGE: usize = 32;
const TOKEN: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageInput {
    pub url: String,
    pub title: String,
    pub visit_count: u32,
    pub last_visited_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page<'a> {
    pub url: &'a str,
    pub title: &'a str,
    pub visit_count: u32,
    pub last_visited_ms: i64,
}

/// Lowercased runs of alphanumeric characters: what a query term is matched against, as a prefix.
fn tokens(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_lowercase)
}

fn len32(n: usize) -> io::Result<u32> {
    u32::try_from(n)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "history index over 4 GiB"))
}

/// Writes the index of `pages` to `path`, replacing it.
pub fn write(path: &Path, pages: &[PageInput]) -> io::Result<()> {
    let mut strings = Vec::new();
    let mut page_records = Vec::with_capacity(pages.len() * PAGE);
    let mut pairs: Vec<(String, u32)> = Vec::new();
    for (index, page) in pages.iter().enumerate() {
        let index = len32(index)?;
        for text in [&page.url, &page.title] {
            page_records.extend_from_slice(&len32(strings.len())?.to_le_bytes());
            page_records.extend_from_slice(&len32(text.len())?.to_le_bytes());
            strings.extend_from_slice(text.as_bytes());
            pairs.extend(tokens(text).map(|t| (t, index)));
        }
        page_records.extend_from_slice(&page.visit_count.to_le_bytes());
        page_records.extend_from_slice(&0u32.to_le_bytes());
        page_records.extend_from_slice(&page.last_visited_ms.to_le_bytes());
    }
    pairs.sort_unstable();
    pairs.dedup();

    let mut token_records = Vec::new();
    let mut postings = Vec::with_capacity(pairs.len() * 4);
    let mut token_count = 0u32;
    let mut start = 0;
    while start < pairs.len() {
        let text = &pairs[start].0;
        let end = start + pairs[start..].iter().take_while(|(t, _)| t == text).count();
        token_records.extend_from_slice(&len32(strings.len())?.to_le_bytes());
        token_records.extend_from_slice(&len32(text.len())?.to_le_bytes());
        token_records.extend_from_slice(&len32(start)?.to_le_bytes());
        token_records.extend_from_slice(&len32(end)?.to_le_bytes());
        strings.extend_from_slice(text.as_bytes());
        for (_, page) in &pairs[start..end] {
            postings.extend_from_slice(&page.to_le_bytes());
        }
        token_count += 1;
        start = end;
    }

    let tmp = path.with_extension("tmp");
    let mut out = BufWriter::new(File::create(&tmp)?);
    for word in [MAGIC, len32(pages.len())?, token_count, len32(pairs.len())?] {
        out.write_all(&word.to_le_bytes())?;
    }
    out.write_all(&(strings.len() as u64).to_le_bytes())?;
    out.write_all(&page_records)?;
    out.write_all(&token_records)?;
    out.write_all(&postings)?;
    out.write_all(&strings)?;
    out.into_inner()
        .map_err(io::IntoInnerError::into_error)?
        .sync_all()?;
    std::fs::rename(tmp, path)
}

#[derive(Debug)]
pub struct History {
    map: Mmap,
    pages: usize,
    tokens: usize,
    postings: usize,
    strings: usize,
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes"))
}

fn usize_at(bytes: &[u8], at: usize) -> usize {
    u32_at(bytes, at) as usize
}

impl History {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        // SAFETY: the file is only ever replaced by rename, never written in place, so the mapping stays valid.
        #[expect(unsafe_code, reason = "a memory map has no safe constructor")]
        let map = unsafe { Mmap::map(&file)? };
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "not a history index");
        if map.len() < HEADER || u32_at(&map, 0) != MAGIC {
            return Err(invalid());
        }
        let (pages, tokens, postings) = (usize_at(&map, 4), usize_at(&map, 8), usize_at(&map, 12));
        let strings_len =
            usize::try_from(u64::from_le_bytes(map[16..24].try_into().expect("8 bytes")))
                .map_err(|_| invalid())?;
        let strings = HEADER + pages * PAGE + tokens * TOKEN + postings * 4;
        if map.len() != strings + strings_len {
            return Err(invalid());
        }
        Ok(Self {
            map,
            pages,
            tokens,
            postings: HEADER + pages * PAGE + tokens * TOKEN,
            strings,
        })
    }

    pub const fn len(&self) -> usize {
        self.pages
    }

    pub const fn is_empty(&self) -> bool {
        self.pages == 0
    }

    fn str_at(&self, record: usize) -> &str {
        let (offset, len) = (usize_at(&self.map, record), usize_at(&self.map, record + 4));
        let start = self.strings + offset;
        std::str::from_utf8(&self.map[start..start + len]).unwrap_or_default()
    }

    pub fn page(&self, index: usize) -> Page<'_> {
        let record = HEADER + index * PAGE;
        Page {
            url: self.str_at(record),
            title: self.str_at(record + 8),
            visit_count: u32_at(&self.map, record + 16),
            last_visited_ms: i64::from_le_bytes(
                self.map[record + 24..record + 32]
                    .try_into()
                    .expect("8 bytes"),
            ),
        }
    }

    fn token(&self, index: usize) -> &str {
        self.str_at(HEADER + self.pages * PAGE + index * TOKEN)
    }

    /// The pages whose tokens start with `term`, ascending and deduplicated.
    fn matches(&self, term: &str) -> Vec<u32> {
        let (mut low, mut high) = (0, self.tokens);
        while low < high {
            let mid = usize::midpoint(low, high);
            if self.token(mid) < term {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        let mut pages = Vec::new();
        let mut index = low;
        while index < self.tokens && self.token(index).starts_with(term) {
            let record = HEADER + self.pages * PAGE + index * TOKEN;
            let (start, end) = (
                usize_at(&self.map, record + 8),
                usize_at(&self.map, record + 12),
            );
            pages.extend((start..end).map(|p| u32_at(&self.map, self.postings + p * 4)));
            index += 1;
        }
        if index - low > 1 {
            pages.sort_unstable();
            pages.dedup();
        }
        pages
    }

    /// The best `limit` pages matching every term of `query` as a token prefix, by frecency: visits divided
    /// by one plus the weeks since the last one, as the command bar ranks them.
    pub fn search(&self, query: &str, limit: usize, now_ms: i64) -> Vec<Page<'_>> {
        let mut hits: Option<Vec<u32>> = None;
        for term in tokens(query) {
            let pages = self.matches(&term);
            hits = Some(match hits {
                None => pages,
                Some(previous) => previous
                    .into_iter()
                    .filter(|p| pages.binary_search(p).is_ok())
                    .collect(),
            });
        }
        let mut ranked: Vec<(f64, u32)> = hits
            .unwrap_or_default()
            .into_iter()
            .map(|p| {
                let page = self.page(p as usize);
                let weeks = (now_ms - page.last_visited_ms) as f64 / (7.0 * 86_400_000.0);
                (f64::from(page.visit_count) / (1.0 + weeks.max(0.0)), p)
            })
            .collect();
        let by_rank = |a: &(f64, u32), b: &(f64, u32)| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1));
        if ranked.len() > limit {
            ranked.select_nth_unstable_by(limit, by_rank);
            ranked.truncate(limit);
        }
        ranked.sort_unstable_by(by_rank);
        ranked
            .into_iter()
            .map(|(_, p)| self.page(p as usize))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(url: &str, title: &str, visit_count: u32, last_visited_ms: i64) -> PageInput {
        PageInput {
            url: url.into(),
            title: title.into(),
            visit_count,
            last_visited_ms,
        }
    }

    #[test]
    fn search_matches_every_term_as_a_token_prefix_and_ranks_by_frecency() {
        let dir = std::env::temp_dir().join(format!("lilo-history-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("history.idx");
        let week = 7 * 86_400_000;
        write(
            &path,
            &[
                page(
                    "https://example.com/rust/book",
                    "The Rust Book",
                    10,
                    10 * week,
                ),
                page("https://example.org/rusty", "Rusty hinges", 50, 0),
                page("https://example.net/go", "Go tour", 100, 10 * week),
            ],
        )
        .unwrap();
        let history = History::open(&path).unwrap();
        let urls = |q: &str| {
            history
                .search(q, 10, 10 * week)
                .iter()
                .map(|p| p.url)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            urls("rust"),
            ["https://example.com/rust/book", "https://example.org/rusty"]
        );
        assert_eq!(urls("RUST book"), ["https://example.com/rust/book"]);
        assert_eq!(
            urls("example"),
            [
                "https://example.net/go",
                "https://example.com/rust/book",
                "https://example.org/rusty"
            ]
        );
        assert!(urls("python").is_empty());
        assert_eq!(history.search("example", 1, 10 * week).len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
