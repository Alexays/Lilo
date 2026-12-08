//! The pages' saved states (WebKit's interaction state: back and forward list, scroll, form fields), one file per tab
//! under `states/<space>/<tab>`, holding the blob as the app gave it, so a relaunch puts each tab back where it was. A
//! space's tabs are replaced together, but only the files that changed are written: memory keeps a hash per blob
//! written, never the blobs. A file is written beside its place and renamed over it, unsynced, as GRDB's WAL wrote its
//! rows: a crash keeps the old state or the new one, a power cut may lose the last.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct States {
    dir: PathBuf,
    /// The hash of each blob written, by space then tab: what a replace finds unchanged it writes not again.
    written: HashMap<String, HashMap<String, u64>>,
}

/// A name a file may take: no separator, no `.` or `..`, no part file.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !Path::new(name)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("part"))
        && !name.contains(['/', '\0'])
}

fn hash(blob: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    blob.hash(&mut hasher);
    hasher.finish()
}

fn not_found_is_none<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The saved states of `space`'s tabs in the store of `dir`, by tab: a read of the files alone, which needs no open
/// store.
pub fn load(dir: &Path, space: &str) -> io::Result<Vec<(String, Vec<u8>)>> {
    if !plain(space) {
        return Ok(Vec::new());
    }
    let Some(entries) = not_found_is_none(std::fs::read_dir(dir.join("states").join(space)))?
    else {
        return Ok(Vec::new());
    };
    let mut states = Vec::new();
    for entry in entries {
        let entry = entry?;
        let Some(tab) = entry
            .file_name()
            .to_str()
            .filter(|tab| plain(tab))
            .map(str::to_owned)
        else {
            continue;
        };
        if let Some(blob) = not_found_is_none(std::fs::read(entry.path()))? {
            states.push((tab, blob));
        }
    }
    Ok(states)
}

impl States {
    /// The store kept in `dir`; nothing is read until asked.
    pub fn open(dir: &Path) -> Self {
        Self {
            dir: dir.join("states"),
            written: HashMap::new(),
        }
    }

    /// Makes `states` the saved states of `space`: a tab left out loses its file, a blob unchanged since this store
    /// wrote it is not written again.
    pub fn replace(&mut self, space: &str, states: &[(&str, &[u8])]) -> io::Result<()> {
        if !plain(space) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let dir = self.dir.join(space);
        std::fs::create_dir_all(&dir)?;
        let hashes: HashMap<&str, u64> = states
            .iter()
            .filter(|(tab, _)| plain(tab))
            .map(|&(tab, blob)| (tab, hash(blob)))
            .collect();
        // A space this store never wrote may hold files of an earlier run: each goes unless kept.
        let previous = self.written.remove(space);
        let gone: Vec<String> = match &previous {
            Some(previous) => previous
                .keys()
                .filter(|tab| !hashes.contains_key(tab.as_str()))
                .cloned()
                .collect(),
            None => std::fs::read_dir(&dir)?
                .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
                .filter(|tab| !hashes.contains_key(tab.as_str()))
                .collect(),
        };
        let mut written = previous.unwrap_or_default();
        written.retain(|tab, _| hashes.contains_key(tab.as_str()));
        let result = (|| {
            for tab in &gone {
                not_found_is_none(std::fs::remove_file(dir.join(tab)))?;
            }
            for &(tab, blob) in states {
                let Some(&hash) = hashes.get(tab) else {
                    continue;
                };
                if written.get(tab) == Some(&hash) {
                    continue;
                }
                write(&dir.join(tab), blob, false)?;
                written.insert(tab.to_owned(), hash);
            }
            Ok(())
        })();
        // A failed write leaves the space unknown: the next replace rewrites what it holds.
        if result.is_ok() {
            self.written.insert(space.to_owned(), written);
        }
        result
    }

    /// Drops the saved states of every space but `spaces`.
    pub fn retain(&mut self, spaces: &HashSet<&str>) -> io::Result<()> {
        self.written
            .retain(|space, _| spaces.contains(space.as_str()));
        let Some(entries) = not_found_is_none(std::fs::read_dir(&self.dir))? else {
            return Ok(());
        };
        for entry in entries {
            let entry = entry?;
            if entry
                .file_name()
                .to_str()
                .is_none_or(|space| !spaces.contains(space))
            {
                not_found_is_none(std::fs::remove_dir_all(entry.path()))?;
            }
        }
        Ok(())
    }

