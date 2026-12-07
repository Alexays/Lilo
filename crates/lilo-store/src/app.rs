//! The app's own state, beside every profile's: the windows that reopen at launch, each by its number, and the index of
//! every profile's spaces, so the space switcher lists a profile whose stores are closed. Also the moves of a tab to
//! another profile that began and did not end, which the app finishes at launch. Served from memory; each change is a
//! record appended to `app.log` through the writer thread of `log`, rewritten whole once it outgrows twice its last
//! rewrite. A private space never reaches the log, nor a window showing one.
//!
//! Record, little endian, after its kind (u8); ids and strings as in `tabs`. `SPACE`: id, profile, archive hours,
//! created, modified (i64), name, icon, color, color mode, material; a new space goes last. `SPACE_REMOVE`: id.
//! `ORDER`: count (u32) and the ids of the spaces in order. `WINDOW`: number (u64), space (optional id), frame.
//! `WINDOW_REMOVE`: number. `MOVE`: tab, from space, target space, flags (u8: 1 allows pinned, 2 is a tab). `MOVE_END`: tab.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use crate::log::Log;
use crate::tabs::{Id, SpaceProps};

const SPACE: u8 = 1;
const SPACE_REMOVE: u8 = 2;
const ORDER: u8 = 3;
const WINDOW: u8 = 4;
const WINDOW_REMOVE: u8 = 5;
const MOVE: u8 = 6;
const MOVE_END: u8 = 7;
const NONE32: u32 = u32::MAX;
/// A log under this many bytes never compacts.
const COMPACT_FLOOR: u64 = 16 * 1024;

/// A space as the index keeps it; `props.sort_order` is its place among the persistent spaces.
#[derive(Clone, Debug, PartialEq)]
pub struct IndexedSpace {
    pub id: Id,
    pub profile: Id,
    pub props: SpaceProps,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    pub frame: Box<str>,
    pub space: Option<Id>,
}

/// A tab or folder on its way to a space of another profile: its target adopted it, its source may still hold it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Move {
    pub id: Id,
    pub from: Id,
    pub target: Id,
    pub allows_pinned: bool,
    pub is_tab: bool,
}

#[derive(Debug)]
pub struct App {
    /// The persistent spaces in order, then the private ones as they came.
    spaces: Vec<IndexedSpace>,
    windows: BTreeMap<u64, Window>,
    moves: Vec<Move>,
    log: Log,
    log_len: u64,
    compacted_len: u64,
}

fn put_id(out: &mut Vec<u8>, id: Id) {
    out.extend_from_slice(&id.to_le_bytes());
}

fn put_i64(out: &mut Vec<u8>, value: i64) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_str(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(
        &u32::try_from(text.len())
            .expect("a string under 4 GiB")
            .to_le_bytes(),
    );
    out.extend_from_slice(text.as_bytes());
}

fn put_space(out: &mut Vec<u8>, space: &IndexedSpace) {
    out.push(SPACE);
    put_id(out, space.id);
    put_id(out, space.profile);
    let props = &space.props;
    put_i64(out, props.archive_after_hours);
    put_i64(out, props.created_at);
    put_i64(out, props.modified_at);
    for text in [
        &props.name,
        &props.icon,
        &props.color,
        &props.color_mode,
        &props.material,
    ] {
        put_str(out, text);
    }
}

fn put_window(out: &mut Vec<u8>, number: u64, window: &Window) {
    out.push(WINDOW);
    out.extend_from_slice(&number.to_le_bytes());
    match window.space {
        Some(space) => {
            out.push(1);
            put_id(out, space);
        }
        None => out.push(0),
    }
    put_str(out, &window.frame);
}

