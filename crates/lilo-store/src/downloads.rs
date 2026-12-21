//! The download list: rows by id, served from memory. Each change appends the row, or its removal, to `downloads.log`
//! through the writer thread of `log`, unsynced; once it outgrows twice its last compaction it is handed over whole, and
//! opening replays it. A private space's list has no log: its rows never reach the disk.
//!
//! Record, little endian: id (i64), length (u32, 0 for a removal), the row as JSON. A whole log starts with the id the
//! next row takes, its length `NEXT`: ids are never reused, as Chrome never reuses a download's.

use std::collections::{BTreeMap, HashSet};
use std::io::{self, Write as _};
use std::path::Path;

use stitch_sdk::json::{self, Value};

use crate::log::Log;

const NEXT: u32 = u32::MAX;
/// A log under this many bytes never compacts: a few dozen changes cost less appended than rewritten.
const COMPACT_FLOOR: u64 = 16 * 1024;
/// Rows kept past a launch: the newest, by start, and every one still paused.
pub const MAX_ROWS: usize = 1000;

/// A download, as the app's `DownloadItem` encodes it: times in seconds since 1970, `resume` in base64.
#[derive(Debug, Clone, PartialEq)]
pub struct Download {
    pub id: i64,
    pub url: String,
    pub filename: String,
    pub destination: String,
    pub received: i64,
    pub total: i64,
    pub state: String,
    pub error: Option<String>,
    pub resume: Option<String>,
    pub started: f64,
    pub ended: Option<f64>,
    pub mime: Option<String>,
    pub missing: bool,
    pub source: String,
}

impl Download {
    /// The row `value` holds; its `id` is 0 when it has none.
    pub fn parse(value: &Value<'_>) -> Option<Self> {
        let text = |key| value.get(key).and_then(Value::as_str).map(str::to_owned);
        let int = |key| value.get(key).and_then(Value::as_i64);
        Some(Self {
            id: int("id").unwrap_or(0),
            url: text("url")?,
            filename: text("filename").unwrap_or_default(),
            destination: text("destinationPath").unwrap_or_default(),
            received: int("bytesReceived").unwrap_or(0),
            total: int("totalBytes").unwrap_or(-1),
            state: text("state")?,
            error: text("error"),
            resume: text("resumeData"),
            started: value.get("startedAt").and_then(Value::as_f64)?,
            ended: value.get("endedAt").and_then(Value::as_f64),
            mime: text("mimeType"),
            missing: matches!(value.get("fileMissing"), Some(Value::Bool(true))),
            source: text("source").unwrap_or_else(|| "wk".to_owned()),
        })
    }

    /// Writes the row as JSON: with its resume data, or with only whether it has some, as `hasResumeData`.
    pub fn write(&self, out: &mut Vec<u8>, resume: bool) {
        self.fields(out, Some(resume));
        if !resume {
            let _ = write!(out, ",\"hasResumeData\":{}", self.resume.is_some());
        }
        out.push(b'}');
    }

    /// The chrome never receives the destination, MIME type or resume data.
    pub fn write_bridge(&self, out: &mut Vec<u8>) {
        self.fields(out, None);
        out.push(b'}');
    }

    fn fields(&self, out: &mut Vec<u8>, storage: Option<bool>) {
        let _ = write!(out, "{{\"id\":{}", self.id);
        for (key, value) in [
            ("url", Some(&self.url)),
            ("filename", Some(&self.filename)),
            ("destinationPath", storage.map(|_| &self.destination)),
            ("state", Some(&self.state)),
            ("error", self.error.as_ref()),
            ("mimeType", storage.and(self.mime.as_ref())),
            ("source", Some(&self.source)),
            (
                "resumeData",
                self.resume.as_ref().filter(|_| storage == Some(true)),
            ),
        ] {
            if let Some(value) = value {
                let _ = write!(out, ",\"{key}\":");
                json::string(out, value);
            }
        }
        let _ = write!(
            out,
            ",\"bytesReceived\":{},\"totalBytes\":{},\"fileMissing\":{},\"startedAt\":",
            self.received, self.total, self.missing
        );
        json::number(out, self.started);
        if let Some(ended) = self.ended {
            out.extend_from_slice(b",\"endedAt\":");
            json::number(out, ended);
        }
    }
}

