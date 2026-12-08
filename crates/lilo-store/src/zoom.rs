//! Zoom levels: a site's host to its page zoom, served from memory. Each change is appended to `zoom.log` through the
//! writer thread of `log`, unsynced; once it outgrows twice its last compaction it is handed over whole, and opening
//! replays it.
//!
//! Record, little endian: host length (u32), level (f64, NaN for a removal), host.

use std::collections::HashMap;
use std::io;
use std::path::Path;

use crate::log::Log;

/// A log under this many bytes never compacts: a few dozen changes cost less appended than rewritten.
const COMPACT_FLOOR: u64 = 4096;

#[derive(Debug)]
pub struct Zoom {
    levels: HashMap<Box<str>, f64>,
    log: Log,
    /// The log was ever written: an older store's import then adds nothing.
    written: bool,
}

impl Zoom {
    /// Opens the levels kept in `dir`.
    pub fn open(dir: &Path) -> io::Result<Self> {
        let path = dir.join("zoom.log");
        let (bytes, written) = match std::fs::read(&path) {
            Ok(bytes) => (bytes, true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (Vec::new(), false),
            Err(error) => return Err(error),
        };
        let mut levels = HashMap::new();
        let mut rest = &bytes[..];
        while let Some((host, level, next)) = record(rest) {
            if level.is_nan() {
                levels.remove(host);
            } else {
                levels.insert(host.into(), level);
            }
            rest = next;
        }
        let valid = (bytes.len() - rest.len()) as u64;
        Ok(Self {
            levels,
            log: Log::new(path, valid),
            written,
        })
    }

    pub fn get(&self, host: &str) -> Option<f64> {
        self.levels.get(host).copied()
    }

    pub fn levels(&self) -> impl Iterator<Item = (&str, f64)> {
        self.levels.iter().map(|(host, &level)| (&**host, level))
    }

    /// Keeps `level` for `host`, or none for `None`. An unchanged level writes nothing.
    pub fn set(&mut self, host: &str, level: Option<f64>) {
        let changed = match level {
            Some(level) => self.levels.insert(host.into(), level) != Some(level),
            None => self.levels.remove(host).is_some(),
        };
        if !changed {
            return;
        }
        self.written = true;
        self.log
            .append(false, |out| encode(out, host, level.unwrap_or(f64::NAN)));
        if self.log.due(COMPACT_FLOOR) {
            let whole = self.whole();
            self.log.replace(Vec::new(), whole);
        }
    }

    /// Fills a store never written with an older store's `levels`, synced, directory included, before it returns: the
    /// caller may then drop its copy.
    pub fn import<'a>(
        &mut self,
        levels: impl IntoIterator<Item = (&'a str, f64)>,
    ) -> io::Result<()> {
        if self.written {
            return Ok(());
        }
        self.written = true;
        for (host, level) in levels {
            self.levels.insert(host.into(), level);
        }
        let whole = self.whole();
        self.log.replace(Vec::new(), whole);
        self.log.sync()
    }

    fn whole(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        for (host, &level) in &self.levels {
            encode(&mut bytes, host, level);
        }
        bytes
    }
}

fn record(bytes: &[u8]) -> Option<(&str, f64, &[u8])> {
    let length = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
    let level = f64::from_le_bytes(bytes.get(4..12)?.try_into().ok()?);
    let (host, rest) = bytes.get(12..)?.split_at_checked(length)?;
    Some((std::str::from_utf8(host).ok()?, level, rest))
}

fn encode(out: &mut Vec<u8>, host: &str, level: f64) {
    let length = u32::try_from(host.len()).expect("a host under 4 GiB");
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(&level.to_le_bytes());
    out.extend_from_slice(host.as_bytes());
}

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;
    use std::io::Write;

    use super::*;

    #[test]
    fn levels_survive_a_reopen_a_long_log_compacts_and_a_torn_record_is_dropped() {
        let dir = std::env::temp_dir().join(format!("lilo-zoom-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut zoom = Zoom::open(&dir).unwrap();
        zoom.set("example.com", Some(1.5));
        zoom.set("gone.example", Some(2.0));
        zoom.set("gone.example", None);
        for round in 0..400 {
            zoom.set("busy.example", Some(1.0 + f64::from(round) / 1000.0));
        }
        assert!(zoom.log.compacted() > 0, "a long log compacts");
        drop(zoom);
        let mut log = OpenOptions::new()
            .append(true)
            .open(dir.join("zoom.log"))
            .unwrap();
        log.write_all(&[9, 0, 0, 0, 1]).unwrap();
        let mut zoom = Zoom::open(&dir).unwrap();
        assert_eq!(zoom.get("example.com"), Some(1.5));
        assert_eq!(zoom.get("gone.example"), None);
        assert_eq!(zoom.get("busy.example"), Some(1.399));
        zoom.set("after.example", Some(0.9));
        zoom.import([("older.example", 1.25)]).unwrap();
        drop(zoom);
        let zoom = Zoom::open(&dir).unwrap();
        assert_eq!(
            zoom.get("after.example"),
            Some(0.9),
            "written over the torn record"
        );
        assert_eq!(
            zoom.get("older.example"),
            None,
            "an import fills only a store never written"
        );
        assert_eq!(zoom.levels().count(), 3);
        drop(zoom);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
