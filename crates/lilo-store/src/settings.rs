//! String keys to string values, served from memory: the app's settings, and a profile's site permissions. Each change
//! is appended to the store's log, `<name>.log`, through the writer thread of `log`, and synced there; once it outgrows
//! twice its last compaction it is handed over whole, and opening replays it. An older store's snapshot, `<name>`, is
//! replayed first, then moves into the log.
//!
//! Record, little endian: key length (u32), value length (u32, `REMOVED` for a removal), key, value.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::sync::{PoisonError, RwLock};

use crate::log::Log;

const REMOVED: u32 = u32::MAX;
/// A log under this many bytes never compacts: a few dozen changes cost less appended than rewritten.
const COMPACT_FLOOR: u64 = 4096;

type Map = BTreeMap<String, String>;

/// By default a private profile's: in memory, with no log.
#[derive(Debug, Default)]
pub struct Settings(RwLock<State>);

#[derive(Debug, Default)]
struct State {
    map: Map,
    log: Option<Log>,
    /// The log was ever written: an older store's import then adds nothing.
    written: bool,
}

impl Settings {
    /// Opens the store `name` kept in `dir`, and whether it held none.
    pub fn open(dir: &Path, name: &str) -> io::Result<(Self, bool)> {
        let read = |path: &Path| match std::fs::read(path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        };
        let mut map = Map::new();
        let snapshot = dir.join(name);
        let older = read(&snapshot)?;
        if let Some(bytes) = &older {
            replay(bytes, &mut map);
        }
        let path = dir.join(format!("{name}.log"));
        let bytes = read(&path)?.unwrap_or_default();
        let valid = replay(&bytes, &mut map);
        let fresh = older.is_none() && bytes.is_empty();
        let mut log = Log::new(path, valid as u64);
        if older.is_some() {
            log.replace(Vec::new(), whole(&map));
            log.sync()?;
            std::fs::remove_file(&snapshot)?;
        }
        let written = !fresh;
        let log = Some(log);
        Ok((Self(RwLock::new(State { map, log, written })), fresh))
    }

    /// Reads `key` under the map's lock: what `read` is given lives only for the call.
    pub fn get<R>(&self, key: &str, read: impl FnOnce(Option<&str>) -> R) -> R {
        read(
            self.0
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .map
                .get(key)
                .map(String::as_str),
        )
    }

    /// Every key and value, under the map's lock.
    pub fn each(&self, mut visit: impl FnMut(&str, &str)) {
        for (key, value) in &self.0.read().unwrap_or_else(PoisonError::into_inner).map {
            visit(key, value);
        }
    }

    /// Stores `value` at `key`, or removes it for `None`. Readers see it at once; the disk, on the writer's thread,
    /// synced. An unchanged value writes nothing.
    pub fn set(&self, key: &str, value: Option<&str>) {
        let mut guard = self.0.write().unwrap_or_else(PoisonError::into_inner);
        let state = &mut *guard;
        let changed = match value {
            Some(value) => {
                state
                    .map
                    .insert(key.to_owned(), value.to_owned())
                    .as_deref()
                    != Some(value)
            }
            None => state.map.remove(key).is_some(),
        };
        if changed && let Some(log) = &mut state.log {
            state.written = true;
            log.append(true, |out| encode(out, key, value));
            if log.due(COMPACT_FLOOR) {
                log.replace(Vec::new(), whole(&state.map));
            }
        }
        drop(guard);
    }

    /// Fills a store never written with an older store's `entries`, synced, directory included, before it returns: the
    /// caller may then drop its copy.
    pub fn import<'a>(
        &self,
        entries: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> io::Result<()> {
        let mut state = self.0.write().unwrap_or_else(PoisonError::into_inner);
        if state.written {
            return Ok(());
        }
        state.written = true;
        for (key, value) in entries {
            state.map.insert(key.to_owned(), value.to_owned());
        }
        let whole = whole(&state.map);
        state.log.as_mut().map_or(Ok(()), |log| {
            log.replace(Vec::new(), whole);
            log.sync()
        })
    }

    /// Compacts the log: a migration's one write after its sets.
    pub fn fold(&self) {
        let mut state = self.0.write().unwrap_or_else(PoisonError::into_inner);
        let whole = whole(&state.map);
        if let Some(log) = &mut state.log {
            log.replace(Vec::new(), whole);
        }
    }
}

/// Every setting as a whole log.
fn whole(map: &Map) -> Vec<u8> {
    let mut bytes = Vec::new();
    for (key, value) in map {
        encode(&mut bytes, key, Some(value));
    }
    bytes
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

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::path::PathBuf;

    use super::*;

    fn open(dir: &Path) -> (Settings, bool) {
        Settings::open(dir, "settings").expect("settings open")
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
    fn a_long_log_and_a_migration_compact() {
        let dir = temp_dir("fold");
        let (settings, _) = open(&dir);
        settings.set("kept", Some("yes"));
        settings.fold();
        let long = "x".repeat(4096);
        for round in 0..4 {
            settings.set("long", Some(&format!("{long}{round}")));
        }
        drop(settings);
        assert!(
            std::fs::metadata(dir.join("settings.log"))
                .expect("log")
                .len()
                < 4 * COMPACT_FLOOR
        );
        let (settings, fresh) = open(&dir);
        assert!(!fresh);
        assert_eq!(value(&settings, "kept").as_deref(), Some("yes"));
        assert_eq!(value(&settings, "long"), Some(format!("{long}3")));
    }

    #[test]
    fn an_older_stores_snapshot_moves_into_the_log() {
        let dir = temp_dir("snapshot");
        let mut snapshot = Vec::new();
        encode(&mut snapshot, "kept", Some("yes"));
        encode(&mut snapshot, "gone", Some("soon"));
        std::fs::write(dir.join("settings"), snapshot).expect("snapshot");
        let mut log = Vec::new();
        encode(&mut log, "gone", None);
        std::fs::write(dir.join("settings.log"), log).expect("log");
        let (settings, fresh) = open(&dir);
        assert!(!fresh);
        assert!(!dir.join("settings").exists());
        drop(settings);
        let (settings, _) = open(&dir);
        assert_eq!(value(&settings, "kept").as_deref(), Some("yes"));
        assert_eq!(value(&settings, "gone"), None);
    }
}