#[derive(Debug, Default)]
pub struct Downloads {
    rows: BTreeMap<i64, Download>,
    log: Option<Log>,
    /// The id the next row takes.
    next: i64,
    /// The log was ever written: an older store's import then adds nothing.
    written: bool,
}

impl Downloads {
    /// Opens the list kept in `dir`, its downloads left in flight by the last run settled at `now` (`recover`).
    pub fn open(dir: &Path, now: f64) -> io::Result<Self> {
        let path = dir.join("downloads.log");
        let (bytes, written) = match std::fs::read(&path) {
            Ok(bytes) => (bytes, true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (Vec::new(), false),
            Err(error) => return Err(error),
        };
        let mut rows = BTreeMap::new();
        let mut next_id = 1;
        let mut rest = &bytes[..];
        while let Some((id, record, next)) = record(rest) {
            match record {
                Record::Row(row) => {
                    next_id = next_id.max(id + 1);
                    rows.insert(id, *row);
                }
                Record::Removed => {
                    next_id = next_id.max(id + 1);
                    rows.remove(&id);
                }
                Record::Next => next_id = next_id.max(id),
            }
            rest = next;
        }
        let valid = (bytes.len() - rest.len()) as u64;
        let mut downloads = Self {
            rows,
            log: Some(Log::new(path, valid)),
            next: next_id,
            written,
        };
        downloads.recover(now);
        Ok(downloads)
    }

    pub fn get(&self, id: i64) -> Option<&Download> {
        self.rows.get(&id)
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The rows, newest first.
    pub fn newest(&self) -> Vec<&Download> {
        let mut rows: Vec<&Download> = self.rows.values().collect();
        rows.sort_by(|a, b| b.started.total_cmp(&a.started).then(b.id.cmp(&a.id)));
        rows
    }

    /// Adds `row` under the next id, which it returns.
    pub fn insert(&mut self, mut row: Download) -> i64 {
        let id = self.next.max(1);
        self.next = id + 1;
        row.id = id;
        self.put(row);
        id
    }

    /// Replaces the row of `row`'s id; none, when it is gone.
    pub fn update(&mut self, row: Download) {
        if self.rows.contains_key(&row.id) {
            self.put(row);
        }
    }

    pub fn edit(&mut self, id: i64, change: impl FnOnce(&mut Download)) {
        if let Some(row) = self.rows.get_mut(&id) {
            change(row);
            row.id = id;
            self.append(id);
        }
    }

    pub fn mark_missing(&mut self, id: i64) {
        if self.get(id).is_some_and(|row| !row.missing) {
            self.edit(id, |row| row.missing = true);
        }
    }

    pub fn remove(&mut self, id: i64) {
        if self.rows.remove(&id).is_some() {
            self.append(id);
        }
    }

    /// Fills a store never written with an older store's `rows`, ids kept, synced, directory included, before it
    /// returns: the caller may then drop its copy.
    pub fn import(&mut self, rows: Vec<Download>, now: f64) -> io::Result<()> {
        if self.written {
            return Ok(());
        }
        self.rows.extend(rows.into_iter().map(|row| (row.id, row)));
        self.next = self
            .next
            .max(self.rows.last_key_value().map_or(1, |(id, _)| id + 1));
        self.recover(now);
        let whole = whole(&self.rows, self.next);
        let Some(log) = &mut self.log else {
            return Ok(());
        };
        self.written = true;
        log.replace(Vec::new(), whole);
        log.sync()
    }

    /// Settles the downloads left in flight, at `now`, by the file each left: whole, cut short or gone. Drops the
    /// finished ones past the `MAX_ROWS` newest.
    fn recover(&mut self, now: f64) {
        let kept: HashSet<i64> = self
            .newest()
            .iter()
            .take(MAX_ROWS)
            .map(|row| row.id)
            .collect();
        let before = self.rows.len();
        self.rows.retain(|id, row| {
            kept.contains(id) || !matches!(row.state.as_str(), "complete" | "interrupted")
        });
        let mut changed = self.rows.len() != before;
        for row in self
            .rows
            .values_mut()
            .filter(|row| row.state == "inProgress")
        {
            let file = std::fs::metadata(&row.destination).ok();
            let held = file
                .filter(std::fs::Metadata::is_file)
                .map(|file| file.len());
            let held = held.and_then(|length| i64::try_from(length).ok());
            let whole = held == Some(row.total);
            let state = if whole { "complete" } else { "interrupted" };
            state.clone_into(&mut row.state);
            row.missing = held.is_none();
            row.received = held.unwrap_or(row.received);
            row.ended = Some(now);
            changed = true;
        }
        if changed && let Some(log) = &mut self.log {
            self.written = true;
            let whole = whole(&self.rows, self.next);
            log.replace(Vec::new(), whole);
        }
    }

    fn put(&mut self, row: Download) {
        let id = row.id;
        self.rows.insert(id, row);
        self.append(id);
    }

    fn append(&mut self, id: i64) {
        let Some(log) = &mut self.log else { return };
        self.written = true;
        log.append(false, |out| encode(out, id, self.rows.get(&id)));
        if log.due(COMPACT_FLOOR) {
            let whole = whole(&self.rows, self.next);
            log.replace(Vec::new(), whole);
        }
    }
}

fn whole(rows: &BTreeMap<i64, Download>, next: i64) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&next.to_le_bytes());
    bytes.extend_from_slice(&NEXT.to_le_bytes());
    for (&id, row) in rows {
        encode(&mut bytes, id, Some(row));
    }
    bytes
}

