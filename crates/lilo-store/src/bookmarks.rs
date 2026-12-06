//! Bookmarks: the chrome.bookmarks tree, served from memory. Each change appends its records to `bookmarks.log`,
//! unsynced like a WAL commit under synchronous=NORMAL: a crash of the app loses nothing, a power cut the last changes.
//! The first change, and each once the log outgrows twice its last compaction, replace it with the tree, synced, one
//! record per node. Opening replays the log over the three permanent folders; a store never changed writes nothing.
//!
//! Record, little endian: kind (u8). `PUT`: id (u64), parent (u64, `NONE` for the root), index (u32), date added and
//! date its children last changed (i64, `NO_DATE` when unset), title length (u32), url length (u32, `FOLDER` for a
//! folder), title, url. `REMOVE`: id (u64), its subtree going with it.

use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use stitch_sdk::{replace_file, sync};

pub const ROOT: u64 = 0;
pub const BAR: u64 = 1;
pub const OTHER: u64 = 2;

const PUT: u8 = 1;
const REMOVE: u8 = 2;
const NONE: u64 = u64::MAX;
const NO_DATE: i64 = i64::MIN;
const FOLDER: u32 = u32::MAX;
/// A log under this many bytes never compacts: a few dozen changes cost less appended than rewritten.
const COMPACT_FLOOR: u64 = 16 * 1024;

pub const NOT_FOUND: &str = "Can't find bookmark for id.";
pub const PARENT_NOT_FOUND: &str = "Can't find parent bookmark for id.";
const NOT_A_FOLDER: &str = "Parameter 'parentId' does not specify a folder.";
const PERMANENT: &str = "Can't modify the root bookmark folders.";
const NOT_EMPTY: &str = "Can't remove non-empty folder (use recursive to force).";
const INTO_ITSELF: &str = "Can't move a folder into itself or its descendant.";
const FOLDER_URL: &str = "Can't set URL of a bookmark folder.";
const OUT_OF_BOUNDS: &str = "Index out of bounds.";
/// Chrome's schema rejects a negative index before the call, in these words.
const NEGATIVE_INDEX: &str = "Error in invocation of bookmarks.move(string id, object destination, optional function \
                              callback): Error at parameter 'destination': Error at property 'index': Value must be at \
                              least 0.";

#[derive(Debug)]
pub struct Node {
    pub id: u64,
    /// None for the root only.
    pub parent: Option<u64>,
    pub title: String,
    /// None for a folder.
    pub url: Option<String>,
    pub date_added: Option<i64>,
    pub date_group_modified: Option<i64>,
    pub children: Vec<u64>,
}

impl Node {
    pub const fn is_folder(&self) -> bool {
        self.url.is_none()
    }
}

/// Where `move_to` took a node from, and put it.
#[derive(Debug, PartialEq, Eq)]
pub struct Moved {
    pub old_parent: u64,
    pub old_index: usize,
    pub parent: u64,
    pub index: usize,
}

/// A bookmark of an older store, known by its own ids.
#[derive(Debug)]
pub struct Imported<'a> {
    pub id: &'a str,
    pub parent: Option<&'a str>,
    pub index: i64,
    pub title: &'a str,
    pub url: Option<&'a str>,
    pub date_added: Option<i64>,
    pub date_group_modified: Option<i64>,
}

#[derive(Debug)]
pub struct Bookmarks {
    nodes: HashMap<u64, Node>,
    next_id: u64,
    path: PathBuf,
    dir: PathBuf,
    /// Opened by the first write, which compacts: until then the file may not exist.
    log: Option<File>,
    log_len: u64,
    /// The log ends in part of a record, a crash's or a failed write's: the next write cuts it off first.
    torn: bool,
    compacted_len: u64,
    /// Whether the log exists: an import only fills a store never written.
    written: bool,
}

