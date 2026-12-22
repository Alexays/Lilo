//! Opaque page histories under states/<space>/<tab>. A cold tab reads only its own file.
//! Replace each file by rename so interrupted writes leave either version intact.

mod checkpoint;
mod removal;
mod transfer;
mod webkit;
use crate::log::Log;
use std::collections::HashMap;
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct States {
    dir: PathBuf,
    /// An absent file is also cached, so a one-entry tab needs no write at shutdown.
    written: HashMap<PathBuf, Option<u64>>,
    writers: HashMap<PathBuf, Log>,
}

/// A name a file may take: no separator, no `.` or `..`, no part file.
fn plain(name: &str) -> bool {
    !matches!(name, "" | "." | "..")
        && !Path::new(name)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("part"))
        && !name.contains(['/', '\\', ':', '\0'])
}

fn hash(blob: &[u8]) -> u64 {
    BuildHasherDefault::<DefaultHasher>::default().hash_one(blob)
}

fn not_found_is_none<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

impl States {
    /// The store kept in `dir`; nothing is read until asked.
    pub fn open(dir: &Path) -> Self {
        Self {
            dir: dir.join("states"),
            written: HashMap::new(),
            writers: HashMap::new(),
        }
    }

    fn path(&self, space: &str, tab: &str) -> io::Result<PathBuf> {
        if !plain(space) || !plain(tab) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(self.dir.join(space).join(tab))
    }

    /// One WebKit saved comes back as Stitch's.
    pub fn read(&mut self, space: &str, tab: &str) -> io::Result<Option<Vec<u8>>> {
        let path = self.path(space, tab)?;
        self.writers.remove(&path);
        let bytes = not_found_is_none(std::fs::read(&path))?;
        self.written.insert(path, bytes.as_deref().map(hash));
        Ok(bytes.map(|bytes| {
            let archive = bytes
                .starts_with(b"bplist00")
                .then(|| webkit::convert(&bytes));
            archive.flatten().unwrap_or(bytes)
        }))
    }

    /// Update one history without touching unloaded siblings.
    pub fn set(&mut self, space: &str, tab: &str, blob: Option<&[u8]>) -> io::Result<()> {
        let path = self.path(space, tab)?;
        if let Some(blob) = blob {
            self.checkpoint(space, tab, blob)?;
            if let Some(log) = self.writers.get(&path).filter(|log| log.pending()) {
                log.sync()?;
            }
            self.writers.remove(&path);
        } else {
            self.writers.remove(&path);
            if self.written.remove(&path) != Some(None) {
                not_found_is_none(std::fs::remove_file(&path))?;
            }
        }
        Ok(())
    }

    /// Fills a space never written with an older store's states, each file synced, directories included, before it
    /// returns: the caller may then drop its copy.
    pub fn import(&mut self, space: &str, states: &[(String, Vec<u8>)]) -> io::Result<()> {
        let dir = self.dir.join(space);
        if !plain(space) || dir.exists() {
            return Ok(());
        }
        let part = self.dir.join(format!("{space}.part"));
        let _ = std::fs::remove_dir_all(&part);
        std::fs::create_dir_all(&part)?;
        for (tab, blob) in states.iter().filter(|(tab, _)| plain(tab)) {
            let mut file = std::fs::File::create(part.join(tab))?;
            file.write_all(blob)?;
            stitch_sdk::sync(&file)?;
            self.written.remove(&dir.join(tab));
        }
        stitch_sdk::sync(&std::fs::File::open(&part)?)?;
        // Whole or not at all: a space half moved in would never take the rest.
        std::fs::rename(&part, &dir)?;
        stitch_sdk::sync(&std::fs::File::open(&self.dir)?)?;
        if let Some(parent) = self.dir.parent() {
            stitch_sdk::sync(&std::fs::File::open(parent)?)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lilo-states-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_a_single_tab_in_one_space_can_change() {
        let dir = temp_dir("single");
        let mut states = States::open(&dir);
        states.set("a", "1", Some(b"first")).unwrap();
        states.set("b", "1", Some(b"second")).unwrap();
        for bad in ["", ".", "..", "x/y", "x\\y", "x.part", "x.PART"] {
            assert!(states.set(bad, "1", None).is_err());
            assert!(states.read("a", bad).is_err());
        }
        states.set("a", "1", None).unwrap();
        assert_eq!(states.read("a", "1").unwrap(), None);
        assert_eq!(states.read("b", "1").unwrap().unwrap(), b"second");
        states.set("a", "1", Some(b"first")).unwrap();
        assert_eq!(states.read("a", "1").unwrap().unwrap(), b"first");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_import_fills_only_a_space_never_written() {
        let dir = temp_dir("import");
        let mut states = States::open(&dir);
        states.set("written", "1", Some(b"newer")).unwrap();
        let old = [("1".into(), b"older".to_vec())];
        states.import("written", &old).unwrap();
        states.import("a", &old).unwrap();
        states
            .import("a", &[("1".into(), b"again".to_vec())])
            .unwrap();
        assert_eq!(states.read("written", "1").unwrap().unwrap(), b"newer");
        assert_eq!(states.read("a", "1").unwrap().unwrap(), b"older");
        assert!(!dir.join("states").join("a.part").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