    /// Fills a space never written with an older store's states, each file synced, directories included, before it
    /// returns: the caller may then drop its copy.
    pub fn import(&self, space: &str, states: &[(&str, &[u8])]) -> io::Result<()> {
        let dir = self.dir.join(space);
        if !plain(space) || dir.exists() {
            return Ok(());
        }
        let part = self.dir.join(format!("{space}.part"));
        let _ = std::fs::remove_dir_all(&part);
        std::fs::create_dir_all(&part)?;
        for &(tab, blob) in states.iter().filter(|(tab, _)| plain(tab)) {
            write(&part.join(tab), blob, true)?;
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

    fn tabs(dir: &Path, space: &str) -> Vec<(String, Vec<u8>)> {
        let mut states = load(dir, space).unwrap();
        states.sort();
        states
    }

    fn modified(dir: &Path, space: &str, tab: &str) -> std::time::SystemTime {
        std::fs::metadata(dir.join("states").join(space).join(tab))
            .unwrap()
            .modified()
            .unwrap()
    }

    #[test]
    fn a_replace_writes_only_what_changed_and_drops_the_tabs_left_out() {
        let dir = temp_dir("replace");
        let mut states = States::open(&dir);
        states
            .replace("a", &[("1", b"one"), ("2", b"two"), ("3", b"three")])
            .unwrap();
        let first = modified(&dir, "a", "1");
        std::thread::sleep(std::time::Duration::from_millis(20));
        states
            .replace("a", &[("1", b"one"), ("2", b"TWO")])
            .unwrap();
        assert_eq!(
            modified(&dir, "a", "1"),
            first,
            "an unchanged blob is not written again"
        );
        assert_eq!(
            tabs(&dir, "a"),
            [
                ("1".to_owned(), b"one".to_vec()),
                ("2".to_owned(), b"TWO".to_vec())
            ]
        );
        assert!(load(&dir, "none").unwrap().is_empty());
        assert!(load(&dir, "..").unwrap().is_empty());
        drop(states);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_space_first_replaced_drops_an_earlier_runs_files_and_a_tab_moved_away_stays_in_its_new_space()
     {
        let dir = temp_dir("moved");
        let mut states = States::open(&dir);
        states
            .replace("a", &[("moved", b"a"), ("stays", b"a")])
            .unwrap();
        drop(states);
        let mut states = States::open(&dir);
        states.replace("b", &[("moved", b"b")]).unwrap();
        states.replace("a", &[("stays", b"a")]).unwrap();
        assert_eq!(tabs(&dir, "a"), [("stays".to_owned(), b"a".to_vec())]);
        assert_eq!(tabs(&dir, "b"), [("moved".to_owned(), b"b".to_vec())]);
        states
            .replace("a", &[("stays", b"a"), ("moved", b"b")])
            .unwrap();
        states.replace("b", &[]).unwrap();
        assert_eq!(tabs(&dir, "a").len(), 2, "moved back, under its space");
        assert!(tabs(&dir, "b").is_empty());
        drop(states);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn retain_drops_the_other_spaces_and_a_later_identical_replace_writes_again() {
        let dir = temp_dir("retain");
        let mut states = States::open(&dir);
        states.replace("kept", &[("1", b"kept")]).unwrap();
        states.replace("gone", &[("2", b"gone")]).unwrap();
        states.retain(&HashSet::from(["kept"])).unwrap();
        assert_eq!(tabs(&dir, "kept").len(), 1);
        assert!(tabs(&dir, "gone").is_empty());
        states.retain(&HashSet::new()).unwrap();
        states.replace("kept", &[("1", b"kept")]).unwrap();
        assert_eq!(tabs(&dir, "kept"), [("1".to_owned(), b"kept".to_vec())]);
        drop(states);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_import_fills_only_a_space_never_written() {
        let dir = temp_dir("import");
        let mut states = States::open(&dir);
        states.replace("written", &[("1", b"newer")]).unwrap();
        states.import("written", &[("1", b"older")]).unwrap();
        states.import("a", &[("2", b"older")]).unwrap();
        states.import("a", &[("2", b"again")]).unwrap();
        assert_eq!(tabs(&dir, "written"), [("1".to_owned(), b"newer".to_vec())]);
        assert_eq!(tabs(&dir, "a"), [("2".to_owned(), b"older".to_vec())]);
        assert!(!dir.join("states").join("a.part").exists());
        drop(states);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