fn error(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

const fn permanent(id: u64) -> bool {
    id <= OTHER
}

fn permanent_folder(id: u64, parent: Option<u64>, title: &str, now: i64) -> Node {
    Node {
        id,
        parent,
        title: title.to_owned(),
        url: None,
        date_added: Some(now),
        // As Chrome's root, which no change reaches, the root has none.
        date_group_modified: parent.map(|_| now),
        children: Vec::new(),
    }
}

fn put(out: &mut Vec<u8>, node: &Node, index: usize) {
    let length = |text: &str| u32::try_from(text.len()).expect("a bookmark under 4 GiB");
    out.push(PUT);
    out.extend_from_slice(&node.id.to_le_bytes());
    out.extend_from_slice(&node.parent.unwrap_or(NONE).to_le_bytes());
    out.extend_from_slice(&u32::try_from(index).unwrap_or(u32::MAX).to_le_bytes());
    out.extend_from_slice(&node.date_added.unwrap_or(NO_DATE).to_le_bytes());
    out.extend_from_slice(&node.date_group_modified.unwrap_or(NO_DATE).to_le_bytes());
    out.extend_from_slice(&length(&node.title).to_le_bytes());
    out.extend_from_slice(&node.url.as_deref().map_or(FOLDER, length).to_le_bytes());
    out.extend_from_slice(node.title.as_bytes());
    out.extend_from_slice(node.url.as_deref().unwrap_or_default().as_bytes());
}

fn date(value: i64) -> Option<i64> {
    (value != NO_DATE).then_some(value)
}

impl Bookmarks {
    /// Opens the bookmarks kept in `dir`; a store never written has its permanent folders created `now`.
    pub fn open(dir: &Path, now: i64) -> io::Result<Self> {
        let mut nodes = HashMap::new();
        nodes.insert(
            ROOT,
            Node {
                children: vec![BAR, OTHER],
                ..permanent_folder(ROOT, None, "Bookmarks", now)
            },
        );
        nodes.insert(BAR, permanent_folder(BAR, Some(ROOT), "Bookmarks bar", now));
        nodes.insert(
            OTHER,
            permanent_folder(OTHER, Some(ROOT), "Other bookmarks", now),
        );
        let mut bookmarks = Self {
            nodes,
            next_id: OTHER + 1,
            path: dir.join("bookmarks.log"),
            dir: dir.to_owned(),
            log: None,
            log_len: 0,
            torn: false,
            compacted_len: 0,
            written: false,
        };
        match std::fs::read(&bookmarks.path) {
            Ok(bytes) => {
                let valid = bookmarks.replay(&bytes);
                bookmarks.written = true;
                bookmarks.torn = valid < bytes.len();
                bookmarks.log_len = valid as u64;
                bookmarks.compacted_len = valid as u64;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        Ok(bookmarks)
    }

    /// Applies the records of `bytes`, and how many bytes they took: the rest is a torn record.
    fn replay(&mut self, bytes: &[u8]) -> usize {
        let mut at = 0;
        loop {
            let rest = &bytes[at..];
            let u32_at = |offset: usize| {
                Some(u32::from_le_bytes(
                    rest.get(offset..offset + 4)?.try_into().ok()?,
                ))
            };
            let u64_at = |offset: usize| {
                Some(u64::from_le_bytes(
                    rest.get(offset..offset + 8)?.try_into().ok()?,
                ))
            };
            let taken = match rest.first() {
                Some(&REMOVE) => u64_at(1).map(|id| {
                    self.detach(id);
                    9
                }),
                Some(&PUT) => (|| {
                    let (title_len, url_len) = (u32_at(37)? as usize, u32_at(41)?);
                    let title = rest.get(45..45 + title_len)?;
                    let url = if url_len == FOLDER {
                        None
                    } else {
                        Some(rest.get(45 + title_len..45 + title_len + url_len as usize)?)
                    };
                    let node = Node {
                        id: u64_at(1)?,
                        parent: Some(u64_at(9)?).filter(|&parent| parent != NONE),
                        title: String::from_utf8(title.to_vec()).ok()?,
                        url: match url {
                            Some(url) => Some(String::from_utf8(url.to_vec()).ok()?),
                            None => None,
                        },
                        date_added: date(u64_at(21)?.cast_signed()),
                        date_group_modified: date(u64_at(29)?.cast_signed()),
                        children: Vec::new(),
                    };
                    self.place(node, u32_at(17)? as usize);
                    Some(45 + title_len + url.map_or(0, <[u8]>::len))
                })(),
                _ => None,
            };
            let Some(taken) = taken else { return at };
            at += taken;
        }
    }

    /// Puts `node` at `index` of its parent, clamped, keeping the children it had; a node of no known folder is dropped.
    fn place(&mut self, mut node: Node, index: usize) {
        if let Some(parent) = node.parent
            && !self.nodes.get(&parent).is_some_and(Node::is_folder)
        {
            return;
        }
        if let Some(old) = self.nodes.get_mut(&node.id) {
            node.children = std::mem::take(&mut old.children);
            let old_parent = old.parent;
            self.unlink(node.id, old_parent);
        }
        self.next_id = self.next_id.max(node.id + 1);
        if let Some(parent) = node.parent.and_then(|parent| self.nodes.get_mut(&parent)) {
            parent
                .children
                .insert(index.min(parent.children.len()), node.id);
        }
        self.nodes.insert(node.id, node);
    }

    fn unlink(&mut self, id: u64, parent: Option<u64>) {
        if let Some(parent) = parent.and_then(|parent| self.nodes.get_mut(&parent)) {
            parent.children.retain(|&child| child != id);
        }
    }

    /// Takes the node and its subtree out of the tree.
    fn detach(&mut self, id: u64) {
        let Some(node) = self.nodes.remove(&id) else {
            return;
        };
        self.unlink(id, node.parent);
        let mut gone = node.children;
        while let Some(id) = gone.pop() {
            if let Some(node) = self.nodes.remove(&id) {
                gone.extend(node.children);
            }
        }
    }

    pub fn get(&self, id: u64) -> Option<&Node> {
        self.nodes.get(&id)
    }

    /// The node's place among its parent's children; 0 for the root.
    pub fn index_of(&self, node: &Node) -> usize {
        node.parent
            .and_then(|parent| self.nodes.get(&parent))
            .and_then(|parent| parent.children.iter().position(|&child| child == node.id))
            .unwrap_or(0)
    }

    /// Visits every node of the tree, parents first and children in order, with its index.
    pub fn walk<'a>(&'a self, mut visit: impl FnMut(&'a Node, usize)) {
        let mut stack: Vec<(&[u64], usize)> = Vec::new();
        if let Some(root) = self.nodes.get(&ROOT) {
            visit(root, 0);
            stack.push((&root.children, 0));
        }
        while let Some(top) = stack.last_mut() {
            let (children, at) = (top.0, top.1);
            let Some(child) = children.get(at) else {
                stack.pop();
                continue;
            };
            top.1 += 1;
            if let Some(node) = self.nodes.get(child) {
                visit(node, at);
                stack.push((&node.children, 0));
            }
        }
    }

    /// The folder at `id`, for a node to go in: never the root.
    fn folder_for_child(&self, id: u64) -> io::Result<&Node> {
        let parent = self.nodes.get(&id).ok_or_else(|| error(PARENT_NOT_FOUND))?;
        if !parent.is_folder() {
            return Err(error(NOT_A_FOLDER));
        }
        if id == ROOT {
            return Err(error(PERMANENT));
        }
        Ok(parent)
    }

    /// Adds a bookmark, or a folder for no `url`, at `index` of `parent` or last; its parent's children change at `now`.
    pub fn create(
        &mut self,
        parent: u64,
        index: Option<i64>,
        title: &str,
        url: Option<&str>,
        now: i64,
    ) -> io::Result<u64> {
        let count = self.folder_for_child(parent)?.children.len();
        let index = match index {
            Some(index) => usize::try_from(index)
                .ok()
                .filter(|&index| index <= count)
                .ok_or_else(|| error(OUT_OF_BOUNDS))?,
            None => count,
        };
        let id = self.next_id;
        self.place(
            Node {
                id,
                parent: Some(parent),
                title: title.to_owned(),
                url: url.map(str::to_owned),
                date_added: Some(now),
                date_group_modified: url.is_none().then_some(now),
                children: Vec::new(),
            },
            index,
        );
        self.children_changed(parent, now);
        let mut records = Vec::with_capacity(128);
        put(&mut records, &self.nodes[&id], index);
        self.put_with_index(&mut records, parent);
        self.write(&records)?;
        Ok(id)
    }

    fn children_changed(&mut self, folder: u64, now: i64) {
        if let Some(folder) = self.nodes.get_mut(&folder) {
            folder.date_group_modified = Some(now);
        }
    }

    fn put_with_index(&self, records: &mut Vec<u8>, id: u64) {
        let node = &self.nodes[&id];
        put(records, node, self.index_of(node));
    }

    /// Moves a node to `index` of `parent`, both counted before it leaves its place, as Chrome does; None when it
    /// already is there.
    pub fn move_to(
        &mut self,
        id: u64,
        parent: Option<u64>,
        index: Option<i64>,
        now: i64,
    ) -> io::Result<Option<Moved>> {
        let node = self.nodes.get(&id).ok_or_else(|| error(NOT_FOUND))?;
        if permanent(id) {
            return Err(error(PERMANENT));
        }
        let old_parent = node.parent.unwrap_or(ROOT);
        let old_index = self.index_of(node);
        let parent = parent.unwrap_or(old_parent);
        let count = self.folder_for_child(parent)?.children.len();
        let mut ancestor = Some(parent);
        while let Some(at) = ancestor {
            if at == id {
                return Err(error(INTO_ITSELF));
            }
            ancestor = self.nodes.get(&at).and_then(|node| node.parent);
        }
        let mut index = match index {
            Some(index) if index < 0 => return Err(error(NEGATIVE_INDEX)),
            Some(index) => usize::try_from(index)
                .ok()
                .filter(|&index| index <= count)
                .ok_or_else(|| error(OUT_OF_BOUNDS))?,
            None => count,
        };
        if parent == old_parent {
            if index == old_index || index == old_index + 1 {
                return Ok(None);
            }
            if index > old_index {
                index -= 1;
            }
        }
        self.unlink(id, Some(old_parent));
        let folder = self.nodes.get_mut(&parent).expect("checked above");
        folder.children.insert(index, id);
        folder.date_group_modified = Some(now);
        self.nodes.get_mut(&id).expect("checked above").parent = Some(parent);
        let mut records = Vec::with_capacity(128);
        put(&mut records, &self.nodes[&id], index);
        self.put_with_index(&mut records, parent);
        self.write(&records)?;
        Ok(Some(Moved {
            old_parent,
            old_index,
            parent,
            index,
        }))
    }

    /// Sets the title or url given, and whether either changed.
    pub fn update(&mut self, id: u64, title: Option<&str>, url: Option<&str>) -> io::Result<bool> {
        let node = self.nodes.get_mut(&id).ok_or_else(|| error(NOT_FOUND))?;
        if permanent(id) {
            return Err(error(PERMANENT));
        }
        if url.is_some() && node.is_folder() {
            return Err(error(FOLDER_URL));
        }
        let mut changed = false;
        if let Some(title) = title.filter(|&title| title != node.title) {
            title.clone_into(&mut node.title);
            changed = true;
        }
        if let Some(url) = url.filter(|&url| node.url.as_deref() != Some(url)) {
            node.url = Some(url.to_owned());
            changed = true;
        }
        if changed {
            let mut records = Vec::with_capacity(128);
            self.put_with_index(&mut records, id);
            self.write(&records)?;
        }
        Ok(changed)
    }

    /// Removes a bookmark or an empty folder, or with `recursive` a folder and all it holds.
    pub fn remove(&mut self, id: u64, recursive: bool) -> io::Result<()> {
        let node = self.nodes.get(&id).ok_or_else(|| error(NOT_FOUND))?;
        if permanent(id) {
            return Err(error(PERMANENT));
        }
        if !recursive && !node.children.is_empty() {
            return Err(error(NOT_EMPTY));
        }
        self.detach(id);
        let mut record = [0; 9];
        record[0] = REMOVE;
        record[1..].copy_from_slice(&id.to_le_bytes());
        self.write(&record)
    }

    /// Fills a store never written with an older store's bookmarks, under new ids but the permanent folders'. A
    /// bookmark of no known folder, or of the root, goes to Other bookmarks, and so does a parent cycle, broken at its
    /// node first in the older store's order. Synced, directory included, before it returns: the caller may drop its copy.
    pub fn import(&mut self, nodes: &[Imported<'_>]) -> io::Result<()> {
        if self.written {
            return Ok(());
        }
        let folders: HashSet<&str> = nodes
            .iter()
            .filter(|node| node.url.is_none())
            .map(|node| node.id)
            .chain(["1", "2"])
            .collect();
        let mut children: HashMap<&str, Vec<&Imported<'_>>> = HashMap::new();
        let mut parents: HashMap<&str, &str> = HashMap::new();
        for node in nodes {
            if matches!(node.id, "0" | "1" | "2") {
                continue;
            }
            let parent = node
                .parent
                .filter(|&parent| parent != node.id && folders.contains(parent))
                .unwrap_or("2");
            parents.insert(node.id, parent);
            children.entry(parent).or_default().push(node);
        }
        for list in children.values_mut() {
            list.sort_by_key(|node| node.index);
        }
        let by_id: HashMap<&str, &Imported<'_>> =
            nodes.iter().map(|node| (node.id, node)).collect();
        let mut placed = HashSet::new();
        let mut strays = nodes
            .iter()
            .filter(|node| !matches!(node.id, "0" | "1" | "2"));
        let mut stack = vec![("2", OTHER), ("1", BAR)];
        loop {
            while let Some((legacy, parent)) = stack.pop() {
                for node in children.remove(legacy).unwrap_or_default() {
                    if placed.insert(node.id) {
                        self.import_node(node, parent, &mut stack);
                    }
                }
            }
            // What is left is a cycle, which no permanent folder reaches, or hangs off one: the first node left, in the
            // older store's order, leads up to the cycle node that breaks it.
            let Some(stray) = strays.find(|node| !placed.contains(node.id)) else {
                break;
            };
            let mut walked = HashSet::new();
            let mut at = stray.id;
            while walked.insert(at)
                && let Some(&parent) = parents.get(at)
            {
                at = parent;
            }
            placed.insert(at);
            self.import_node(by_id[at], OTHER, &mut stack);
        }
        self.compact()?;
        sync(&File::open(&self.dir)?)
    }

    fn import_node<'a>(
        &mut self,
        node: &Imported<'a>,
        parent: u64,
        stack: &mut Vec<(&'a str, u64)>,
    ) {
        let id = self.next_id;
        self.place(
            Node {
                id,
                parent: Some(parent),
                title: node.title.to_owned(),
                url: node.url.map(str::to_owned),
                date_added: node.date_added,
                date_group_modified: node.date_group_modified,
                children: Vec::new(),
            },
            usize::MAX,
        );
        if node.url.is_none() {
            stack.push((node.id, id));
        }
    }

    /// Appends `records` to the log, then compacts it once it outgrows twice its last compaction. The first write
    /// compacts instead, so the log starts with the permanent folders' dates.
    fn write(&mut self, records: &[u8]) -> io::Result<()> {
        let Some(log) = self.log.as_mut() else {
            return self.compact();
        };
        if self.torn {
            log.set_len(self.log_len)?;
        }
        // Until the write returns, the log may end in part of these records.
        self.torn = true;
        log.write_all(records)?;
        self.torn = false;
        self.log_len += records.len() as u64;
        if self.log_len > 2 * self.compacted_len.max(COMPACT_FLOOR) {
            self.compact()?;
        }
        Ok(())
    }

    /// Replaces the log with the tree, a record per node, parents first.
    fn compact(&mut self) -> io::Result<()> {
        let mut bytes = Vec::with_capacity(usize::try_from(self.compacted_len).unwrap_or(0) + 4096);
        self.walk(|node, index| put(&mut bytes, node, index));
        replace_file(&self.path, &[&bytes], true)?;
        self.log = Some(OpenOptions::new().append(true).open(&self.path)?);
        self.written = true;
        self.torn = false;
        self.log_len = bytes.len() as u64;
        self.compacted_len = self.log_len;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("lilo-bookmarks-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn titles(bookmarks: &Bookmarks, folder: u64) -> Vec<&str> {
        bookmarks.nodes[&folder]
            .children
            .iter()
            .map(|id| bookmarks.nodes[id].title.as_str())
            .collect()
    }

    fn bookmark(bookmarks: &mut Bookmarks, parent: u64, title: &str) -> u64 {
        bookmarks
            .create(parent, None, title, Some("https://example.com/"), 1)
            .unwrap()
    }

    fn message(result: io::Result<impl std::fmt::Debug>) -> String {
        result.unwrap_err().to_string()
    }

    #[test]
    fn a_move_counts_its_index_before_the_node_leaves_its_place() {
        let dir = temp_dir("move");
        let mut bookmarks = Bookmarks::open(&dir, 1).unwrap();
        let [a, _, c, _] = ["a", "b", "c", "d"].map(|title| bookmark(&mut bookmarks, BAR, title));

        assert_eq!(
            bookmarks.move_to(c, None, Some(0), 2).unwrap(),
            Some(Moved {
                old_parent: BAR,
                old_index: 2,
                parent: BAR,
                index: 0
            })
        );
        assert_eq!(titles(&bookmarks, BAR), ["c", "a", "b", "d"]);
        // Past b: the index counts a, which then leaves.
        assert_eq!(
            bookmarks
                .move_to(a, None, Some(3), 3)
                .unwrap()
                .unwrap()
                .index,
            2
        );
        assert_eq!(titles(&bookmarks, BAR), ["c", "b", "a", "d"]);
        assert_eq!(bookmarks.move_to(a, None, Some(3), 4).unwrap(), None);
        assert_eq!(bookmarks.move_to(a, None, Some(2), 4).unwrap(), None);
        assert_eq!(
            bookmarks.move_to(a, Some(OTHER), None, 5).unwrap(),
            Some(Moved {
                old_parent: BAR,
                old_index: 2,
                parent: OTHER,
                index: 0
            })
        );
        assert_eq!(titles(&bookmarks, BAR), ["c", "b", "d"]);
        assert_eq!(bookmarks.nodes[&OTHER].date_group_modified, Some(5));

        assert_eq!(
            message(bookmarks.move_to(c, Some(OTHER), Some(2), 6)),
            OUT_OF_BOUNDS
        );
        assert!(message(bookmarks.move_to(c, Some(OTHER), Some(-1), 6)).ends_with("least 0."));
        assert_eq!(
            message(bookmarks.move_to(BAR, Some(OTHER), None, 6)),
            PERMANENT
        );
        assert_eq!(
            message(bookmarks.move_to(c, Some(ROOT), None, 6)),
            PERMANENT
        );
        assert_eq!(
            message(bookmarks.move_to(c, Some(a), None, 6)),
            NOT_A_FOLDER
        );
        assert_eq!(
            message(bookmarks.move_to(c, Some(99), None, 6)),
            PARENT_NOT_FOUND
        );
        assert_eq!(titles(&bookmarks, BAR), ["c", "b", "d"]);
    }

    #[test]
    fn a_folder_never_moves_into_itself_or_its_subtree() {
        let dir = temp_dir("cycle");
        let mut bookmarks = Bookmarks::open(&dir, 1).unwrap();
        let folder = bookmarks.create(BAR, None, "folder", None, 1).unwrap();
        let child = bookmarks.create(folder, None, "child", None, 1).unwrap();

        assert_eq!(
            message(bookmarks.move_to(folder, Some(child), None, 2)),
            INTO_ITSELF
        );
        assert_eq!(
            message(bookmarks.move_to(folder, Some(folder), None, 2)),
            INTO_ITSELF
        );
        assert_eq!(bookmarks.nodes[&folder].parent, Some(BAR));
        assert_eq!(bookmarks.nodes[&child].parent, Some(folder));
    }

    #[test]
    fn create_places_and_dates_and_refuses_what_chrome_refuses() {
        let dir = temp_dir("create");
        let mut bookmarks = Bookmarks::open(&dir, 1).unwrap();
        bookmark(&mut bookmarks, BAR, "a");
        let b = bookmarks.create(BAR, Some(0), "b", None, 7).unwrap();
        assert_eq!(titles(&bookmarks, BAR), ["b", "a"]);
        assert_eq!(bookmarks.nodes[&b].date_added, Some(7));
        assert_eq!(bookmarks.nodes[&BAR].date_group_modified, Some(7));
        assert_eq!(
            message(bookmarks.create(BAR, Some(3), "c", None, 8)),
            OUT_OF_BOUNDS
        );
        assert_eq!(
            message(bookmarks.create(ROOT, None, "c", None, 8)),
            PERMANENT
        );
        assert_eq!(
            message(bookmarks.create(99, None, "c", None, 8)),
            PARENT_NOT_FOUND
        );
        let a = bookmarks.nodes[&BAR].children[1];
        assert_eq!(
            message(bookmarks.create(a, None, "c", None, 8)),
            NOT_A_FOLDER
        );
    }

    #[test]
    fn remove_takes_a_subtree_only_when_asked_and_never_a_permanent_folder() {
        let dir = temp_dir("remove");
        let mut bookmarks = Bookmarks::open(&dir, 1).unwrap();
        let folder = bookmarks.create(BAR, None, "folder", None, 1).unwrap();
        let child = bookmarks.create(folder, None, "child", None, 1).unwrap();
        let grandchild = bookmark(&mut bookmarks, child, "grandchild");
        bookmark(&mut bookmarks, BAR, "sibling");

        assert_eq!(message(bookmarks.remove(folder, false)), NOT_EMPTY);
        assert_eq!(message(bookmarks.remove(OTHER, true)), PERMANENT);
        assert_eq!(message(bookmarks.remove(99, true)), NOT_FOUND);
        bookmarks.remove(folder, true).unwrap();
        assert!(
            [folder, child, grandchild]
                .iter()
                .all(|id| bookmarks.get(*id).is_none())
        );
        assert_eq!(titles(&bookmarks, BAR), ["sibling"]);
    }

    #[test]
    fn update_changes_what_differs_and_never_a_folders_url() {
        let dir = temp_dir("update");
        let mut bookmarks = Bookmarks::open(&dir, 1).unwrap();
        let a = bookmark(&mut bookmarks, BAR, "a");
        let folder = bookmarks.create(BAR, None, "folder", None, 1).unwrap();

        assert!(!bookmarks.update(a, Some("a"), None).unwrap());
        assert!(
            bookmarks
                .update(a, None, Some("https://example.org/"))
                .unwrap()
        );
        assert_eq!(
            message(bookmarks.update(folder, None, Some("https://example.org/"))),
            FOLDER_URL
        );
        assert_eq!(message(bookmarks.update(BAR, Some("bar"), None)), PERMANENT);
        assert_eq!(
            bookmarks.nodes[&a].url.as_deref(),
            Some("https://example.org/")
        );
    }

    #[test]
    fn the_tree_survives_a_reopen_a_torn_record_and_compactions() {
        let dir = temp_dir("reopen");
        let untouched = Bookmarks::open(&dir, 1).unwrap();
        drop(untouched);
        assert!(
            !dir.join("bookmarks.log").exists(),
            "an untouched store writes nothing"
        );

        let mut bookmarks = Bookmarks::open(&dir, 10).unwrap();
        let folder = bookmarks.create(OTHER, None, "folder", None, 1).unwrap();
        let ids: Vec<u64> = (0..400)
            .map(|at| bookmark(&mut bookmarks, folder, &format!("{at}")))
            .collect();
        for (at, &id) in ids.iter().enumerate().step_by(3) {
            bookmarks
                .move_to(id, Some(if at % 2 == 0 { BAR } else { folder }), Some(0), 2)
                .unwrap();
        }
        bookmarks.update(ids[1], Some("renamed"), None).unwrap();
        bookmarks.remove(ids[2], false).unwrap();
        assert!(
            bookmarks.compacted_len > 0,
            "the log compacted along the way"
        );
        let before = (
            titles(&bookmarks, BAR).join(","),
            titles(&bookmarks, folder).join(","),
        );
        let next_id = bookmarks.next_id;
        drop(bookmarks);
        let mut log = OpenOptions::new()
            .append(true)
            .open(dir.join("bookmarks.log"))
            .unwrap();
        log.write_all(&[PUT, 9, 0, 0]).unwrap();

        let mut bookmarks = Bookmarks::open(&dir, 99).unwrap();
        let dates = |id: u64| {
            let node = &bookmarks.nodes[&id];
            (node.date_added, node.date_group_modified)
        };
        assert_eq!(
            [dates(ROOT), dates(BAR), dates(OTHER)],
            [(Some(10), None), (Some(10), Some(2)), (Some(10), Some(1))],
            "the permanent folders keep the dates of their first write, and of their children's last change"
        );
        assert_eq!(
            (
                titles(&bookmarks, BAR).join(","),
                titles(&bookmarks, folder).join(",")
            ),
            before
        );
        assert_eq!(bookmarks.next_id, next_id);
        let last = bookmark(&mut bookmarks, BAR, "after the tear");
        drop(bookmarks);
        let bookmarks = Bookmarks::open(&dir, 1).unwrap();
        assert_eq!(bookmarks.nodes[&last].title, "after the tear");
        assert_eq!(bookmarks.nodes[&BAR].children.last(), Some(&last));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_import_keeps_the_order_moves_strays_and_cycles_to_other_bookmarks_and_runs_once() {
        let dir = temp_dir("import");
        let row = |id, parent, index, url| Imported {
            id,
            parent,
            index,
            title: id,
            url,
            date_added: Some(5),
            date_group_modified: None,
        };
        let url = Some("https://example.com/");
        let legacy = [
            row("0", None, 0, None),
            row("1", Some("0"), 0, None),
            row("2", Some("0"), 1, None),
            row("b", Some("1"), 4, url),
            row("folder", Some("1"), 1, None),
            row("a", Some("folder"), 0, url),
            row("stray", None, 0, url),
            row("lost", Some("gone"), 0, url),
            row("under a bookmark", Some("b"), 0, url),
            row("in a cycle", Some("cycle 2"), 1, url),
            row("cycle 1", Some("cycle 2"), 0, None),
            row("cycle 2", Some("cycle 1"), 0, None),
        ];
        let mut bookmarks = Bookmarks::open(&dir, 1).unwrap();
        bookmarks.import(&legacy).unwrap();
        let check = |bookmarks: &Bookmarks| {
            assert_eq!(titles(bookmarks, BAR), ["folder", "b"]);
            let folder = bookmarks.nodes[&BAR].children[0];
            assert_eq!(titles(bookmarks, folder), ["a"]);
            assert_eq!(
                titles(bookmarks, OTHER),
                ["stray", "lost", "under a bookmark", "cycle 2"],
                "the cycle breaks where the first node it holds, in the older store's order, reaches it"
            );
            let cycle_2 = bookmarks.nodes[&OTHER].children[3];
            assert_eq!(titles(bookmarks, cycle_2), ["cycle 1", "in a cycle"]);
            let cycle_1 = bookmarks.nodes[&cycle_2].children[0];
            assert!(bookmarks.nodes[&cycle_1].children.is_empty());
            assert_eq!(bookmarks.nodes.len(), 12, "no bookmark is dropped");
        };
        check(&bookmarks);
        drop(bookmarks);

        let mut bookmarks = Bookmarks::open(&dir, 1).unwrap();
        check(&bookmarks);
        bookmarks.import(&legacy).unwrap();
        check(&bookmarks);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
