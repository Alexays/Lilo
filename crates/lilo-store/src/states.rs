//! Opaque page histories under states/<space>/<tab>. A cold tab reads only its own file.
//! Replace each file by rename so interrupted writes leave either version intact.

use std::collections::HashMap;
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct States {
    dir: PathBuf,
    /// An absent file is also cached, so a one-entry tab needs no write at shutdown.
    written: HashMap<PathBuf, Option<u64>>,
}

/// A name a file may take: no separator, no `.` or `..`, no part file.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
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
        }
    }

    fn path(&self, space: &str, tab: &str) -> io::Result<PathBuf> {
        if !plain(space) || !plain(tab) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(self.dir.join(space).join(tab))
    }

    pub fn read(&mut self, space: &str, tab: &str) -> io::Result<Option<Vec<u8>>> {
        let path = self.path(space, tab)?;
        let bytes = not_found_is_none(std::fs::read(&path))?;
        self.written.insert(path, bytes.as_deref().map(hash));
        Ok(bytes)
    }

    /// Update one history without touching unloaded siblings.
    pub fn set(&mut self, space: &str, tab: &str, blob: Option<&[u8]>) -> io::Result<()> {
        let path = self.path(space, tab)?;
        let digest = blob.map(hash);
        if let Some(blob) = blob {
            if self.written.get(&path) == Some(&digest) {
                return Ok(());
            }
            std::fs::create_dir_all(self.dir.join(space))?;
            write(&path, blob, false)?;
            self.written.insert(path, digest);
        } else if self.written.remove(&path) != Some(None) {
            not_found_is_none(std::fs::remove_file(&path))?;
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
            write(&part.join(tab), blob, true)?;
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

/// Writes `blob` beside `path`, then renames it over: a crash leaves the old file or the new one.
fn write(path: &Path, blob: &[u8], sync: bool) -> io::Result<()> {
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let written = std::fs::File::create(&part).and_then(|mut file| {
        file.write_all(blob)?;
        if sync {
            stitch_sdk::sync(&file)?;
        }
        drop(file);
        std::fs::rename(&part, path)
    });
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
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
