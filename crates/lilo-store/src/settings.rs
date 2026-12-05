//! Settings: string keys to string values, served from memory. Each change is appended to a log on the
//! store's own thread and synced; the log folds into a snapshot once it outgrows it, and opening replays the
//! snapshot then the log.
//!
//! Record, little endian: key length (u32), value length (u32, `REMOVED` for a removal), key, value.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::iter;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, PoisonError, RwLock};
use std::thread::JoinHandle;

const REMOVED: u32 = u32::MAX;
/// A log under this many bytes never folds: a few dozen changes cost less appended than rewritten.
const FOLD_FLOOR: usize = 4096;

type Map = HashMap<String, String>;

enum Change {
    Set(String, Option<String>),
    Fold,
}

#[derive(Debug)]
pub struct Settings {
    map: Arc<RwLock<Map>>,
    changes: Option<Sender<Change>>,
    writer: Option<JoinHandle<()>>,
}

impl Settings {
    /// Opens the settings kept in `dir`, and whether it held none. `write_failed` runs on the store's thread
    /// with each write that failed; that write is tried again with the next change.
    pub fn open(
        dir: &Path,
        write_failed: impl Fn(&io::Error) + Send + 'static,
    ) -> io::Result<(Self, bool)> {
        let mut map = Map::new();
        let snapshot = dir.join("settings");
        let snapshot_len = match std::fs::read(&snapshot) {
            Ok(bytes) => {
                replay(&bytes, &mut map);
                Some(bytes.len())
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        let mut log = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .open(dir.join("settings.log"))?;
        let mut bytes = Vec::new();
        log.read_to_end(&mut bytes)?;
        let log_len = replay(&bytes, &mut map);
        let fresh = snapshot_len.is_none() && bytes.is_empty();
        let map = Arc::new(RwLock::new(map));
        let (changes, received) = mpsc::channel();
        let writer = Writer {
            map: Arc::clone(&map),
            snapshot,
            log,
            log_len,
            // A record torn by a crash or a full disk: the next append cuts it off first.
            torn: log_len < bytes.len(),
            snapshot_len: snapshot_len.unwrap_or(0),
            pending: Vec::new(),
        };
        let writer = std::thread::Builder::new()
            .name("lilo-settings".into())
            .spawn(move || writer.run(&received, &write_failed))?;
        Ok((
            Self {
                map,
                changes: Some(changes),
                writer: Some(writer),
            },
            fresh,
        ))
    }

    /// Reads `key` under the map's lock: what `read` is given lives only for the call.
    pub fn get<R>(&self, key: &str, read: impl FnOnce(Option<&str>) -> R) -> R {
        read(
            self.map
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .get(key)
                .map(String::as_str),
        )
    }

    /// Every key and value, under the map's lock.
    pub fn each(&self, mut visit: impl FnMut(&str, &str)) {
        for (key, value) in self
            .map
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
        {
            visit(key, value);
        }
    }

    /// Stores `value` at `key`, or removes it for `None`. Readers see it at once; the disk, on the store's
    /// thread. An unchanged value writes nothing.
    pub fn set(&self, key: &str, value: Option<&str>) {
        let mut map = self.map.write().unwrap_or_else(PoisonError::into_inner);
        let changed = match value {
            Some(value) => map.insert(key.to_owned(), value.to_owned()).as_deref() != Some(value),
            None => map.remove(key).is_some(),
        };
        // Sent under the lock: a fold that reads the map then drains the channel holds every change it saw.
        if changed {
            self.send(Change::Set(key.to_owned(), value.map(str::to_owned)));
        }
        drop(map);
    }

    /// Writes every setting as one snapshot: a migration's one write after its sets.
    pub fn fold(&self) {
        self.send(Change::Fold);
    }

    fn send(&self, change: Change) {
        if let Some(changes) = &self.changes {
            // The writer only ends when this sender drops.
            let _ = changes.send(change);
        }
    }
}

impl Drop for Settings {
    /// Writes what is still queued before returning.
    fn drop(&mut self) {
        self.changes = None;
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }
}

struct Writer {
    map: Arc<RwLock<Map>>,
    snapshot: PathBuf,
    log: File,
    log_len: usize,
    torn: bool,
    snapshot_len: usize,
    /// Records not yet on disk: those of a failed write stay for the next.
    pending: Vec<u8>,
}

impl Writer {
    fn run(mut self, received: &Receiver<Change>, write_failed: &impl Fn(&io::Error)) {
        while let Ok(change) = received.recv() {
            let mut fold = false;
            for change in iter::once(change).chain(received.try_iter()) {
                match change {
                    Change::Set(key, value) => encode(&mut self.pending, &key, value.as_deref()),
                    Change::Fold => fold = true,
                }
            }
            fold |= self.log_len + self.pending.len() > 2 * self.snapshot_len.max(FOLD_FLOOR);
            if let Err(error) = self.write(received, fold) {
                write_failed(&error);
            }
        }
    }

    fn write(&mut self, received: &Receiver<Change>, fold: bool) -> io::Result<()> {
        let snapshot = fold.then(|| {
            // Held while draining: every change the snapshot holds reaches the log first, none it lacks.
            let map = self.map.read().unwrap_or_else(PoisonError::into_inner);
            for change in received.try_iter() {
                if let Change::Set(key, value) = change {
                    encode(&mut self.pending, &key, value.as_deref());
                }
            }
            let mut bytes = Vec::new();
            for (key, value) in map.iter() {
                encode(&mut bytes, key, Some(value));
            }
            drop(map);
            bytes
        });
        // The log first: a crash before the snapshot is replaced replays a log the snapshot already matches.
        if !self.pending.is_empty() {
            if self.torn {
                self.log.set_len(self.log_len as u64)?;
            }
            // Until the sync returns, the log may end in part of these records.
            self.torn = true;
            self.log.write_all(&self.pending)?;
            sync(&self.log)?;
            self.torn = false;
            self.log_len += self.pending.len();
            self.pending.clear();
        }
        if let Some(bytes) = snapshot {
            replace_file(&self.snapshot, &bytes)?;
            self.log.set_len(0)?;
            sync(&self.log)?;
            self.snapshot_len = bytes.len();
            self.log_len = 0;
        }
        Ok(())
    }
}

/// Applies the records of `bytes` to `map`, and how many bytes they took: the rest is a torn record.
fn replay(mut bytes: &[u8], map: &mut Map) -> usize {
    let total = bytes.len();
    while let Some((key, value, rest)) = record(bytes) {
        match value {
            Some(value) => map.insert(key, value),
            None => map.remove(&key),
        };
        bytes = rest;
    }
    total - bytes.len()
}

fn record(bytes: &[u8]) -> Option<(String, Option<String>, &[u8])> {
    let length = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let (key_len, value_len) = (length(0)? as usize, length(4)?);
    let (key, rest) = bytes.get(8..)?.split_at_checked(key_len)?;
    let key = String::from_utf8(key.to_vec()).ok()?;
    if value_len == REMOVED {
        return Some((key, None, rest));
    }
    let (value, rest) = rest.split_at_checked(value_len as usize)?;
    Some((key, Some(String::from_utf8(value.to_vec()).ok()?), rest))
}

fn encode(out: &mut Vec<u8>, key: &str, value: Option<&str>) {
    let length = |text: &str| {
        u32::try_from(text.len())
            .ok()
            .filter(|&length| length != REMOVED)
            .expect("a setting under 4 GiB")
    };
    out.extend_from_slice(&length(key).to_le_bytes());
    out.extend_from_slice(&value.map_or(REMOVED, length).to_le_bytes());
    out.extend_from_slice(key.as_bytes());
    out.extend_from_slice(value.unwrap_or_default().as_bytes());
}

// stitch-sys's replace_file and sync, which stitch-sdk re-exports, once lilo-core links the engine through cargo.
fn replace_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let part = path.with_extension("part");
    let written = File::create(&part)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            sync(&file)
        })
        .and_then(|()| std::fs::rename(&part, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written
}

fn sync(file: &File) -> io::Result<()> {
    file.sync_data()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(dir: &Path) -> (Settings, bool) {
        Settings::open(dir, |error| panic!("write failed: {error}")).expect("settings open")
    }

    fn value(settings: &Settings, key: &str) -> Option<String> {
        settings.get(key, |value| value.map(str::to_owned))
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lilo-settings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn changes_survive_a_reopen_and_a_removal_stays_removed() {
        let dir = temp_dir("reopen");
        let (settings, fresh) = open(&dir);
        assert!(fresh);
        settings.set("theme", Some("dark"));
        settings.set("zoom", Some("1.5"));
        settings.set("zoom", None);
        assert_eq!(value(&settings, "theme").as_deref(), Some("dark"));
        drop(settings);
        let (settings, fresh) = open(&dir);
        assert!(!fresh);
        assert_eq!(value(&settings, "theme").as_deref(), Some("dark"));
        assert_eq!(value(&settings, "zoom"), None);
    }

    #[test]
    fn a_torn_last_record_is_dropped_and_written_over() {
        let dir = temp_dir("torn");
        let (settings, _) = open(&dir);
        settings.set("a", Some("1"));
        drop(settings);
        let mut log = OpenOptions::new()
            .append(true)
            .open(dir.join("settings.log"))
            .expect("log");
        log.write_all(&[9, 0, 0, 0, 1]).expect("torn bytes");
        let (settings, _) = open(&dir);
        assert_eq!(value(&settings, "a").as_deref(), Some("1"));
        settings.set("b", Some("2"));
        drop(settings);
        let (settings, _) = open(&dir);
        assert_eq!(
            (
                value(&settings, "a").as_deref(),
                value(&settings, "b").as_deref()
            ),
            (Some("1"), Some("2"))
        );
    }

    #[test]
    fn a_long_log_and_a_migration_fold_into_the_snapshot() {
        let dir = temp_dir("fold");
        let (settings, _) = open(&dir);
        settings.set("kept", Some("yes"));
        settings.fold();
        let long = "x".repeat(FOLD_FLOOR);
        for round in 0..4 {
            settings.set("long", Some(&format!("{long}{round}")));
        }
        drop(settings);
        assert!(
            std::fs::metadata(dir.join("settings.log"))
                .expect("log")
                .len()
                < 3 * FOLD_FLOOR as u64
        );
        let (settings, fresh) = open(&dir);
        assert!(!fresh);
        assert_eq!(value(&settings, "kept").as_deref(), Some("yes"));
        assert_eq!(value(&settings, "long"), Some(format!("{long}3")));
    }
}