fn encode(out: &mut Vec<u8>, id: i64, row: Option<&Download>) {
    out.extend_from_slice(&id.to_le_bytes());
    let at = out.len();
    out.extend_from_slice(&[0; 4]);
    if let Some(row) = row {
        row.write(out, true);
        let length = u32::try_from(out.len() - at - 4).expect("a row under 4 GiB");
        out[at..at + 4].copy_from_slice(&length.to_le_bytes());
    }
}

enum Record {
    Row(Box<Download>),
    Removed,
    /// The id the next row takes.
    Next,
}

/// The record `bytes` starts with, its id, and what follows. None for a torn record.
fn record(bytes: &[u8]) -> Option<(i64, Record, &[u8])> {
    let id = i64::from_le_bytes(bytes.get(..8)?.try_into().ok()?);
    let length = u32::from_le_bytes(bytes.get(8..12)?.try_into().ok()?);
    let rest = bytes.get(12..)?;
    if length == NEXT {
        return Some((id, Record::Next, rest));
    }
    let (row, rest) = rest.split_at_checked(length as usize)?;
    if length == 0 {
        return Some((id, Record::Removed, rest));
    }
    let mut row = Download::parse(&json::parse(row).ok()?)?;
    row.id = id;
    Some((id, Record::Row(Box::new(row)), rest))
}

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;
    use std::io::Write as _;

    use super::*;

    fn row(url: &str, state: &str, started: f64) -> Download {
        Download {
            id: 0,
            url: url.to_owned(),
            filename: "file.zip".to_owned(),
            destination: "/tmp/file.zip".to_owned(),
            received: 0,
            total: -1,
            state: state.to_owned(),
            error: None,
            resume: None,
            started,
            ended: None,
            mime: None,
            missing: false,
            source: "wk".to_owned(),
        }
    }

    #[test]
    fn rows_survive_a_reopen_and_the_next_run_interrupts_the_left_in_flight() {
        let dir = std::env::temp_dir().join(format!("lilo-downloads-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut downloads = Downloads::open(&dir, 0.0).unwrap();
        let first = downloads.insert(row("https://example.com/a", "inProgress", 1.0));
        let mut paused = row("https://example.com/b", "paused", 2.0);
        paused.resume = Some("AAEC".to_owned());
        let second = downloads.insert(paused);
        let gone = downloads.insert(row("https://example.com/c", "complete", 3.0));
        downloads.remove(gone);
        downloads.mark_missing(second);
        assert_eq!((first, second, gone), (1, 2, 3));
        drop(downloads);
        let mut log = OpenOptions::new()
            .append(true)
            .open(dir.join("downloads.log"))
            .unwrap();
        log.write_all(&[9, 0, 0]).unwrap();
        let mut downloads = Downloads::open(&dir, 50.0).unwrap();
        let interrupted = downloads.get(first).unwrap();
        assert_eq!(
            (interrupted.state.as_str(), interrupted.ended),
            ("interrupted", Some(50.0))
        );
        let paused = downloads.get(second).unwrap();
        assert_eq!(paused.resume.as_deref(), Some("AAEC"));
        assert!(paused.missing);
        assert!(downloads.get(gone).is_none());
        assert_eq!(
            downloads.insert(row("https://example.com/d", "complete", 4.0)),
            4,
            "an id is never reused"
        );
        downloads
            .import(vec![row("https://example.com/older", "complete", 0.5)], 0.0)
            .unwrap();
        drop(downloads);
        let mut downloads = Downloads::open(&dir, 60.0).unwrap();
        downloads.remove(4);
        let opened = downloads.log.as_ref().unwrap().compacted();
        for round in 0..200 {
            let mut busy = downloads.get(1).unwrap().clone();
            busy.received = round;
            downloads.update(busy);
        }
        assert_ne!(
            downloads.log.as_ref().unwrap().compacted(),
            opened,
            "a long log compacts"
        );
        drop(downloads);
        let mut downloads = Downloads::open(&dir, 60.0).unwrap();
        assert_eq!(
            downloads.insert(row("https://example.com/d", "complete", 4.0)),
            5,
            "the removal of the newest is gone with the compaction, its id is not reused"
        );
        drop(downloads);
        let downloads = Downloads::open(&dir, 60.0).unwrap();
        let urls: Vec<&str> = downloads
            .newest()
            .iter()
            .map(|row| row.url.as_str())
            .collect();
        assert_eq!(
            urls,
            [
                "https://example.com/d",
                "https://example.com/b",
                "https://example.com/a"
            ],
            "written over the torn record, newest first, and an import fills only a store never written"
        );
        drop(downloads);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_crash_leaves_each_download_as_its_file_is() {
        let dir = std::env::temp_dir().join(format!("lilo-downloads-crash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut downloads = Downloads::open(&dir, 0.0).unwrap();
        for (name, held, total) in [
            ("whole", Some(8), 8),
            ("cut", Some(5), 8),
            ("unsized", Some(5), -1),
            ("gone", None, 8),
        ] {
            let mut left = row("https://example.com/", "inProgress", 1.0);
            let path = dir.join(name);
            if let Some(held) = held {
                std::fs::write(&path, vec![1; held]).unwrap();
            }
            path.to_str().unwrap().clone_into(&mut left.destination);
            (left.received, left.total) = (3, total);
            downloads.insert(left);
        }
        drop(downloads);
        let downloads = Downloads::open(&dir, 50.0).unwrap();
        let left = |id| {
            let row = downloads.get(id).unwrap();
            assert_eq!(row.ended, Some(50.0));
            (row.state.as_str(), row.received, row.missing)
        };
        assert_eq!(left(1), ("complete", 8, false));
        assert_eq!(left(2), ("interrupted", 5, false));
        assert_eq!(left(3), ("interrupted", 5, false));
        assert_eq!(left(4), ("interrupted", 3, true));
        drop(downloads);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_import_keeps_the_ids_and_prunes_the_finished_past_the_newest() {
        let dir =
            std::env::temp_dir().join(format!("lilo-downloads-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut downloads = Downloads::open(&dir, 0.0).unwrap();
        let max = i64::try_from(MAX_ROWS).unwrap();
        let rows = (0..=max + 1).map(|at| {
            let state = if at == 0 { "paused" } else { "complete" };
            let mut row = row("https://example.com/", state, at as f64);
            row.id = at + 10;
            row
        });
        downloads.import(rows.collect(), 0.0).unwrap();
        drop(downloads);
        let downloads = Downloads::open(&dir, 0.0).unwrap();
        assert_eq!(
            downloads.newest().len(),
            MAX_ROWS + 1,
            "the paused one stays"
        );
        assert!(downloads.get(10).is_some() && downloads.get(11).is_none());
        assert!((downloads.get(max + 11).unwrap().started - (max + 1) as f64).abs() < 0.5);
        drop(downloads);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