fn put_move(out: &mut Vec<u8>, moved: &Move) {
    out.push(MOVE);
    put_id(out, moved.id);
    put_id(out, moved.from);
    put_id(out, moved.target);
    out.push(u8::from(moved.allows_pinned) | u8::from(moved.is_tab) << 1);
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, length: usize) -> Option<&[u8]> {
        let slice = self.bytes.get(self.at..self.at.checked_add(length)?)?;
        self.at += length;
        Some(slice)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|bytes| bytes[0])
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn i64(&mut self) -> Option<i64> {
        self.u64().map(u64::cast_signed)
    }

    fn id(&mut self) -> Option<Id> {
        Some(u128::from_le_bytes(self.take(16)?.try_into().ok()?))
    }

    fn text(&mut self) -> Option<Box<str>> {
        let length = self.u32()?;
        if length == NONE32 {
            return None;
        }
        let bytes = self.take(length as usize)?;
        Some(std::str::from_utf8(bytes).ok()?.into())
    }
}

impl App {
    /// Opens the state kept in `dir`; none when it was never written.
    pub fn open(dir: &Path) -> io::Result<Self> {
        let path = dir.join("app.log");
        let mut app = Self {
            spaces: Vec::new(),
            windows: BTreeMap::new(),
            moves: Vec::new(),
            log: Log::new(path.clone(), 0),
            log_len: 0,
            compacted_len: 0,
        };
        match std::fs::read(&path) {
            Ok(bytes) => {
                let mut reader = Reader {
                    bytes: &bytes,
                    at: 0,
                };
                let mut valid = 0;
                while app.replay_one(&mut reader).is_some() {
                    valid = reader.at;
                }
                app.renumber();
                app.log = Log::new(path, valid as u64);
                app.log_len = valid as u64;
                app.compacted_len = app.log_len;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        Ok(app)
    }

    fn replay_one(&mut self, reader: &mut Reader<'_>) -> Option<()> {
        match reader.u8()? {
            SPACE => {
                let (id, profile) = (reader.id()?, reader.id()?);
                let mut props = SpaceProps {
                    archive_after_hours: reader.i64()?,
                    created_at: reader.i64()?,
                    modified_at: reader.i64()?,
                    ..SpaceProps::default()
                };
                props.name = reader.text()?;
                props.icon = reader.text()?;
                props.color = reader.text()?;
                props.color_mode = reader.text()?;
                props.material = reader.text()?;
                self.place_space(IndexedSpace { id, profile, props });
            }
            SPACE_REMOVE => {
                let id = reader.id()?;
                self.spaces.retain(|space| space.id != id);
            }
            ORDER => {
                let mut order = Vec::new();
                for _ in 0..reader.u32()? {
                    order.push(reader.id()?);
                }
                self.order(&order);
            }
            WINDOW => {
                let number = reader.u64()?;
                let space = match reader.u8()? {
                    0 => None,
                    1 => Some(reader.id()?),
                    _ => return None,
                };
                let frame = reader.text()?;
                self.windows.insert(number, Window { frame, space });
            }
            WINDOW_REMOVE => {
                let number = reader.u64()?;
                self.windows.remove(&number);
            }
            MOVE => {
                let (id, from, target) = (reader.id()?, reader.id()?, reader.id()?);
                let flags = reader.u8()?;
                self.moves.retain(|moved| moved.id != id);
                self.moves.push(Move {
                    id,
                    from,
                    target,
                    allows_pinned: flags & 1 != 0,
                    is_tab: flags & 2 != 0,
                });
            }
            MOVE_END => {
                let id = reader.id()?;
                self.moves.retain(|moved| moved.id != id);
            }
            _ => return None,
        }
        Some(())
    }

    /// Replaces the space of that id where it stands, or puts a new one last among its kind.
    fn place_space(&mut self, space: IndexedSpace) {
        if let Some(slot) = self.spaces.iter_mut().find(|old| old.id == space.id) {
            *slot = space;
        } else if space.props.private {
            self.spaces.push(space);
        } else {
            let at = self.persistent_count();
            self.spaces.insert(at, space);
        }
    }

    fn persistent_count(&self) -> usize {
        self.spaces
            .iter()
            .take_while(|space| !space.props.private)
            .count()
    }

    /// Puts the persistent spaces `order` names first, in that order; the others keep theirs after.
    fn order(&mut self, order: &[Id]) {
        let rank = |id: Id| order.iter().position(|&at| at == id).unwrap_or(usize::MAX);
        let count = self.persistent_count();
        self.spaces[..count].sort_by_key(|space| rank(space.id));
    }

    /// Gives each space its place: the persistent ones in turn, a private one after them all.
    fn renumber(&mut self) {
        let count = self.persistent_count();
        for (at, space) in self.spaces.iter_mut().enumerate() {
            space.props.sort_order = i64::try_from(at.min(count)).unwrap_or(i64::MAX);
        }
    }

    fn write(&mut self, records: Vec<u8>) {
        self.log_len += records.len() as u64;
        self.log.append(records);
        if self.log_len > 2 * self.compacted_len.max(COMPACT_FLOOR) {
            self.compact();
        }
    }

    fn compact(&mut self) {
        let mut bytes = Vec::with_capacity(usize::try_from(self.compacted_len).unwrap_or(0) + 1024);
        for space in self.spaces.iter().filter(|space| !space.props.private) {
            put_space(&mut bytes, space);
        }
        for (&number, window) in &self.windows {
            put_window(&mut bytes, number, window);
        }
        for moved in &self.moves {
            put_move(&mut bytes, moved);
        }
        self.log_len = bytes.len() as u64;
        self.compacted_len = self.log_len;
        self.log.replace(bytes);
    }

    /// Every space, the persistent ones in order first.
    pub fn spaces(&self) -> &[IndexedSpace] {
        &self.spaces
    }

    pub fn space(&self, id: Id) -> Option<&IndexedSpace> {
        self.spaces.iter().find(|space| space.id == id)
    }

    /// Adds a space last among its kind, or replaces the one of that id in its place.
    pub fn put_space(&mut self, space: IndexedSpace) {
        let private = space.props.private;
        if self.space(space.id) == Some(&space) {
            return;
        }
        let mut records = Vec::new();
        if !private {
            put_space(&mut records, &space);
        }
        self.place_space(space);
        self.renumber();
        if !records.is_empty() {
            self.write(records);
        }
    }

    pub fn remove_space(&mut self, id: Id) -> Option<IndexedSpace> {
        let at = self.spaces.iter().position(|space| space.id == id)?;
        let removed = self.spaces.remove(at);
        self.renumber();
        if !removed.props.private {
            let mut records = vec![SPACE_REMOVE];
            put_id(&mut records, id);
            self.write(records);
        }
        Some(removed)
    }

    /// Moves a persistent space to `index` among the persistent ones; whether it moved.
    pub fn move_space(&mut self, id: Id, index: usize) -> bool {
        let count = self.persistent_count();
        let Some(from) = self.spaces[..count].iter().position(|space| space.id == id) else {
            return false;
        };
        let to = index.min(count - 1);
        if from == to {
            return false;
        }
        let space = self.spaces.remove(from);
        self.spaces.insert(to, space);
        self.renumber();
        let mut records = vec![ORDER];
        records.extend_from_slice(&u32::try_from(count).unwrap_or(0).to_le_bytes());
        for space in &self.spaces[..count] {
            put_id(&mut records, space.id);
        }
        self.write(records);
        true
    }

    /// The windows that reopen, by number.
    pub fn windows(&self) -> impl Iterator<Item = (u64, &Window)> {
        self.windows
            .iter()
            .map(|(&number, window)| (number, window))
    }

    /// Records the window `number` with its frame and the space it shows; one on a private space is left out, as the
    /// space ends with the app.
    pub fn put_window(&mut self, number: u64, window: Window) {
        let private = window
            .space
            .and_then(|id| self.space(id))
            .is_some_and(|space| space.props.private);
        if private {
            self.remove_window(number);
            return;
        }
        if self.windows.get(&number) == Some(&window) {
            return;
        }
        let mut records = Vec::new();
        put_window(&mut records, number, &window);
        self.windows.insert(number, window);
        self.write(records);
    }

    pub fn remove_window(&mut self, number: u64) {
        if self.windows.remove(&number).is_some() {
            let mut records = vec![WINDOW_REMOVE];
            records.extend_from_slice(&number.to_le_bytes());
            self.write(records);
        }
    }

    /// The moves that began and did not end, oldest first.
    pub fn moves(&self) -> &[Move] {
        &self.moves
    }

    pub fn begin_move(&mut self, moved: Move) {
        self.moves.retain(|old| old.id != moved.id);
        let mut records = Vec::new();
        put_move(&mut records, &moved);
        self.moves.push(moved);
        self.write(records);
    }

    pub fn end_move(&mut self, id: Id) {
        let before = self.moves.len();
        self.moves.retain(|moved| moved.id != id);
        if self.moves.len() < before {
            let mut records = vec![MOVE_END];
            put_id(&mut records, id);
            self.write(records);
        }
    }

    /// Waits until what was handed to the log is written and synced: an import's caller may then drop its copy.
    pub fn sync(&self) -> io::Result<()> {
        self.log.sync()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lilo-app-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn space(id: Id, name: &str, private: bool) -> IndexedSpace {
        IndexedSpace {
            id,
            profile: 100,
            props: SpaceProps {
                name: name.into(),
                private,
                created_at: 1,
                modified_at: 2,
                ..SpaceProps::default()
            },
        }
    }

    fn names(app: &App) -> Vec<(&str, i64)> {
        app.spaces()
            .iter()
            .map(|space| (&*space.props.name, space.props.sort_order))
            .collect()
    }

    #[test]
    fn spaces_and_windows_reopen_as_left_and_private_ones_never_do() {
        let dir = temp_dir("reopen");
        let mut app = App::open(&dir).unwrap();
        app.put_space(space(1, "Home", false));
        app.put_space(space(9, "Private", true));
        app.put_space(space(2, "Work", false));
        assert_eq!(
            names(&app),
            [("Home", 0), ("Work", 1), ("Private", 2)],
            "a private space stays after the persistent ones"
        );
        assert!(app.move_space(2, 0));
        let window = |space| Window {
            frame: "{{0, 0}, {800, 600}}".into(),
            space,
        };
        app.put_window(1, window(Some(2)));
        app.put_window(3, window(Some(1)));
        app.put_window(4, window(Some(9)));
        assert_eq!(
            app.windows().count(),
            2,
            "a window on a private space is left out"
        );
        app.remove_window(3);
        app.begin_move(Move {
            id: 50,
            from: 2,
            target: 1,
            allows_pinned: true,
            is_tab: true,
        });
        app.begin_move(Move {
            id: 51,
            from: 1,
            target: 2,
            allows_pinned: false,
            is_tab: false,
        });
        app.end_move(50);
        let mut renamed = space(1, "Home!", false);
        renamed.props.modified_at = 3;
        app.put_space(renamed);
        drop(app);

        let app = App::open(&dir).unwrap();
        assert_eq!(names(&app), [("Work", 0), ("Home!", 1)]);
        assert_eq!(app.windows().collect::<Vec<_>>(), [(1, &window(Some(2)))]);
        assert_eq!(
            app.moves().iter().map(|moved| moved.id).collect::<Vec<_>>(),
            [51]
        );
        assert!(!app.moves()[0].is_tab);
        drop(app);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_removed_space_leaves_its_place_and_the_log_compacts_to_what_is_left() {
        let dir = temp_dir("compact");
        let mut app = App::open(&dir).unwrap();
        for id in 1..=3 {
            app.put_space(space(id, &format!("S{id}"), false));
        }
        assert!(app.remove_space(2).is_some());
        assert_eq!(names(&app), [("S1", 0), ("S3", 1)]);
        let frame = "x".repeat(200);
        for at in 0..200 {
            app.put_window(
                1,
                Window {
                    frame: format!("{frame}{at}").into(),
                    space: Some(1),
                },
            );
        }
        assert!(app.compacted_len > 0, "the log compacted along the way");
        assert!(app.log_len < 2 * COMPACT_FLOOR);
        drop(app);
        let app = App::open(&dir).unwrap();
        assert_eq!(names(&app), [("S1", 0), ("S3", 1)]);
        assert_eq!(
            &*app.windows().next().unwrap().1.frame,
            format!("{frame}199")
        );
        drop(app);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
