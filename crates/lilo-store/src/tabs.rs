//! Tabs: a profile's spaces, each with its sidebar tree (pinned, unpinned and bookmarked sections of tabs and folders,
//! splits), its activation history and each window's active tab, plus the recently closed tabs and the tab archive, served
//! from memory. Every change is a few primitive records appended to `tabs.log` through the writer thread of `log`; replay
//! applies the same primitives, so what a reopen finds is what memory held. The writer rebuilds the log from its records
//! once it outgrows twice its last rebuild. A private space and all it holds never reach the log.
//!
//! Invariants hold by construction, never by a pass over the whole: a regular tab that closes leaves the tree, a split
//! keeps two to four open panes whose layout names exactly its children, a pinned or bookmarked tab keeps its home. The
//! one repair runs at load, for a log an older store or a torn write left.
//!
//! Record, little endian, after its kind (u8); an id is 16 bytes, an optional id a byte 0 or 1 and then the id, a string a
//! u32 length (`NONE32` for none) and its bytes. `SPACE`: id, flags (u8), sort order, archive hours, created, modified
//! (i64), name, icon, color, color mode, material. `TAB`: id, space, parent, section (u8), index (u32), viewed (i64,
//! `NO_TIME` for none), field count (u8) and each field's tag (u8) and string. `FOLDER`: id, space, parent, section,
//! index, name, color, flags (u8), layout. `PLACE`: id, space, parent, section, index. `SET`: id, tag, string. `VIEWED`:
//! id, time. `REMOVE` and `SPACE_REMOVE`: id. `ACTIVATE`: window (u64), space, tab (optional), time. `HISTORY`: space,
//! count (u32), ids. `CLOSED`: entry id (u64), time, count (u32), each tab's id, space, parent, section, index and fields.
//! `CLOSED_WINDOW`: entry id, time, space, tab (optional). `WINDOW_FORGET`: window (u64). `CLOSED_TAKE`: entry id. `ARCHIVE`: id, space, time, index (u32, `NONE32` for none), fields. `ARCHIVE_TAKE`: id.

mod links;
mod resize;

use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::path::Path;

use crate::log::Log;
use hashlink::LinkedHashSet;

pub type Id = u128;

/// Chrome's bound: a closed window counts as one entry.
pub const RECENTLY_CLOSED: usize = 25;
pub const ARCHIVE_PER_SPACE: usize = 200;
pub const ARCHIVE_MAX_AGE_MS: i64 = 30 * 86_400_000;
/// A root folder is at depth 1.
pub const MAX_FOLDER_DEPTH: usize = 5;
pub const MAX_PANES: usize = 4;

const SPACE: u8 = 1;
const SPACE_REMOVE: u8 = 2;
const TAB: u8 = 3;
const FOLDER: u8 = 4;
const PLACE: u8 = 5;
const SET: u8 = 6;
const VIEWED: u8 = 7;
const REMOVE: u8 = 8;
const ACTIVATE: u8 = 9;
const HISTORY: u8 = 10;
const CLOSED: u8 = 11;
const CLOSED_TAKE: u8 = 12;
const ARCHIVE: u8 = 13;
const ARCHIVE_TAKE: u8 = 14;
const CLOSED_WINDOW: u8 = 15;
const WINDOW_FORGET: u8 = 16;
const NONE32: u32 = u32::MAX;
const NO_TIME: i64 = i64::MIN;
/// A log under this many bytes never compacts: a few hundred changes cost less appended than rewritten.
const COMPACT_FLOOR: u64 = 64 * 1024;

pub const NOT_FOUND: &str = "no such tab or folder";
pub const SPACE_NOT_FOUND: &str = "no such space";
pub const CLOSED_TAB: &str = "the tab is closed";
pub const LOCKED: &str = "the tab is in a locked folder";

/// A tab's durable fields, each kept as the app gives it. A flag is set when present.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Field {
    Url,
    Title,
    FaviconColor,
    HomeUrl,
    HomeTitle,
    HomeFaviconColor,
    Kind,
    Cwd,
    ResumeCommand,
    CustomTitle,
    PageColor,
    AgentId,
    AgentSessionId,
    GitBranch,
    Closed,
    NeverSleep,
}

pub const FIELD_COUNT: usize = 16;

impl Field {
    pub const ALL: [Self; FIELD_COUNT] = [
        Self::Url,
        Self::Title,
        Self::FaviconColor,
        Self::HomeUrl,
        Self::HomeTitle,
        Self::HomeFaviconColor,
        Self::Kind,
        Self::Cwd,
        Self::ResumeCommand,
        Self::CustomTitle,
        Self::PageColor,
        Self::AgentId,
        Self::AgentSessionId,
        Self::GitBranch,
        Self::Closed,
        Self::NeverSleep,
    ];

    /// Its name in the app's JSON, as the interface's `Tab` spells it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Url => "url",
            Self::Title => "title",
            Self::FaviconColor => "faviconDominantColor",
            Self::HomeUrl => "homeURL",
            Self::HomeTitle => "homeTitle",
            Self::HomeFaviconColor => "homeFaviconDominantColor",
            Self::Kind => "kind",
            Self::Cwd => "cwd",
            Self::ResumeCommand => "resumeCommand",
            Self::CustomTitle => "customTitle",
            Self::PageColor => "pageColor",
            Self::AgentId => "agentId",
            Self::AgentSessionId => "agentSessionId",
            Self::GitBranch => "gitBranch",
            Self::Closed => "isClosed",
            Self::NeverSleep => "neverSleep",
        }
    }

    pub const fn is_flag(self) -> bool {
        matches!(self, Self::Closed | Self::NeverSleep)
    }

    fn from_tag(tag: u8) -> Option<Self> {
        Self::ALL.get(usize::from(tag)).copied()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tab {
    fields: [Option<Box<str>>; FIELD_COUNT],
}

impl Tab {
    pub fn get(&self, field: Field) -> Option<&str> {
        self.fields[field as usize].as_deref()
    }

    pub const fn flag(&self, field: Field) -> bool {
        self.fields[field as usize].is_some()
    }

    pub const fn closed(&self) -> bool {
        self.flag(Field::Closed)
    }

    /// Whether the value changed. A flag takes any value as set.
    pub fn set(&mut self, field: Field, value: Option<&str>) -> bool {
        let value = if field.is_flag() {
            value.map(|_| "")
        } else {
            value
        };
        let slot = &mut self.fields[field as usize];
        if slot.as_deref() == value {
            return false;
        }
        *slot = value.map(Box::from);
        true
    }

    pub fn fields(&self) -> impl Iterator<Item = (Field, &str)> {
        Field::ALL
            .into_iter()
            .filter_map(|field| Some((field, self.get(field)?)))
    }
}

/// How a split's panes tile the content: a binary tree of cuts with a tab per leaf.
#[derive(Clone, Debug, PartialEq)]
pub enum Layout {
    Pane(Id),
    /// `first` is the left part, or the top one when `vertical`, holding `ratio` of the length.
    Split {
        vertical: bool,
        ratio: f64,
        first: Box<Layout>,
        second: Box<Layout>,
    },
}

impl Layout {
    /// Tabs in reading order: top to bottom, then left to right.
    pub fn panes(&self) -> Vec<Id> {
        let mut panes = Vec::new();
        self.collect(&mut panes);
        panes
    }

    fn collect(&self, panes: &mut Vec<Id>) {
        match self {
            Self::Pane(id) => panes.push(*id),
            Self::Split { first, second, .. } => {
                first.collect(panes);
                second.collect(panes);
            }
        }
    }

    /// Cuts the `target` pane in two; `id` takes the left or top half when `before`.
    #[must_use]
    pub fn inserting(&self, id: Id, target: Id, vertical: bool, before: bool) -> Self {
        match self {
            Self::Pane(pane) if *pane == target => {
                let (first, second) = if before {
                    (Self::Pane(id), self.clone())
                } else {
                    (self.clone(), Self::Pane(id))
                };
                Self::Split {
                    vertical,
                    ratio: 0.5,
                    first: Box::new(first),
                    second: Box::new(second),
                }
            }
            Self::Pane(_) => self.clone(),
            Self::Split {
                vertical: cut,
                ratio,
                first,
                second,
            } => Self::Split {
                vertical: *cut,
                ratio: *ratio,
                first: Box::new(first.inserting(id, target, vertical, before)),
                second: Box::new(second.inserting(id, target, vertical, before)),
            },
        }
    }

    /// Drops a pane: the other side of its cut takes the whole cut. None when nothing is left.
    #[must_use]
    pub fn removing(&self, id: Id) -> Option<Self> {
        match self {
            Self::Pane(pane) => (*pane != id).then(|| self.clone()),
            Self::Split {
                vertical,
                ratio,
                first,
                second,
            } => {
                let Some(first) = first.removing(id) else {
                    return Some((**second).clone());
                };
                let Some(second) = second.removing(id) else {
                    return Some(first);
                };
                Some(Self::Split {
                    vertical: *vertical,
                    ratio: *ratio,
                    first: Box::new(first),
                    second: Box::new(second),
                })
            }
        }
    }

    #[must_use]
    pub fn mapping(&self, map: &impl Fn(Id) -> Id) -> Self {
        match self {
            Self::Pane(id) => Self::Pane(map(*id)),
            Self::Split {
                vertical,
                ratio,
                first,
                second,
            } => Self::Split {
                vertical: *vertical,
                ratio: *ratio,
                first: Box::new(first.mapping(map)),
                second: Box::new(second.mapping(map)),
            },
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Folder {
    pub name: Box<str>,
    pub color: Box<str>,
    pub collapsed: bool,
    /// Set on a split, whose children are exactly its panes, in the layout's reading order.
    pub split: Option<Layout>,
    /// Whether a locked folder may open with Touch ID; None for a folder with no lock.
    pub lock: Option<bool>,
    pub agent_owned: bool,
    /// Never logged: every launch starts with protected folders locked.
    pub unlocked: bool,
    pub children: Vec<Id>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Tab(Tab),
    Folder(Folder),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Section {
    Pinned,
    Unpinned,
    Bookmarked,
}

impl Section {
    pub const ALL: [Self; 3] = [Self::Pinned, Self::Unpinned, Self::Bookmarked];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Pinned => "pinned",
            Self::Unpinned => "unpinned",
            Self::Bookmarked => "bookmarked",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|section| section.name() == name)
    }

    const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Pinned),
            1 => Some(Self::Unpinned),
            2 => Some(Self::Bookmarked),
            _ => None,
        }
    }

    pub const fn saved(self) -> bool {
        !matches!(self, Self::Unpinned)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub space: Id,
    pub parent: Option<Id>,
    pub section: Section,
    /// When an open top-level unpinned tab was last left, or became one: the archive's clock. None elsewhere.
    pub viewed_at: Option<i64>,
    pub kind: Kind,
}

impl Node {
    pub const fn tab(&self) -> Option<&Tab> {
        match &self.kind {
            Kind::Tab(tab) => Some(tab),
            Kind::Folder(_) => None,
        }
    }

    pub const fn folder(&self) -> Option<&Folder> {
        match &self.kind {
            Kind::Folder(folder) => Some(folder),
            Kind::Tab(_) => None,
        }
    }

    pub fn open_tab(&self) -> bool {
        self.tab().is_some_and(|tab| !tab.closed())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpaceProps {
    pub name: Box<str>,
    pub icon: Box<str>,
    pub color: Box<str>,
    pub color_mode: Box<str>,
    pub material: Box<str>,
    /// Kept in memory only, with all it holds.
    pub private: bool,
    pub sort_order: i64,
    /// Idle hours before a top-level unpinned tab is archived; 0 never archives.
    pub archive_after_hours: i64,
    pub created_at: i64,
    pub modified_at: i64,
}

#[derive(Debug)]
pub struct Space {
    pub props: SpaceProps,
    roots: [Vec<Id>; 3],
    history: LinkedHashSet<Id>,
}

impl Space {
    pub fn roots(&self, section: Section) -> &[Id] {
        &self.roots[section as usize]
    }

    /// Most recently activated first, in any window, as stored in HISTORY records.
    pub fn history(&self) -> impl ExactSizeIterator<Item = &Id> {
        self.history.iter().rev()
    }
}

/// A tab as it was when it left the tree, with its place there.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub id: Id,
    pub space: Id,
    pub parent: Option<Id>,
    pub section: Section,
    pub index: u32,
    pub tab: Tab,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Closed {
    pub id: u64,
    pub at: i64,
    /// The tabs that left the tree: none for a closed window, whose tabs stay in its space.
    pub tabs: Vec<Placed>,
    /// A closed window's space and active tab, which a new window shows again.
    pub window: Option<(Id, Option<Id>)>,
}

impl Closed {
    /// The spaces it reopens into.
    pub fn spaces(&self) -> impl Iterator<Item = Id> + '_ {
        self.tabs
            .iter()
            .map(|placed| placed.space)
            .chain(self.window.map(|(space, _)| space))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Archived {
    pub id: Id,
    pub space: Id,
    pub at: i64,
    /// Its place in the unpinned list, where undoing a Clear puts it back.
    pub index: Option<u32>,
    pub tab: Tab,
}

/// Where a node goes among its siblings, counted without it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Insert {
    Index(usize),
    Anchored {
        fallback: usize,
        before: Option<Id>,
        after: Option<Id>,
    },
}

/// What an action changed, for the app to follow.
#[derive(Debug, Default)]
pub struct Changes {
    /// Spaces whose tree changed shape or folder content.
    pub spaces: Vec<Id>,
    /// Tabs whose fields changed, each field once.
    pub tabs: Vec<(Id, Field)>,
    /// Each window's active tab that changed, last value per window and space.
    pub active: Vec<(u64, Id, Option<Id>)>,
    pub closed: bool,
    /// Spaces whose archive changed.
    pub archive: Vec<Id>,
    /// Tabs gone from the tree, the recently closed and the archive alike: the app drops their saved page state.
    pub forget: Vec<Id>,
    /// Child lists the action reordered, each with the ids it held before.
    pub lists: Vec<(Siblings, Vec<Id>)>,
    /// Nodes that entered a space, created or moved in from another, their subtree with them.
    pub entered: Vec<Id>,
    /// Each node that left a space, removed or moved to another, subtree included: its space, id and whether a folder.
    pub left: Vec<(Id, Id, bool)>,
    /// Nodes whose whole record changed: a tab moved to another parent or section, a folder's own fields.
    pub upserted: Vec<Id>,
}

/// One child list: a folder's, or a section's roots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Siblings {
    pub space: Id,
    pub parent: Option<Id>,
    pub section: Section,
}

#[derive(Debug)]
pub struct Tabs {
    /// The profile the tabs belong to.
    pub profile: Id,
    spaces: HashMap<Id, Space>,
    nodes: HashMap<Id, Node>,
    active: HashMap<(u64, Id), Option<Id>>,
    /// Oldest first.
    closed: VecDeque<Closed>,
    next_closed: u64,
    /// Oldest first.
    archive: Vec<Archived>,
    changes: Changes,
    /// Ids that left a list during the action: forgotten at its end unless still somewhere.
    gone: Vec<Id>,
    /// The action's records, written at its end in one append.
    records: Vec<u8>,
    replaying: bool,
    log: Log,
    /// Whether the log exists: an import only fills a store never written.
    written: bool,
    /// The space each window shows, kept in memory: its sidebar hears the changes there.
    shown: HashMap<u64, Id>,
}

fn error(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

// MARK: - Encoding

fn put_id(out: &mut Vec<u8>, id: Id) {
    out.extend_from_slice(&id.to_le_bytes());
}

fn put_opt_id(out: &mut Vec<u8>, id: Option<Id>) {
    match id {
        Some(id) => {
            out.push(1);
            put_id(out, id);
        }
        None => out.push(0),
    }
}

fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_i64(out: &mut Vec<u8>, value: i64) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_str(out: &mut Vec<u8>, text: Option<&str>) {
    match text {
        Some(text) => {
            put_u32(
                out,
                u32::try_from(text.len()).expect("a string under 4 GiB"),
            );
            out.extend_from_slice(text.as_bytes());
        }
        None => put_u32(out, NONE32),
    }
}

fn put_fields(out: &mut Vec<u8>, tab: &Tab) {
    let at = out.len();
    out.push(0);
    for (field, value) in tab.fields() {
        out[at] += 1;
        out.push(field as u8);
        put_str(out, Some(value));
    }
}

fn put_layout(out: &mut Vec<u8>, layout: &Layout) {
    match layout {
        Layout::Pane(id) => {
            out.push(0);
            put_id(out, *id);
        }
        Layout::Split {
            vertical,
            ratio,
            first,
            second,
        } => {
            out.push(1);
            out.push(u8::from(*vertical));
            out.extend_from_slice(&ratio.to_le_bytes());
            put_layout(out, first);
            put_layout(out, second);
        }
    }
}

fn put_place(out: &mut Vec<u8>, id: Id, node: &Node, index: usize) {
    put_id(out, id);
    put_id(out, node.space);
    put_opt_id(out, node.parent);
    out.push(node.section as u8);
    put_u32(out, u32::try_from(index).unwrap_or(NONE32));
}

/// The record that recreates `node` at `index`, children aside.
fn put_node(out: &mut Vec<u8>, id: Id, node: &Node, index: usize) {
    match &node.kind {
        Kind::Tab(tab) => {
            out.push(TAB);
            put_place(out, id, node, index);
            put_i64(out, node.viewed_at.unwrap_or(NO_TIME));
            put_fields(out, tab);
        }
        Kind::Folder(folder) => {
            out.push(FOLDER);
            put_place(out, id, node, index);
            put_str(out, Some(&folder.name));
            put_str(out, Some(&folder.color));
            let flags = u8::from(folder.collapsed)
                | u8::from(folder.agent_owned) << 1
                | u8::from(folder.lock.is_some()) << 2
                | u8::from(folder.lock == Some(true)) << 3
                | u8::from(folder.split.is_some()) << 4;
            out.push(flags);
            if let Some(layout) = &folder.split {
                put_layout(out, layout);
            }
        }
    }
}

fn put_space(out: &mut Vec<u8>, id: Id, props: &SpaceProps) {
    out.push(SPACE);
    put_id(out, id);
    out.push(0);
    put_i64(out, props.sort_order);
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
        put_str(out, Some(text));
    }
}

fn put_placed(out: &mut Vec<u8>, placed: &Placed) {
    put_id(out, placed.id);
    put_id(out, placed.space);
    put_opt_id(out, placed.parent);
    out.push(placed.section as u8);
    put_u32(out, placed.index);
    put_fields(out, &placed.tab);
}

fn put_closed(out: &mut Vec<u8>, closed: &Closed) {
    if let Some((space, tab)) = closed.window {
        out.push(CLOSED_WINDOW);
        out.extend_from_slice(&closed.id.to_le_bytes());
        put_i64(out, closed.at);
        put_id(out, space);
        put_opt_id(out, tab);
        return;
    }
    out.push(CLOSED);
    out.extend_from_slice(&closed.id.to_le_bytes());
    put_i64(out, closed.at);
    put_u32(out, u32::try_from(closed.tabs.len()).unwrap_or(0));
    for placed in &closed.tabs {
        put_placed(out, placed);
    }
}

fn put_archived(out: &mut Vec<u8>, archived: &Archived) {
    out.push(ARCHIVE);
    put_id(out, archived.id);
    put_id(out, archived.space);
    put_i64(out, archived.at);
    put_u32(out, archived.index.unwrap_or(NONE32));
    put_fields(out, &archived.tab);
}

fn put_activate(out: &mut Vec<u8>, window: u64, space: Id, tab: Option<Id>, at: i64) {
    out.push(ACTIVATE);
    out.extend_from_slice(&window.to_le_bytes());
    put_id(out, space);
    put_opt_id(out, tab);
    put_i64(out, at);
}

fn put_history<'a>(out: &mut Vec<u8>, space: Id, history: impl ExactSizeIterator<Item = &'a Id>) {
    out.push(HISTORY);
    put_id(out, space);
    put_u32(out, u32::try_from(history.len()).unwrap_or(0));
    for &id in history {
        put_id(out, id);
    }
}

// MARK: - Decoding

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

#[expect(
    clippy::option_option,
    reason = "the outer None is a torn record, the inner one a value the record says is absent"
)]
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

    fn time(&mut self) -> Option<Option<i64>> {
        self.i64().map(|time| (time != NO_TIME).then_some(time))
    }

    fn id(&mut self) -> Option<Id> {
        Some(u128::from_le_bytes(self.take(16)?.try_into().ok()?))
    }

    fn opt_id(&mut self) -> Option<Option<Id>> {
        match self.u8()? {
            0 => Some(None),
            1 => self.id().map(Some),
            _ => None,
        }
    }

    fn section(&mut self) -> Option<Section> {
        Section::from_u8(self.u8()?)
    }

    fn str(&mut self) -> Option<Option<Box<str>>> {
        let length = self.u32()?;
        if length == NONE32 {
            return Some(None);
        }
        let bytes = self.take(length as usize)?;
        Some(Some(std::str::from_utf8(bytes).ok()?.into()))
    }

    fn text(&mut self) -> Option<Box<str>> {
        self.str()?
    }

    fn fields(&mut self) -> Option<Tab> {
        let mut tab = Tab::default();
        for _ in 0..self.u8()? {
            let field = Field::from_tag(self.u8()?)?;
            tab.fields[field as usize] = self.str()?;
        }
        Some(tab)
    }

    fn layout(&mut self, depth: usize) -> Option<Layout> {
        if depth > 2 * MAX_PANES {
            return None;
        }
        match self.u8()? {
            0 => self.id().map(Layout::Pane),
            1 => {
                let vertical = self.u8()? != 0;
                let ratio = f64::from_le_bytes(self.take(8)?.try_into().ok()?);
                Some(Layout::Split {
                    vertical,
                    ratio,
                    first: Box::new(self.layout(depth + 1)?),
                    second: Box::new(self.layout(depth + 1)?),
                })
            }
            _ => None,
        }
    }

    fn placed(&mut self) -> Option<Placed> {
        Some(Placed {
            id: self.id()?,
            space: self.id()?,
            parent: self.opt_id()?,
            section: self.section()?,
            index: self.u32()?,
            tab: self.fields()?,
        })
    }
}

impl Tabs {
    /// Opens the tabs kept in `dir`; a store never written holds no space. `now` starts the archive clock of a tab a
    /// repair puts at the root.
    pub fn open(dir: &Path, now: i64) -> io::Result<Self> {
        let path = dir.join("tabs.log");
        let mut tabs = Self::new(Log::new(path.clone(), 0));
        match std::fs::read(&path) {
            Ok(bytes) => {
                tabs.replaying = true;
                let valid = tabs.replay(&bytes) as u64;
                tabs.replaying = false;
                tabs.log = Log::new(path, valid);
                tabs.written = true;
                tabs.repair(now);
                tabs.changes = Changes::default();
                tabs.gone.clear();
                tabs.records.clear();
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        Ok(tabs)
    }

    fn new(log: Log) -> Self {
        Self {
            profile: 1,
            spaces: HashMap::new(),
            nodes: HashMap::new(),
            active: HashMap::new(),
            closed: VecDeque::new(),
            next_closed: 1,
            archive: Vec::new(),
            changes: Changes::default(),
            gone: Vec::new(),
            records: Vec::new(),
            replaying: false,
            log,
            written: false,
            shown: HashMap::new(),
        }
    }

    /// Applies the records of `bytes`, and how many bytes they took: the rest is a torn record.
    fn replay(&mut self, bytes: &[u8]) -> usize {
        let mut reader = Reader { bytes, at: 0 };
        loop {
            let start = reader.at;
            if self.replay_one(&mut reader).is_none() {
                return start;
            }
        }
    }

    fn replay_one(&mut self, reader: &mut Reader<'_>) -> Option<()> {
        match reader.u8()? {
            SPACE => {
                let id = reader.id()?;
                let _flags = reader.u8()?;
                let mut props = SpaceProps {
                    sort_order: reader.i64()?,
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
                self.put_space(id, props);
            }
            SPACE_REMOVE => {
                let id = reader.id()?;
                self.remove_space(id);
            }
            kind @ (TAB | FOLDER) => {
                let (id, space, parent, section, index) = (
                    reader.id()?,
                    reader.id()?,
                    reader.opt_id()?,
                    reader.section()?,
                    reader.u32()? as usize,
                );
                let (viewed_at, kind) = if kind == TAB {
                    let viewed = reader.time()?;
                    (viewed, Kind::Tab(reader.fields()?))
                } else {
                    let name = reader.text()?;
                    let color = reader.text()?;
                    let flags = reader.u8()?;
                    let split = if flags & 16 == 0 {
                        None
                    } else {
                        Some(reader.layout(0)?)
                    };
                    let folder = Folder {
                        name,
                        color,
                        collapsed: flags & 1 != 0,
                        agent_owned: flags & 2 != 0,
                        lock: (flags & 4 != 0).then_some(flags & 8 != 0),
                        split,
                        ..Folder::default()
                    };
                    (None, Kind::Folder(folder))
                };
                self.insert(
                    id,
                    Node {
                        space,
                        parent,
                        section,
                        viewed_at,
                        kind,
                    },
                    index,
                );
            }
            PLACE => {
                let (id, space, parent, section, index) = (
                    reader.id()?,
                    reader.id()?,
                    reader.opt_id()?,
                    reader.section()?,
                    reader.u32()? as usize,
                );
                self.place(id, space, parent, section, index);
            }
            SET => {
                let id = reader.id()?;
                let field = Field::from_tag(reader.u8()?)?;
                let value = reader.str()?;
                self.set(id, field, value.as_deref());
            }
            VIEWED => {
                let id = reader.id()?;
                let at = reader.time()?;
                self.set_viewed(id, at);
            }
            REMOVE => {
                let id = reader.id()?;
                self.remove(id);
            }
            ACTIVATE => {
                let window = reader.u64()?;
                let space = reader.id()?;
                let tab = reader.opt_id()?;
                let at = reader.i64()?;
                self.activate_raw(window, space, tab, at);
            }
            HISTORY => {
                let space = reader.id()?;
                let count = reader.u32()?;
                let mut history = Vec::new();
                for _ in 0..count {
                    history.push(reader.id()?);
                }
                self.set_history(space, history);
            }
            CLOSED => {
                let id = reader.u64()?;
                let at = reader.i64()?;
                let count = reader.u32()?;
                let mut tabs = Vec::new();
                for _ in 0..count {
                    tabs.push(reader.placed()?);
                }
                self.push_closed(Closed {
                    id,
                    at,
                    tabs,
                    window: None,
                });
            }
            WINDOW_FORGET => {
                let window = reader.u64()?;
                self.active.retain(|&(id, _), _| id != window);
            }
            CLOSED_WINDOW => {
                let id = reader.u64()?;
                let at = reader.i64()?;
                let window = Some((reader.id()?, reader.opt_id()?));
                self.push_closed(Closed {
                    id,
                    at,
                    tabs: Vec::new(),
                    window,
                });
            }
            CLOSED_TAKE => {
                let id = reader.u64()?;
                self.take_closed(id);
            }
            ARCHIVE => {
                let archived = Archived {
                    id: reader.id()?,
                    space: reader.id()?,
                    at: reader.i64()?,
                    index: Some(reader.u32()?).filter(|&index| index != NONE32),
                    tab: reader.fields()?,
                };
                self.add_archived(archived);
            }
            ARCHIVE_TAKE => {
                let id = reader.id()?;
                self.take_archived(id);
            }
            _ => return None,
        }
        Some(())
    }

    /// What a torn log or an older store may have left: a closed regular tab, a split whose layout and panes differ, an
    /// activation of a tab that left. Runs once, at load.
    fn repair(&mut self, now: i64) {
        let closed: Vec<Id> = self
            .nodes
            .iter()
            .filter(|(_, node)| !node.section.saved() && node.tab().is_some_and(Tab::closed))
            .map(|(&id, _)| id)
            .collect();
        for id in closed {
            self.detach_from_tree(id, false, now);
        }
        let splits: Vec<Id> = self
            .nodes
            .iter()
            .filter(|(_, node)| node.folder().is_some_and(|folder| folder.split.is_some()))
            .map(|(&id, _)| id)
            .collect();
        for id in splits {
            self.fix_split(id, now);
        }
        for (&id, space) in &mut self.spaces {
            space.history.retain(|tab| open_in(&self.nodes, id, *tab));
        }
        self.active
            .retain(|&(_, space), tab| tab.is_some_and(|id| open_in(&self.nodes, space, id)));
    }

    // MARK: - Reads

    pub fn space(&self, id: Id) -> Option<&Space> {
        self.spaces.get(&id)
    }

    pub fn spaces(&self) -> impl Iterator<Item = (Id, &Space)> {
        self.spaces.iter().map(|(&id, space)| (id, space))
    }

    pub fn node(&self, id: Id) -> Option<&Node> {
        self.nodes.get(&id)
    }

    /// The tab `window` shows in `space`: its own choice, or the space's last activated open
    /// unlocked tab, else the first open unlocked tab in sidebar order.
    pub fn active(&self, window: u64, space: Id) -> Option<Id> {
        match self.active.get(&(window, space)) {
            Some(tab) => *tab,
            None => self.last_open(window, space, None),
        }
    }

    /// The last activated open unlocked tab, else the first one in sidebar order: each time one no other window selects
    /// if there is one, and never `except`.
    fn last_open(&self, window: u64, space: Id, except: Option<Id>) -> Option<Id> {
        let elsewhere = |id| {
            self.shown().any(|(other, shown)| {
                let selected = self.active.get(&(other, shown)).copied().flatten();
                other != window && shown == space && selected == Some(id)
            })
        };
        let pick = |mut tabs: &mut dyn Iterator<Item = Id>| {
            let first = tabs.next()?;
            if !elsewhere(first) {
                return Some(first);
            }
            Iterator::find(&mut tabs, |&id| !elsewhere(id)).or(Some(first))
        };
        let history = self.space(space)?.history().copied();
        pick(&mut history.filter(|&id| {
            Some(id) != except && open_in(&self.nodes, space, id) && !self.locked(id)
        }))
        .or_else(|| {
            let sidebar = self.open_tabs(space).into_iter();
            pick(&mut sidebar.filter(|&id| Some(id) != except))
        })
    }

    /// Records the space `window` shows, none when it closed: its sidebar hears what changes there.
    /// Switching to a space clears a prior explicit `None` selection so any open unlocked tab shows.
    pub fn show(&mut self, window: u64, space: Option<Id>) {
        match space {
            Some(space) => {
                if self.shown.insert(window, space) != Some(space)
                    && self.active.get(&(window, space)) == Some(&None)
                {
                    self.active.remove(&(window, space));
                }
            }
            None => {
                self.shown.remove(&window);
            }
        }
    }

    pub fn shown_space(&self, window: u64) -> Option<Id> {
        self.shown.get(&window).copied()
    }

    /// Each window and the space it shows.
    pub fn shown(&self) -> impl Iterator<Item = (u64, Id)> {
        self.shown.iter().map(|(&window, &space)| (window, space))
    }

    pub fn recently_closed(&self) -> impl DoubleEndedIterator<Item = &Closed> {
        self.closed.iter()
    }

    pub fn archived(&self) -> &[Archived] {
        &self.archive
    }

    pub fn children(&self, space: Id, parent: Option<Id>, section: Section) -> &[Id] {
        match parent {
            Some(parent) => self
                .nodes
                .get(&parent)
                .and_then(Node::folder)
                .map_or(&[], |folder| &folder.children),
            None => self
                .spaces
                .get(&space)
                .map_or(&[], |space| space.roots(section)),
        }
    }

    pub fn index_of(&self, id: Id) -> usize {
        self.nodes.get(&id).map_or(0, |node| {
            self.children(node.space, node.parent, node.section)
                .iter()
                .position(|&child| child == id)
                .unwrap_or(0)
        })
    }

    /// Visits `space`'s nodes in sidebar order, parents first, with their index.
    pub fn walk(&self, space: Id, mut visit: impl FnMut(Id, &Node, usize)) {
        let Some(space) = self.spaces.get(&space) else {
            return;
        };
        for section in Section::ALL {
            self.walk_from(space.roots(section), &mut visit);
        }
    }

    /// Visits the nodes under folder `folder` as `walk` does.
    pub fn walk_folder(&self, folder: Id, mut visit: impl FnMut(Id, &Node, usize)) {
        if let Some(folder) = self.nodes.get(&folder).and_then(Node::folder) {
            self.walk_from(&folder.children, &mut visit);
        }
    }

    fn walk_from(&self, roots: &[Id], visit: &mut impl FnMut(Id, &Node, usize)) {
        let mut stack: Vec<(&[Id], usize)> = vec![(roots, 0)];
        while let Some(top) = stack.last_mut() {
            let (children, at) = (top.0, top.1);
            let Some(&id) = children.get(at) else {
                stack.pop();
                continue;
            };
            top.1 += 1;
            if let Some(node) = self.nodes.get(&id) {
                visit(id, node, at);
                if let Some(folder) = node.folder() {
                    stack.push((&folder.children, 0));
                }
            }
        }
    }

    /// The folder up the tree that holds `id` and has a lock, a locked one first: it hides everything inside it.
    pub fn protecting_folder(&self, id: Id) -> Option<Id> {
        let mut protecting = None;
        let mut parent = self.nodes.get(&id)?.parent;
        while let Some(at) = parent {
            let node = self.nodes.get(&at)?;
            let folder = node.folder()?;
            if folder.lock.is_some() {
                if !folder.unlocked {
                    return Some(at);
                }
                protecting.get_or_insert(at);
            }
            parent = node.parent;
        }
        protecting
    }

    pub fn locked(&self, id: Id) -> bool {
        self.protecting_folder(id).is_some_and(|folder| {
            self.nodes[&folder]
                .folder()
                .is_some_and(|folder| !folder.unlocked)
        })
    }

    fn knows(&self, id: Id) -> bool {
        self.nodes.contains_key(&id)
            || self
                .closed
                .iter()
                .any(|closed| closed.tabs.iter().any(|placed| placed.id == id))
            || self.archive.iter().any(|archived| archived.id == id)
    }

    fn durable(&self, space: Id) -> bool {
        !self.replaying
            && self
                .spaces
                .get(&space)
                .is_some_and(|space| !space.props.private)
    }

    fn depth(&self, id: Option<Id>) -> usize {
        let mut depth = 0;
        let mut at = id;
        while let Some(id) = at {
            depth += 1;
            at = self.nodes.get(&id).and_then(|node| node.parent);
        }
        depth
    }

    /// Whether a folder can hold another one.
    pub fn nests(&self, folder: Id) -> bool {
        let known = self.node(folder).and_then(Node::folder);
        known.is_some_and(|folder| folder.split.is_none())
            && self.depth(Some(folder)) < MAX_FOLDER_DEPTH
    }

    fn height(&self, id: Id) -> usize {
        self.nodes
            .get(&id)
            .and_then(Node::folder)
            .map_or(0, |folder| {
                1 + folder
                    .children
                    .iter()
                    .map(|&child| self.height(child))
                    .max()
                    .unwrap_or(0)
            })
    }

    fn is_within(&self, id: Id, ancestor: Id) -> bool {
        let mut at = Some(id);
        while let Some(id) = at {
            if id == ancestor {
                return true;
            }
            at = self.nodes.get(&id).and_then(|node| node.parent);
        }
        false
    }

    /// The folder, its layout and the panes in the reading order maintained by fix_split.
    pub fn split_of(&self, id: Id) -> Option<(Id, &Layout, &[Id])> {
        let parent = self.nodes.get(&id)?.parent?;
        let folder = self.nodes.get(&parent)?.folder()?;
        Some((parent, folder.split.as_ref()?, &folder.children))
    }

    fn tab_ids(&self, id: Id, ids: &mut Vec<Id>) {
        match self.nodes.get(&id).map(|node| &node.kind) {
            Some(Kind::Tab(_)) => ids.push(id),
            Some(Kind::Folder(folder)) => {
                for &child in &folder.children {
                    self.tab_ids(child, ids);
                }
            }
            None => {}
        }
    }

    fn open_tabs(&self, space: Id) -> Vec<Id> {
        let mut ids = Vec::new();
        self.walk(space, |id, node, _| {
            if node.open_tab() && !self.locked(id) {
                ids.push(id);
            }
        });
        ids
    }

    // MARK: - Primitives: each applies one record, and records it for a durable space.

    fn put_space(&mut self, id: Id, props: SpaceProps) {
        if !self.replaying && !props.private {
            put_space(&mut self.records, id, &props);
        }
        match self.spaces.get_mut(&id) {
            Some(space) => space.props = props,
            None => {
                self.spaces.insert(
                    id,
                    Space {
                        props,
                        roots: Default::default(),
                        history: LinkedHashSet::new(),
                    },
                );
            }
        }
    }

    fn remove_space(&mut self, id: Id) {
        if self.durable(id) {
            self.records.push(SPACE_REMOVE);
            put_id(&mut self.records, id);
        }
        let Some(space) = self.spaces.remove(&id) else {
            return;
        };
        for root in space.roots.iter().flatten() {
            self.drop_subtree(*root);
        }
        self.active.retain(|(_, space), _| *space != id);
        for closed in &mut self.closed {
            let before = closed.tabs.len();
            closed.tabs.retain(|placed| {
                let keep = placed.space != id;
                if !keep {
                    self.gone.push(placed.id);
                }
                keep
            });
            if closed.tabs.len() != before {
                self.changes.closed = true;
            }
        }
        let before = self.closed.len();
        self.closed.retain(|closed| {
            !closed.tabs.is_empty() || closed.window.is_some_and(|(space, _)| space != id)
        });
        if self.closed.len() != before {
            self.changes.closed = true;
        }
        let gone = &mut self.gone;
        self.archive.retain(|archived| {
            let keep = archived.space != id;
            if !keep {
                gone.push(archived.id);
            }
            keep
        });
    }

    /// Puts `node` at `index` of its parent, or of its section's roots, clamped; a folder keeps the children it had. A
    /// node of no known space is dropped, one of no known folder goes to its section's roots.
    fn insert(&mut self, id: Id, mut node: Node, index: usize) {
        if !self.spaces.contains_key(&node.space) {
            return;
        }
        if node.parent.is_some_and(|parent| {
            self.nodes
                .get(&parent)
                .is_none_or(|parent| parent.folder().is_none() || parent.space != node.space)
        }) {
            node.parent = None;
        }
        let old_space = self.nodes.get(&id).map(|old| old.space);
        if let Some(old) = self.nodes.get_mut(&id) {
            if let (Kind::Folder(new), Kind::Folder(old)) = (&mut node.kind, &mut old.kind) {
                new.children = std::mem::take(&mut old.children);
                new.unlocked = old.unlocked;
            }
            self.unlink(id);
        }
        let (space, parent, section) = (node.space, node.parent, node.section);
        let is_folder = node.folder().is_some();
        self.nodes.insert(id, node);
        let index = self.link(id, space, parent, section, index);
        if self.durable(space) {
            put_node(&mut self.records, id, &self.nodes[&id], index);
        }
        if !self.replaying {
            match old_space {
                Some(old) if old == space => self.changes.upserted.push(id),
                Some(old) => {
                    self.changes.left.push((old, id, is_folder));
                    self.changes.entered.push(id);
                }
                None => self.changes.entered.push(id),
            }
        }
        self.changes.spaces.push(space);
    }

    /// Moves a node, its subtree with it, to `index` of its new parent, clamped.
    fn place(&mut self, id: Id, space: Id, parent: Option<Id>, section: Section, index: usize) {
        let Some(node) = self.nodes.get(&id) else {
            return;
        };
        if !self.spaces.contains_key(&space) {
            return;
        }
        let old_space = node.space;
        let old_section = node.section;
        let was_durable = self.durable(old_space);
        self.unlink(id);
        let parent = parent.filter(|parent| {
            self.nodes
                .get(parent)
                .is_some_and(|parent| parent.folder().is_some() && parent.space == space)
        });
        let mut subtree = vec![id];
        while let Some(at) = subtree.pop() {
            let node = self.nodes.get_mut(&at).expect("a child is a node");
            node.space = space;
            node.section = section;
            let is_folder = node.folder().is_some();
            if let Kind::Folder(folder) = &node.kind {
                subtree.extend_from_slice(&folder.children);
            }
            if !self.replaying {
                if old_space != space {
                    self.changes.left.push((old_space, at, is_folder));
                } else if at == id || old_section != section {
                    self.changes.upserted.push(at);
                }
            }
        }
        if !self.replaying && old_space != space {
            self.changes.entered.push(id);
        }
        self.nodes.get_mut(&id).expect("checked above").parent = parent;
        let index = self.link(id, space, parent, section, index);
        match (was_durable, self.durable(space)) {
            (true, true) => {
                self.records.push(PLACE);
                put_place(&mut self.records, id, &self.nodes[&id], index);
            }
            (true, false) => {
                self.records.push(REMOVE);
                put_id(&mut self.records, id);
            }
            (false, true) => self.record_subtree(id, index),
            (false, false) => {}
        }
        self.changes.spaces.push(old_space);
        self.changes.spaces.push(space);
    }

    /// Records `id` at `index` and everything under it: a node entering the log from a private space.
    fn record_subtree(&mut self, id: Id, index: usize) {
        let mut stack = vec![(id, index)];
        while let Some((id, index)) = stack.pop() {
            let node = &self.nodes[&id];
            put_node(&mut self.records, id, node, index);
            if let Some(folder) = node.folder() {
                stack.extend(
                    folder
                        .children
                        .iter()
                        .copied()
                        .enumerate()
                        .rev()
                        .map(|(index, child)| (child, index)),
                );
            }
        }
    }

    fn set(&mut self, id: Id, field: Field, value: Option<&str>) -> bool {
        let Some(Node {
            space,
            kind: Kind::Tab(tab),
            ..
        }) = self.nodes.get_mut(&id)
        else {
            return false;
        };
        let space = *space;
        if !tab.set(field, value) {
            return false;
        }
        if self.durable(space) {
            self.records.push(SET);
            put_id(&mut self.records, id);
            self.records.push(field as u8);
            put_str(
                &mut self.records,
                value.map(|value| if field.is_flag() { "" } else { value }),
            );
        }
        self.changes.tabs.push((id, field));
        true
    }

    fn set_viewed(&mut self, id: Id, at: Option<i64>) {
        let Some(node) = self.nodes.get_mut(&id) else {
            return;
        };
        if node.viewed_at == at {
            return;
        }
        node.viewed_at = at;
        let space = node.space;
        if self.durable(space) {
            self.records.push(VIEWED);
            put_id(&mut self.records, id);
            put_i64(&mut self.records, at.unwrap_or(NO_TIME));
        }
    }

    /// Takes the node and its subtree out of the tree; its tabs leave the activation history.
    fn remove(&mut self, id: Id) {
        let Some(node) = self.nodes.get(&id) else {
            return;
        };
        let space = node.space;
        if self.durable(space) {
            self.records.push(REMOVE);
            put_id(&mut self.records, id);
        }
        self.unlink(id);
        self.drop_subtree(id);
        self.changes.spaces.push(space);
    }

    fn drop_subtree(&mut self, id: Id) {
        let mut stack = vec![id];
        while let Some(id) = stack.pop() {
            let Some(node) = self.nodes.remove(&id) else {
                continue;
            };
            if !self.replaying {
                self.changes
                    .left
                    .push((node.space, id, node.folder().is_some()));
            }
            match node.kind {
                Kind::Folder(folder) => stack.extend(folder.children),
                Kind::Tab(_) => {
                    for space in self.spaces.values_mut() {
                        space.history.remove(&id);
                    }
                    self.gone.push(id);
                }
            }
        }
    }

    /// `window` shows `tab` in `space`, which heads the activation history; the tab it leaves restarts its archive clock.
    fn activate_raw(&mut self, window: u64, space: Id, tab: Option<Id>, at: i64) {
        let Some(current) = self.spaces.get_mut(&space) else {
            return;
        };
        if !current.props.private && !self.replaying {
            put_activate(&mut self.records, window, space, tab, at);
        }
        let left = self.active.insert((window, space), tab).flatten();
        if let Some(left) = left.filter(|&left| Some(left) != tab)
            && let Some(node) = self.nodes.get_mut(&left)
            && node.viewed_at.is_some()
        {
            node.viewed_at = Some(at);
        }
        if let Some(tab) = tab {
            current.history.insert(tab);
        }
        self.changes.active.push((window, space, tab));
    }

    fn set_history(&mut self, space: Id, history: Vec<Id>) {
        if self.durable(space) {
            put_history(&mut self.records, space, history.iter());
        }
        if let Some(space) = self.spaces.get_mut(&space) {
            space.history = history.into_iter().rev().collect();
        }
    }

    fn push_closed(&mut self, closed: Closed) {
        if closed.spaces().any(|space| self.durable(space)) {
            put_closed(&mut self.records, &closed);
        }
        self.next_closed = self.next_closed.max(closed.id + 1);
        self.closed.push_back(closed);
        self.changes.closed = true;
    }

    fn take_closed(&mut self, id: u64) -> Option<Closed> {
        let at = self.closed.iter().position(|closed| closed.id == id)?;
        let closed = self.closed.remove(at)?;
        if closed.spaces().any(|space| self.durable(space)) {
            self.records.push(CLOSED_TAKE);
            self.records.extend_from_slice(&id.to_le_bytes());
        }
        self.gone.extend(closed.tabs.iter().map(|placed| placed.id));
        self.changes.closed = true;
        Some(closed)
    }

    fn add_archived(&mut self, archived: Archived) {
        if self.durable(archived.space) {
            put_archived(&mut self.records, &archived);
        }
        self.changes.archive.push(archived.space);
        self.archive.push(archived);
    }

    fn take_archived(&mut self, id: Id) -> Option<Archived> {
        let at = self.archive.iter().position(|archived| archived.id == id)?;
        let archived = self.archive.remove(at);
        if self.durable(archived.space) {
            self.records.push(ARCHIVE_TAKE);
            put_id(&mut self.records, id);
        }
        self.gone.push(id);
        self.changes.archive.push(archived.space);
        Some(archived)
    }

    // MARK: - Tree links

    fn container(
        &mut self,
        space: Id,
        parent: Option<Id>,
        section: Section,
    ) -> Option<&mut Vec<Id>> {
        match parent {
            Some(parent) => match &mut self.nodes.get_mut(&parent)?.kind {
                Kind::Folder(folder) => Some(&mut folder.children),
                Kind::Tab(_) => None,
            },
            None => Some(&mut self.spaces.get_mut(&space)?.roots[section as usize]),
        }
    }

    fn link(
        &mut self,
        id: Id,
        space: Id,
        parent: Option<Id>,
        section: Section,
        index: usize,
    ) -> usize {
        self.note_list(space, parent, section);
        let Some(children) = self.container(space, parent, section) else {
            return 0;
        };
        let index = index.min(children.len());
        children.insert(index, id);
        index
    }

    fn unlink(&mut self, id: Id) {
        let Some(node) = self.nodes.get(&id) else {
            return;
        };
        let (space, parent, section) = (node.space, node.parent, node.section);
        self.note_list(space, parent, section);
        if let Some(children) = self.container(space, parent, section) {
            children.retain(|&child| child != id);
        }
    }

    /// Keeps what a child list held before the action first changes it.
    fn note_list(&mut self, space: Id, parent: Option<Id>, section: Section) {
        let siblings = Siblings {
            space,
            parent,
            section,
        };
        if self.replaying || self.changes.lists.iter().any(|(list, _)| *list == siblings) {
            return;
        }
        let before = self.children(space, parent, section).to_vec();
        self.changes.lists.push((siblings, before));
    }

    // MARK: - Actions' building blocks

    /// Takes `id` out of the tree, with what its leaving breaks fixed: a split it left keeps its other panes, or
    /// dissolves under two; with `drop_emptied`, a folder it was the last child of goes too. Its tabs go nowhere else:
    /// the caller puts them in the recently closed or the archive first, or lets them be forgotten.
    fn detach_from_tree(&mut self, id: Id, drop_emptied: bool, now: i64) {
        let parent = self.nodes.get(&id).and_then(|node| node.parent);
        self.remove(id);
        self.after_leaving(parent, Some(id), drop_emptied, now);
    }

    /// Fixes `parent` once `left` left it: see `detach_from_tree`.
    fn after_leaving(
        &mut self,
        parent: Option<Id>,
        left: Option<Id>,
        drop_emptied: bool,
        now: i64,
    ) {
        let Some(parent) = parent else { return };
        let Some(folder) = self.nodes.get(&parent).and_then(Node::folder) else {
            return;
        };
        if folder.split.is_some() {
            if let (Some(left), Some(layout)) = (left, folder.split.clone()) {
                let layout = layout.removing(left);
                self.update_folder(parent, |folder| folder.split = layout);
            }
            self.fix_split(parent, now);
        } else if drop_emptied && folder.children.is_empty() {
            self.detach_from_tree(parent, false, now);
        }
    }

    /// Matches the layout to the panes the split holds; anything that cannot be a pane, and every pane once fewer than two
    /// remain, goes to the list right after it.
    fn fix_split(&mut self, folder_id: Id, now: i64) {
        let Some(node) = self.nodes.get(&folder_id) else {
            return;
        };
        let Some(folder) = node.folder() else { return };
        let (space, parent, section) = (node.space, node.parent, node.section);
        let children = folder.children.clone();
        let mut layout = folder.split.clone();
        let mut panes = Vec::new();
        let mut spilled = Vec::new();
        for &child in &children {
            if self.nodes[&child].open_tab() && panes.len() < MAX_PANES {
                panes.push(child);
            } else {
                spilled.push(child);
            }
        }
        for pane in layout.as_ref().map_or_default(Layout::panes) {
            if !panes.contains(&pane) {
                layout = layout.and_then(|layout| layout.removing(pane));
            }
        }
        for &pane in &panes {
            layout = Some(match layout {
                Some(layout) if layout.panes().contains(&pane) => layout,
                Some(layout) => {
                    let last = *layout.panes().last().expect("a layout has a pane");
                    layout.inserting(pane, last, false, false)
                }
                None => Layout::Pane(pane),
            });
        }
        if panes.len() < 2 {
            spilled = children;
        }
        let at = self.index_of(folder_id);
        for (offset, child) in spilled.into_iter().enumerate() {
            self.place(child, space, parent, section, at + 1 + offset);
            self.settle(child, now);
        }
        let Some(layout) = layout.filter(|_| panes.len() >= 2) else {
            self.remove(folder_id);
            return;
        };
        let order = layout.panes();
        if self.nodes[&folder_id]
            .folder()
            .and_then(|folder| folder.split.as_ref())
            != Some(&layout)
        {
            self.update_folder(folder_id, |folder| folder.split = Some(layout));
        }
        for (index, pane) in order.into_iter().enumerate() {
            if self.children(space, Some(folder_id), section).get(index) != Some(&pane) {
                self.place(pane, space, Some(folder_id), section, index);
            }
        }
    }

    /// Rewrites a folder's own fields, recording them when they changed.
    fn update_folder(&mut self, id: Id, update: impl FnOnce(&mut Folder)) {
        let Some(Node {
            space,
            kind: Kind::Folder(folder),
            ..
        }) = self.nodes.get_mut(&id)
        else {
            return;
        };
        let space = *space;
        let before = folder.clone();
        update(folder);
        if *folder == before {
            return;
        }
        let logged = folder.name != before.name
            || folder.color != before.color
            || folder.collapsed != before.collapsed
            || folder.split != before.split
            || folder.lock != before.lock
            || folder.agent_owned != before.agent_owned;
        if logged && self.durable(space) {
            let index = self.index_of(id);
            put_node(&mut self.records, id, &self.nodes[&id], index);
        }
        if !self.replaying {
            self.changes.upserted.push(id);
        }
        self.changes.spaces.push(space);
    }

    /// A pinned or bookmarked tab keeps a home to return to on close, captured once; a regular tab has none, nor a name.
    fn sync_home(&mut self, id: Id) {
        let Some(node) = self.nodes.get(&id) else {
            return;
        };
        let Some(tab) = node.tab() else { return };
        if node.section.saved() {
            if tab.get(Field::HomeUrl).is_none() {
                let (url, title, color) = (
                    tab.get(Field::Url).map(Box::<str>::from),
                    tab.get(Field::Title).map(Box::<str>::from),
                    tab.get(Field::FaviconColor).map(Box::<str>::from),
                );
                self.set(id, Field::HomeUrl, url.as_deref());
                self.set(id, Field::HomeTitle, title.as_deref());
                self.set(id, Field::HomeFaviconColor, color.as_deref());
            }
        } else {
            for field in [
                Field::HomeUrl,
                Field::HomeTitle,
                Field::HomeFaviconColor,
                Field::CustomTitle,
            ] {
                self.set(id, field, None);
            }
        }
    }

    /// The url, title and icon color of the home: a closed pinned or bookmarked tab shows it. No title when the home has
    /// none: the app shows the page's fallback.
    fn restore_home(&mut self, id: Id) {
        let Some(tab) = self.nodes.get(&id).and_then(Node::tab) else {
            return;
        };
        let Some(home) = tab.get(Field::HomeUrl).map(Box::<str>::from) else {
            return;
        };
        let (title, color) = (
            tab.get(Field::HomeTitle).map(Box::<str>::from),
            tab.get(Field::HomeFaviconColor).map(Box::<str>::from),
        );
        self.set(id, Field::Url, Some(&home));
        self.set(id, Field::Title, title.as_deref());
        self.set(id, Field::FaviconColor, color.as_deref());
    }

    /// The open pinned and bookmarked tabs of `space` go back to their home, as closing them does. Returns them.
    pub fn restore_homes(&mut self, space: Id) -> Vec<Id> {
        let saved = |(&id, node): (&Id, &Node)| {
            let home = node.space == space && node.section != Section::Unpinned && node.open_tab();
            home.then_some(id)
        };
        let ids: Vec<Id> = self.nodes.iter().filter_map(saved).collect();
        for &id in &ids {
            self.restore_home(id);
        }
        ids
    }

    /// A node landing in `section`: a closed placeholder dropped among regular tabs opens, every tab syncs its home.
    fn normalize(&mut self, id: Id, section: Section) {
        let mut ids = Vec::new();
        self.tab_ids(id, &mut ids);
        for tab in ids {
            if section == Section::Unpinned {
                self.set(tab, Field::Closed, None);
            }
            self.sync_home(tab);
        }
    }

    /// Starts the archive clock of an open top-level unpinned tab, which only those have.
    fn settle(&mut self, id: Id, now: i64) {
        let mut ids = Vec::new();
        self.tab_ids(id, &mut ids);
        for tab in ids {
            let node = &self.nodes[&tab];
            let viewed =
                (node.parent.is_none() && node.section == Section::Unpinned && node.open_tab())
                    .then(|| node.viewed_at.unwrap_or(now));
            self.set_viewed(tab, viewed);
        }
    }

    /// Drops `window`'s selection in `space` once no open unlocked tab remains there, rather than
    /// pinning `None` (which would hide tabs arriving later).
    fn clear_active(&mut self, window: u64, space: Id, at: i64) {
        let left = self.active.remove(&(window, space)).flatten();
        if let Some(left) = left
            && let Some(node) = self.nodes.get_mut(&left)
            && node.viewed_at.is_some()
        {
            node.viewed_at = Some(at);
        }
        self.changes.active.push((window, space, None));
    }

    /// Moves each window showing what is no longer an open tab of its space to the most recently activated one left, else
    /// the first open unlocked tab in the sidebar.
    fn reselect(&mut self, now: i64) {
        let stale: Vec<(u64, Id)> = self
            .active
            .iter()
            .filter(|((_, space), tab)| tab.is_some_and(|id| !open_in(&self.nodes, *space, id)))
            .map(|(&key, _)| key)
            .collect();
        for (window, space) in stale {
            if let Some(next) = self.last_open(window, space, None) {
                self.activate_raw(window, space, Some(next), now);
            } else {
                self.clear_active(window, space, now);
            }
        }
    }

    fn resolve(
        &self,
        insert: Insert,
        space: Id,
        parent: Option<Id>,
        section: Section,
        excluded: Id,
    ) -> usize {
        insert.offset(self.children(space, parent, section), Some(excluded))
    }

    fn tab_node(&self, id: Id) -> io::Result<&Node> {
        self.nodes
            .get(&id)
            .filter(|node| node.tab().is_some())
            .ok_or_else(|| error(NOT_FOUND))
    }

    fn open_tab_node(&self, id: Id) -> io::Result<&Node> {
        let node = self.tab_node(id)?;
        if node.tab().is_some_and(Tab::closed) {
            return Err(error(CLOSED_TAB));
        }
        Ok(node)
    }

    fn folder_node(&self, id: Id) -> io::Result<(&Node, &Folder)> {
        let node = self.nodes.get(&id).ok_or_else(|| error(NOT_FOUND))?;
        Ok((node, node.folder().ok_or_else(|| error(NOT_FOUND))?))
    }

    fn unlocked(&self, ids: &[Id]) -> io::Result<()> {
        if ids.iter().any(|&id| self.locked(id)) {
            return Err(error(LOCKED));
        }
        Ok(())
    }

    /// Moves `id` to `index` of `parent` in `section`, normalized for it, the split it left fixed.
    fn move_to(
        &mut self,
        id: Id,
        space: Id,
        parent: Option<Id>,
        section: Section,
        index: usize,
        now: i64,
    ) {
        let old_parent = self.nodes[&id].parent;
        self.place(id, space, parent, section, index);
        self.after_leaving(
            old_parent.filter(|&old| Some(old) != parent),
            Some(id),
            false,
            now,
        );
        self.normalize(id, section);
        self.settle(id, now);
    }
}

/// A node of the app's, to create or adopt with its subtree.
#[derive(Clone, Debug)]
pub struct NewNode {
    pub id: Id,
    pub kind: Kind,
    pub children: Vec<NewNode>,
}

impl Tabs {
    // MARK: - Actions

    /// Ends an action: moves the windows off the tabs it took away, appends its records in one write, and returns what
    /// it changed.
    pub fn finish(&mut self, now: i64) -> io::Result<Changes> {
        if !self.changes.spaces.is_empty() || !self.changes.tabs.is_empty() {
            self.reselect(now);
        }
        let mut changes = std::mem::take(&mut self.changes);
        let gone = std::mem::take(&mut self.gone);
        let mut seen = HashSet::new();
        changes.forget = gone
            .into_iter()
            .filter(|&id| seen.insert(id) && !self.knows(id))
            .collect();
        dedup(&mut changes.spaces);
        dedup(&mut changes.archive);
        dedup(&mut changes.tabs);
        let mut seen = HashSet::new();
        changes.entered.retain(|&id| seen.insert(id));
        seen.clear();
        changes.upserted.retain(|&id| seen.insert(id));
        let mut seen = HashSet::new();
        changes
            .left
            .retain(|&(space, id, _)| seen.insert((space, id)));
        // Keep the last activation per window and space, preserving key order.
        let active = &mut changes.active;
        active.reverse();
        active.sort_by_key(|row| (row.0, row.1));
        active.dedup_by_key(|row| (row.0, row.1));
        if !self.records.is_empty() {
            self.log
                .append(false, |out| out.extend_from_slice(&self.records));
            self.records.clear();
            if self.log.due(COMPACT_FLOOR) {
                self.log.replace(Vec::new(), self.compacted());
            }
        }
        Ok(changes)
    }

    pub fn sync(&self) -> io::Result<()> {
        self.log.sync()
    }

    pub fn put_space_props(&mut self, id: Id, props: SpaceProps) {
        let unchanged = self
            .spaces
            .get(&id)
            .is_some_and(|space| space.props == props);
        if !unchanged {
            self.put_space(id, props);
        }
    }

    pub fn delete_space(&mut self, id: Id) {
        self.remove_space(id);
    }

    pub fn fresh_id(&self) -> Id {
        let mut id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        while self.node(id).is_some() || self.space(id).is_some() {
            id += 1;
        }
        id
    }

    /// Adds a tab, or its closed placeholder when pinned or bookmarked, last in its section; `activate` shows it in
    /// `window`.
    pub fn create_tab(
        &mut self,
        space: Id,
        id: Id,
        tab: Tab,
        section: Section,
        activate: Option<u64>,
        now: i64,
    ) -> io::Result<()> {
        if !self.spaces.contains_key(&space) {
            return Err(error(SPACE_NOT_FOUND));
        }
        if self.nodes.contains_key(&id) {
            return Ok(());
        }
        if section.saved() || !tab.closed() {
            let target = Siblings {
                space,
                parent: None,
                section,
            };
            self.insert_tab(target, usize::MAX, id, tab, now);
        }
        if let Some(window) = activate {
            self.activate(window, space, id, now)?;
        }
        Ok(())
    }

    /// Shows `id` in `window`; a closed pinned or bookmarked tab opens. Nothing changes when it already shows.
    pub fn activate(&mut self, window: u64, space: Id, id: Id, now: i64) -> io::Result<()> {
        let node = self.tab_node(id)?;
        if node.space != space {
            return Err(error(NOT_FOUND));
        }
        if node.tab().is_some_and(Tab::closed) {
            if !node.section.saved() {
                return Err(error(CLOSED_TAB));
            }
            self.set(id, Field::Closed, None);
        }
        if self.active.get(&(window, space)) == Some(&Some(id)) {
            return Ok(());
        }
        self.activate_raw(window, space, Some(id), now);
        Ok(())
    }

    /// Leaves `window` on another open unlocked tab than `id` when it is on it and there is one.
    pub fn step_aside(&mut self, window: u64, space: Id, id: Id, now: i64) {
        if self.active(window, space) != Some(id) {
            return;
        }
        let next = self.last_open(window, space, Some(id));
        if next.is_some() {
            self.activate_raw(window, space, next, now);
        }
    }

    /// Leaves `window` on no tab in `space`.
    pub fn deactivate(&mut self, window: u64, space: Id, now: i64) {
        if self.active(window, space).is_some() || !self.active.contains_key(&(window, space)) {
            self.activate_raw(window, space, None, now);
        }
    }

    /// Closes a tab. A pinned or bookmarked one stays as a placeholder back on its home; any other leaves the tree, for
    /// the recently closed when `record`, with `fields` the app alone held, and a folder it was the last tab of goes with
    /// it.
    pub fn close(
        &mut self,
        id: Id,
        record: bool,
        fields: &[(Field, Option<&str>)],
        now: i64,
    ) -> io::Result<()> {
        let node = self.open_tab_node(id)?;
        self.unlocked(&[id])?;
        if node.section.saved() {
            let parent = node.parent;
            self.set(id, Field::Closed, Some(""));
            self.restore_home(id);
            self.after_leaving(parent, Some(id), false, now);
        } else {
            if record {
                let mut placed = self.placed(id);
                for &(field, value) in fields {
                    placed.tab.set(field, value);
                }
                self.push_bounded(vec![placed], None, now);
            }
            self.detach_from_tree(id, true, now);
        }
        Ok(())
    }

    fn placed(&self, id: Id) -> Placed {
        let node = &self.nodes[&id];
        Placed {
            id,
            space: node.space,
            parent: node.parent,
            section: node.section,
            index: u32::try_from(self.index_of(id)).unwrap_or(NONE32),
            tab: node.tab().cloned().unwrap_or_default(),
        }
    }

    fn push_bounded(&mut self, tabs: Vec<Placed>, window: Option<(Id, Option<Id>)>, at: i64) {
        let closed = Closed {
            id: self.next_closed,
            tabs,
            window,
            at,
        };
        if self.closed.len() >= RECENTLY_CLOSED {
            let partition = |entry: &Closed| entry.spaces().find(|&space| !self.durable(space));
            let target = partition(&closed);
            let oldest = self
                .closed
                .iter()
                .rev()
                .filter(|entry| partition(entry) == target)
                .nth(RECENTLY_CLOSED - 1)
                .map(|entry| entry.id);
            if let Some(id) = oldest {
                self.take_closed(id);
            }
        }
        self.push_closed(closed);
    }

    /// Records a page that never was a tab of the tree (a little window's), as a closed tab of `space`.
    pub fn push_closed_page(&mut self, space: Id, id: Id, tab: Tab, now: i64) -> io::Result<()> {
        if !self.spaces.contains_key(&space) {
            return Err(error(SPACE_NOT_FOUND));
        }
        let placed = Placed {
            id,
            space,
            parent: None,
            section: Section::Unpinned,
            index: NONE32,
            tab,
        };
        self.push_bounded(vec![placed], None, now);
        Ok(())
    }

    /// Puts a closed entry back where its tabs were, or last in `fallback` for a space gone; shows a regular tab in
    /// `window`. Returns its tabs.
    pub fn reopen(
        &mut self,
        entry: u64,
        fallback: Option<Id>,
        window: Option<u64>,
        now: i64,
    ) -> io::Result<Vec<Placed>> {
        let Some(closed) = self
            .closed
            .iter()
            .find(|closed| closed.id == entry)
            .cloned()
        else {
            return Err(error(NOT_FOUND));
        };
        let mut placed = Vec::new();
        for mut tab in closed.tabs {
            if !self.spaces.contains_key(&tab.space) {
                let Some(fallback) = fallback.filter(|space| self.spaces.contains_key(space))
                else {
                    continue;
                };
                tab.space = fallback;
                tab.parent = None;
            }
            let parent = tab.parent.filter(|&parent| {
                self.nodes.get(&parent).is_some_and(|node| {
                    node.space == tab.space
                        && node.section == tab.section
                        && node.folder().is_some_and(|folder| folder.split.is_none())
                })
            });
            self.insert(
                tab.id,
                Node {
                    space: tab.space,
                    parent,
                    section: tab.section,
                    viewed_at: None,
                    kind: Kind::Tab(tab.tab.clone()),
                },
                tab.index as usize,
            );
            self.settle(tab.id, now);
            if let Some(window) = window.filter(|_| !tab.section.saved()) {
                self.activate(window, tab.space, tab.id, now)?;
            }
            placed.push(tab);
        }
        self.take_closed(entry);
        Ok(placed)
    }

    /// Reused window IDs start from space history. Only regular selections need a log record.
    pub fn close_window(&mut self, window: u64, recent: bool, now: i64) {
        if let Some(space) = self.shown.remove(&window).filter(|_| recent) {
            let tab = self.active(window, space);
            self.push_bounded(Vec::new(), Some((space, tab)), now);
        }
        let mut forget = false;
        self.active.retain(|&(id, space), _| {
            forget |= id == window && self.spaces.get(&space).is_some_and(|s| !s.props.private);
            id != window
        });
        if forget {
            self.records.push(WINDOW_FORGET);
            self.records.extend_from_slice(&window.to_le_bytes());
        }
    }

    /// Forgets the closed pages of the spaces passing `cleared`, closed at or after `since`.
    pub fn remove_closed_pages(&mut self, since: i64, cleared: impl Fn(Id) -> bool) {
        let ids: Vec<u64> = self
            .closed
            .iter()
            .filter(|closed| {
                closed.at >= since
                    && !closed.tabs.is_empty()
                    && closed.tabs.iter().all(|placed| {
                        cleared(placed.space)
                            && matches!(placed.tab.get(Field::Kind), None | Some("web"))
                    })
            })
            .map(|closed| closed.id)
            .collect();
        for id in ids {
            self.take_closed(id);
        }
    }

    /// Sets a tab's fields as given; a field set to None clears. Never its shape: closing, pinning and their homes have
    /// their own actions.
    pub fn update(&mut self, id: Id, fields: &[(Field, Option<&str>)]) -> io::Result<()> {
        self.tab_node(id)?;
        for &(field, value) in fields {
            if field != Field::Closed {
                self.set(id, field, value);
            }
        }
        Ok(())
    }

    pub fn set_never_sleep(&mut self, id: Id, never_sleep: bool) -> io::Result<()> {
        self.tab_node(id)?;
        self.set(id, Field::NeverSleep, never_sleep.then_some(""));
        Ok(())
    }

    /// Pins or unpins a tab: it goes last among the root nodes of its new section, a regular closed one leaves.
    pub fn set_pinned(&mut self, id: Id, pinned: bool, now: i64) -> io::Result<()> {
        let node = self.tab_node(id)?;
        let section = match (pinned, node.section) {
            (true, _) => Section::Pinned,
            (false, Section::Bookmarked) => Section::Bookmarked,
            (false, _) => Section::Unpinned,
        };
        self.reflag(id, section, now)
    }

    pub fn set_bookmarked(&mut self, id: Id, bookmarked: bool, now: i64) -> io::Result<()> {
        let node = self.tab_node(id)?;
        let section = match (bookmarked, node.section) {
            (true, _) => Section::Bookmarked,
            (false, Section::Pinned) => Section::Pinned,
            (false, _) => Section::Unpinned,
        };
        self.reflag(id, section, now)
    }

    fn reflag(&mut self, id: Id, section: Section, now: i64) -> io::Result<()> {
        self.unlocked(&[id])?;
        let node = &self.nodes[&id];
        let closed = node.tab().is_some_and(Tab::closed);
        if closed && section.saved() && !node.section.saved() {
            return Ok(());
        }
        let space = node.space;
        if closed && !section.saved() {
            let placed = self.placed(id);
            self.push_bounded(vec![placed], None, now);
            self.detach_from_tree(id, false, now);
            return Ok(());
        }
        let index = self.spaces[&space].roots(section).len();
        let old_parent = node.parent;
        self.place(id, space, None, section, index);
        self.after_leaving(old_parent, Some(id), false, now);
        self.sync_home(id);
        self.settle(id, now);
        Ok(())
    }

    /// Sets the home a pinned or bookmarked tab returns to; the current page's title and icon go with it only when it is
    /// that page. None drops it.
    pub fn set_home(&mut self, id: Id, url: Option<&str>) -> io::Result<()> {
        let tab = self.open_tab_node(id)?.tab().expect("a tab node");
        match url {
            Some(url) => {
                let (title, color) = if tab.get(Field::Url) == Some(url) {
                    (
                        tab.get(Field::Title).map(Box::<str>::from),
                        tab.get(Field::FaviconColor).map(Box::<str>::from),
                    )
                } else {
                    (None, None)
                };
                self.set(id, Field::HomeUrl, Some(url));
                self.set(id, Field::HomeTitle, title.as_deref());
                self.set(id, Field::HomeFaviconColor, color.as_deref());
            }
            None => {
                for field in [Field::HomeUrl, Field::HomeTitle, Field::HomeFaviconColor] {
                    self.set(id, field, None);
                }
            }
        }
        Ok(())
    }

    /// Names a pinned or bookmarked tab; a blank name goes back to the page's title.
    pub fn rename(&mut self, id: Id, title: Option<&str>) -> io::Result<()> {
        let node = self.tab_node(id)?;
        if node.section.saved() {
            self.set(
                id,
                Field::CustomTitle,
                title.map(str::trim).filter(|title| !title.is_empty()),
            );
        }
        Ok(())
    }

    /// A folder inside another lands first among its children, in the parent's section; a root one lands last.
    pub fn create_folder(
        &mut self,
        space: Id,
        id: Id,
        folder: Folder,
        section: Section,
        parent: Option<Id>,
    ) -> io::Result<()> {
        if !self.spaces.contains_key(&space) {
            return Err(error(SPACE_NOT_FOUND));
        }
        if section == Section::Bookmarked || self.nodes.contains_key(&id) {
            return Ok(());
        }
        if let Some(parent) = parent {
            let (node, parent_folder) = self.folder_node(parent)?;
            if parent_folder.split.is_some()
                || node.space != space
                || self.depth(Some(parent)) + 1 > MAX_FOLDER_DEPTH
            {
                return Ok(());
            }
        }
        let section = parent.map_or(section, |parent| self.nodes[&parent].section);
        let index = if parent.is_some() {
            0
        } else {
            self.spaces[&space].roots(section).len()
        };
        self.insert(
            id,
            Node {
                space,
                parent,
                section,
                viewed_at: None,
                kind: Kind::Folder(Folder {
                    children: Vec::new(),
                    split: None,
                    unlocked: false,
                    ..folder
                }),
            },
            index,
        );
        Ok(())
    }

    /// Changes a folder's own fields; a lock never goes on a split, and changing it locks the folder again.
    pub fn edit_folder(&mut self, id: Id, edit: impl FnOnce(&mut Folder)) -> io::Result<()> {
        let (_, folder) = self.folder_node(id)?;
        let split = folder.split.clone();
        let lock = folder.lock;
        self.update_folder(id, |folder| {
            edit(folder);
            if split.is_some() {
                folder.lock = None;
            }
            if folder.lock != lock {
                folder.unlocked = false;
            }
            if folder.unlocked && folder.lock.is_none() {
                folder.unlocked = false;
            }
            folder.split.clone_from(&split);
        });
        Ok(())
    }

    /// Without its contents, the folder is replaced by its children in order.
    pub fn delete_folder(&mut self, id: Id, with_tabs: bool, now: i64) -> io::Result<()> {
        let (node, folder) = self.folder_node(id)?;
        if with_tabs {
            self.detach_from_tree(id, false, now);
            return Ok(());
        }
        let (space, parent, section) = (node.space, node.parent, node.section);
        let children = folder.children.clone();
        let at = self.index_of(id);
        for (offset, child) in children.into_iter().enumerate() {
            self.place(child, space, parent, section, at + offset);
            self.normalize(child, section);
            self.settle(child, now);
        }
        self.remove(id);
        Ok(())
    }

    /// The sidebar's drop: moves a tab or folder in its space. A split stays at the root and takes no new pane this way;
    /// nothing moves into itself, past the folder depth, or into the bookmarks.
    pub fn move_item(
        &mut self,
        id: Id,
        parent: Option<Id>,
        section: Section,
        insert: Insert,
        now: i64,
    ) -> io::Result<()> {
        let node = self.nodes.get(&id).ok_or_else(|| error(NOT_FOUND))?;
        let space = node.space;
        if node.tab().is_some() {
            self.unlocked(&[id])?;
        }
        let is_split = node.folder().is_some_and(|folder| folder.split.is_some());
        if section == Section::Bookmarked
            || (node.folder().is_some() && parent.is_some() && is_split)
        {
            return Ok(());
        }
        if let Some(parent) = parent {
            let Some(target) = self.nodes.get(&parent) else {
                return Ok(());
            };
            let Some(folder) = target.folder() else {
                return Ok(());
            };
            if target.space != space
                || target.section != section
                || folder.split.is_some()
                || self.is_within(parent, id)
                || self.depth(Some(parent)) + self.height(id) > MAX_FOLDER_DEPTH
            {
                return Ok(());
            }
        }
        let index = self.resolve(insert, space, parent, section, id);
        let old = (
            self.nodes[&id].parent,
            self.nodes[&id].section,
            self.index_of(id),
        );
        let current = self
            .children(space, parent, section)
            .iter()
            .filter(|&&child| child != id)
            .count();
        if old == (parent, section, index.min(current)) {
            return Ok(());
        }
        self.move_to(id, space, parent, section, index, now);
        Ok(())
    }

    /// Bookmarks a tab at the drop's place among the bookmarks, its folder dropped when it was the last tab there.
    pub fn move_to_bookmarked(&mut self, id: Id, insert: Insert, now: i64) -> io::Result<()> {
        let node = self.tab_node(id)?;
        self.unlocked(&[id])?;
        if node.tab().is_some_and(Tab::closed) && !node.section.saved() {
            return Err(error(CLOSED_TAB));
        }
        let space = node.space;
        let old_parent = node.parent;
        let index = self.resolve(insert, space, None, Section::Bookmarked, id);
        self.place(id, space, None, Section::Bookmarked, index);
        self.after_leaving(old_parent, Some(id), true, now);
        self.sync_home(id);
        self.settle(id, now);
        Ok(())
    }

    /// Puts `id` beside `target` by halving the target's pane (`id` first when `before`), or forms a new split `folder`
    /// where the target was. Splits never nest; bookmarks never join; a full split takes no new tab.
    pub fn split(
        &mut self,
        id: Id,
        target: Id,
        vertical: bool,
        before: bool,
        folder: Id,
        now: i64,
    ) -> io::Result<()> {
        if id == target {
            return Ok(());
        }
        self.unlocked(&[id, target])?;
        let (node, target_node) = (self.open_tab_node(id)?, self.open_tab_node(target)?);
        let space = target_node.space;
        if node.space != space
            || node.section == Section::Bookmarked
            || target_node.section == Section::Bookmarked
        {
            return Ok(());
        }
        let section = target_node.section;
        if let Some((split, layout, panes)) = self.split_of(target) {
            let joins = !panes.contains(&id);
            if joins && panes.len() >= MAX_PANES {
                return Ok(());
            }
            let arranged = layout
                .removing(id)
                .unwrap_or_else(|| layout.clone())
                .inserting(id, target, vertical, before);
            if joins {
                let old_parent = self.nodes[&id].parent;
                let end = self.children(space, Some(split), section).len();
                self.place(id, space, Some(split), section, end);
                self.after_leaving(old_parent, Some(id), true, now);
                self.normalize(id, section);
                self.settle(id, now);
            }
            self.update_folder(split, |folder| folder.split = Some(arranged));
            self.fix_split(split, now);
            return Ok(());
        }
        let parents = [self.nodes[&target].parent, self.nodes[&id].parent];
        let anchor = parents[0].or(parents[1]).unwrap_or(target);
        let index = self.spaces[&space]
            .roots(section)
            .iter()
            .position(|&root| root == anchor)
            .map_or_else(|| self.spaces[&space].roots(section).len(), |at| at + 1);
        self.insert(
            folder,
            Node {
                space,
                parent: None,
                section,
                viewed_at: None,
                kind: Kind::Folder(Folder {
                    color: "#5865f2".into(),
                    split: Some(Layout::Pane(target).inserting(id, target, vertical, before)),
                    ..Folder::default()
                }),
            },
            index,
        );
        for (tab, at) in [(target, 0), (id, 1)] {
            let old_parent = self.nodes[&tab].parent;
            self.place(tab, space, Some(folder), section, at);
            self.after_leaving(old_parent, Some(tab), true, now);
            self.normalize(tab, section);
            self.settle(tab, now);
        }
        self.fix_split(folder, now);
        Ok(())
    }

    /// Puts `id` in the place of the `target` pane, the target right under the split; two panes of one split trade places.
    pub fn replace_pane(&mut self, target: Id, id: Id, now: i64) -> io::Result<()> {
        if id == target {
            return Ok(());
        }
        self.unlocked(&[id, target])?;
        let node = self.open_tab_node(id)?;
        if node.section == Section::Bookmarked {
            return Ok(());
        }
        let Some((split, layout, panes)) = self.split_of(target) else {
            return Ok(());
        };
        let arranged = layout.mapping(&|pane| {
            if pane == target {
                id
            } else if pane == id {
                target
            } else {
                pane
            }
        });
        if panes.contains(&id) {
            self.update_folder(split, |folder| folder.split = Some(arranged));
        } else {
            let split_node = &self.nodes[&split];
            let (space, section, parent) =
                (split_node.space, split_node.section, split_node.parent);
            let old_parent = self.nodes[&id].parent;
            let end = self.children(space, Some(split), section).len();
            self.update_folder(split, |folder| folder.split = Some(arranged));
            self.place(id, space, Some(split), section, end);
            self.after_leaving(old_parent.filter(|&old| old != split), Some(id), true, now);
            self.normalize(id, section);
            let at = self.index_of(split);
            self.place(target, space, parent, section, at + 1);
            self.normalize(target, section);
            self.settle(id, now);
            self.settle(target, now);
        }
        self.fix_split(split, now);
        Ok(())
    }

    /// Turns a split's outermost cut, which divides its whole area.
    pub fn turn_split(&mut self, folder: Id) -> io::Result<()> {
        self.folder_node(folder)?;
        self.update_folder(folder, |folder| {
            if let Some(Layout::Split { vertical, .. }) = &mut folder.split {
                *vertical = !*vertical;
            }
        });
        Ok(())
    }

    /// Takes a pane's tab out of its split, right after it; the split dissolves once a single pane remains.
    pub fn unsplit(&mut self, id: Id, now: i64) -> io::Result<()> {
        self.open_tab_node(id)?;
        self.unlocked(&[id])?;
        let Some((split, _, _)) = self.split_of(id) else {
            return Ok(());
        };
        let node = &self.nodes[&split];
        let (space, parent, section) = (node.space, node.parent, node.section);
        let at = self.index_of(split) + 1;
        self.move_to(id, space, parent, section, at, now);
        Ok(())
    }

    /// Adds whole subtrees last in `section`, a bookmarked tab among the bookmarks; none becomes active. A node already
    /// known is left alone, so a repeated import adds nothing.
    pub fn import_nodes(
        &mut self,
        space: Id,
        nodes: Vec<(Section, NewNode)>,
        now: i64,
    ) -> io::Result<()> {
        if !self.spaces.contains_key(&space) {
            return Err(error(SPACE_NOT_FOUND));
        }
        for (section, node) in nodes {
            let section = match (&node.kind, section) {
                (Kind::Folder(_), Section::Bookmarked) => Section::Unpinned,
                _ => section,
            };
            self.adopt_node(space, None, section, node, now);
        }
        Ok(())
    }

    /// Adds a subtree carried over from another space or profile, last in its section, unless its root is known: a
    /// repeated adopt changes nothing. A tab keeps its bookmark only with `keeps_bookmark`, its pin only with `allows_pinned`.
    pub fn adopt(
        &mut self,
        space: Id,
        node: NewNode,
        section: Section,
        allows_pinned: bool,
        keeps_bookmark: bool,
        now: i64,
    ) -> io::Result<()> {
        if !self.spaces.contains_key(&space) {
            return Err(error(SPACE_NOT_FOUND));
        }
        let section = transferred_section(
            section,
            allows_pinned,
            keeps_bookmark && matches!(node.kind, Kind::Tab(_)),
        );
        let id = node.id;
        if self.adopt_node(space, None, section, node, now) {
            self.seed_history(space, id);
        }
        Ok(())
    }

    fn adopt_node(
        &mut self,
        space: Id,
        parent: Option<Id>,
        section: Section,
        node: NewNode,
        now: i64,
    ) -> bool {
        if self.nodes.contains_key(&node.id) {
            return false;
        }
        let index = self.children(space, parent, section).len();
        let NewNode { id, kind, children } = node;
        self.insert(
            id,
            Node {
                space,
                parent,
                section,
                viewed_at: None,
                kind,
            },
            index,
        );
        for child in children {
            self.adopt_node(space, Some(id), section, child, now);
        }
        if self
            .nodes
            .get(&id)
            .and_then(Node::folder)
            .is_some_and(|folder| folder.split.is_some())
        {
            self.fix_split(id, now);
        }
        self.normalize(id, section);
        self.settle(id, now);
        true
    }

    /// Copies a space of another profile, its tree, activation history and archive, in place of what a copy cut short
    /// left here.
    pub fn adopt_space(&mut self, from: &Self, id: Id, now: i64) -> io::Result<()> {
        let space = from.spaces.get(&id).ok_or_else(|| error(SPACE_NOT_FOUND))?;
        self.remove_space(id);
        self.put_space(id, space.props.clone());
        for section in [Section::Unpinned, Section::Pinned, Section::Bookmarked] {
            for node in space
                .roots(section)
                .iter()
                .filter_map(|&root| from.subtree(root))
            {
                self.adopt_node(id, None, section, node, now);
            }
        }
        let history = space.history().copied();
        let history = history
            .filter(|&tab| open_in(&self.nodes, id, tab))
            .collect();
        self.set_history(id, history);
        for entry in from.archive.iter().filter(|entry| entry.space == id) {
            if !self.knows(entry.id) {
                self.add_archived(entry.clone());
            }
        }
        Ok(())
    }

    /// A space no window has shown yet opens on the first open tab that came in.
    fn seed_history(&mut self, space: Id, id: Id) {
        if !self.spaces[&space].history.is_empty() {
            return;
        }
        let mut tabs = Vec::new();
        self.tab_ids(id, &mut tabs);
        if let Some(first) = tabs.into_iter().find(|tab| self.nodes[tab].open_tab()) {
            self.set_history(space, vec![first]);
        }
    }

    /// The subtree of `id`, to carry to another profile.
    pub fn subtree(&self, id: Id) -> Option<NewNode> {
        let node = self.nodes.get(&id)?;
        let children = node.folder().map_or_default(|folder| {
            folder
                .children
                .iter()
                .filter_map(|&child| self.subtree(child))
                .collect()
        });
        let kind = match &node.kind {
            Kind::Tab(tab) => Kind::Tab(tab.clone()),
            Kind::Folder(folder) => Kind::Folder(Folder {
                children: Vec::new(),
                ..folder.clone()
            }),
        };
        Some(NewNode { id, kind, children })
    }

    /// Moves a tab or folder to another space of the profile, last in its section there.
    pub fn move_to_space(
        &mut self,
        id: Id,
        space: Id,
        allows_pinned: bool,
        now: i64,
    ) -> io::Result<()> {
        let node = self.nodes.get(&id).ok_or_else(|| error(NOT_FOUND))?;
        if !self.spaces.contains_key(&space) {
            return Err(error(SPACE_NOT_FOUND));
        }
        let source = node.space;
        if source == space {
            return Ok(());
        }
        if node.tab().is_some() {
            self.open_tab_node(id)?;
            self.unlocked(&[id])?;
        }
        let section = transferred_section(node.section, allows_pinned, node.tab().is_some());
        let old_parent = node.parent;
        let index = self.spaces[&space].roots(section).len();
        self.place(id, space, None, section, index);
        self.after_leaving(old_parent, Some(id), false, now);
        self.normalize(id, section);
        self.settle(id, now);
        self.seed_history(space, id);
        Ok(())
    }

    /// Takes a tab or folder out for good, the source's half of a move to another profile: nothing goes to the
    /// recently closed. Removing what is gone already changes nothing.
    pub fn remove_node(&mut self, id: Id, now: i64) {
        self.detach_from_tree(id, false, now);
    }

    /// Whether a root unpinned tab may be archived: open, web, with a URL.
    fn archivable(tab: &Tab) -> bool {
        !tab.closed()
            && matches!(tab.get(Field::Kind), None | Some("web"))
            && tab.get(Field::Url).is_some()
    }

    /// Top-level unpinned open web tabs of `space` that may be archived, skipping `excluded` and never-sleep tabs.
    /// With `before` (ms), only tabs last viewed before `before` and other than the space's last active tab.
    pub fn archive_candidates(
        &self,
        space: Id,
        before: Option<i64>,
        excluded: &HashSet<Id>,
    ) -> Vec<Id> {
        let Some(item) = self.spaces.get(&space) else {
            return Vec::new();
        };
        let active = before.and_then(|_| item.history().next().copied());
        item.roots(Section::Unpinned)
            .iter()
            .copied()
            .filter(|&id| {
                Some(id) != active
                    && !excluded.contains(&id)
                    && self.nodes.get(&id).is_some_and(|node| {
                        before.is_none_or(|cutoff| node.viewed_at.is_some_and(|at| at < cutoff))
                            && node.tab().is_some_and(|tab| {
                                Self::archivable(tab) && tab.get(Field::NeverSleep).is_none()
                            })
                    })
            })
            .collect()
    }

    /// Archives top-level unpinned web tabs of `space`; `keep_index` remembers each one's place, where undoing a Clear
    /// puts it back. Returns the ids archived.
    pub fn archive_tabs(&mut self, space: Id, ids: &[Id], keep_index: bool, now: i64) -> Vec<Id> {
        let roots = self
            .spaces
            .get(&space)
            .map_or_default(|space| space.roots(Section::Unpinned).to_vec());
        let mut archived = Vec::new();
        for &id in ids {
            let Some(at) = roots.iter().position(|&root| root == id) else {
                continue;
            };
            let Some(tab) = self
                .nodes
                .get(&id)
                .and_then(Node::tab)
                .filter(|tab| Self::archivable(tab))
            else {
                continue;
            };
            let entry = Archived {
                id,
                space,
                at: now,
                index: keep_index.then(|| u32::try_from(at).unwrap_or(NONE32)),
                tab: tab.clone(),
            };
            self.add_archived(entry);
            self.detach_from_tree(id, false, now);
            archived.push(id);
            if self
                .archive
                .iter()
                .filter(|entry| entry.space == space)
                .count()
                > ARCHIVE_PER_SPACE
                && let Some(oldest) = self
                    .archive
                    .iter()
                    .find(|entry| entry.space == space)
                    .map(|entry| entry.id)
            {
                self.take_archived(oldest);
            }
        }
        archived
    }

    /// Reopens archived tabs unloaded in their space's unpinned list, at the end or where a Clear took them from.
    /// Returns them, in the order they went back.
    pub fn restore_archived(&mut self, ids: &[Id], now: i64) -> Vec<Archived> {
        let mut entries: Vec<Archived> = ids
            .iter()
            .filter_map(|&id| self.take_archived(id))
            .collect();
        entries.sort_by_key(|entry| entry.index.unwrap_or(NONE32));
        for entry in &entries {
            if !self.spaces.contains_key(&entry.space) {
                continue;
            }
            let index = entry.index.map_or(usize::MAX, |index| index as usize);
            self.insert(
                entry.id,
                Node {
                    space: entry.space,
                    parent: None,
                    section: Section::Unpinned,
                    viewed_at: None,
                    kind: Kind::Tab(entry.tab.clone()),
                },
                index,
            );
            self.settle(entry.id, now);
        }
        entries
    }

    /// Forgets a space's archived tabs.
    pub fn clear_archive(&mut self, space: Id) {
        let ids: Vec<Id> = self
            .archive
            .iter()
            .filter(|entry| entry.space == space)
            .map(|entry| entry.id)
            .collect();
        for id in ids {
            self.take_archived(id);
        }
    }

    /// Forgets archived tabs older than `ARCHIVE_MAX_AGE_MS`.
    pub fn expire_archive(&mut self, now: i64) {
        let ids: Vec<Id> = self
            .archive
            .iter()
            .filter(|entry| entry.at < now - ARCHIVE_MAX_AGE_MS)
            .map(|entry| entry.id)
            .collect();
        for id in ids {
            self.take_archived(id);
        }
    }

    /// Fills a store never written with an older store's spaces, trees and activation, and any store with the archived
    /// tabs it does not know yet, so a repeated import adds nothing; the imported state is repaired as a load would.
    /// Synced, directory included, before it returns: the caller may drop its copy.
    pub fn import(
        &mut self,
        spaces: Vec<ImportedSpace>,
        archive: Vec<Archived>,
        now: i64,
    ) -> io::Result<()> {
        let fresh = !self.written;
        for imported in spaces.into_iter().filter(|_| fresh) {
            if self.spaces.contains_key(&imported.id) {
                continue;
            }
            let space = imported.id;
            self.put_space(space, imported.props);
            for (section, nodes) in imported.roots {
                for node in nodes {
                    let section = match (&node.kind, section) {
                        (Kind::Folder(_), Section::Bookmarked) => continue,
                        (Kind::Tab(tab), Section::Unpinned) if tab.closed() => continue,
                        _ => section,
                    };
                    self.import_node(space, None, section, node, &imported.viewed_at, now);
                }
            }
            let mut seen = HashSet::new();
            let history: Vec<Id> = imported
                .active
                .into_iter()
                .chain(imported.history)
                .filter(|&id| open_in(&self.nodes, space, id) && seen.insert(id))
                .collect();
            self.set_history(space, history);
        }
        let mut added = false;
        for entry in archive {
            if self.spaces.contains_key(&entry.space) && !self.knows(entry.id) {
                self.add_archived(entry);
                added = true;
            }
        }
        if !fresh && !added {
            return Ok(());
        }
        self.records.clear();
        self.changes = Changes::default();
        self.gone.clear();
        let whole = self.compacted();
        self.written = true;
        self.log.replace(Vec::new(), whole);
        self.log.sync()
    }

    fn import_node(
        &mut self,
        space: Id,
        parent: Option<Id>,
        section: Section,
        node: NewNode,
        viewed: &HashMap<Id, i64>,
        now: i64,
    ) {
        if self.nodes.contains_key(&node.id) {
            return;
        }
        if let Kind::Tab(tab) = &node.kind
            && tab.closed()
            && !section.saved()
        {
            return;
        }
        let index = self.children(space, parent, section).len();
        let NewNode { id, kind, children } = node;
        let viewed_at =
            (parent.is_none() && section == Section::Unpinned && matches!(&kind, Kind::Tab(_)))
                .then(|| viewed.get(&id).copied())
                .flatten();
        self.insert(
            id,
            Node {
                space,
                parent,
                section,
                viewed_at,
                kind,
            },
            index,
        );
        for child in children {
            self.import_node(space, Some(id), section, child, viewed, now);
        }
        if self
            .nodes
            .get(&id)
            .and_then(Node::folder)
            .is_some_and(|folder| folder.split.is_some())
        {
            self.fix_split(id, now);
        }
    }

    // MARK: - The log

    /// The durable spaces as a whole log, each node a record, parents first; then the activations, the recently closed
    /// and the archive, oldest first.
    fn compacted(&self) -> Vec<u8> {
        // Room for a few hundred bytes a node: growing by doublings would leave each smaller buffer behind, dirty.
        let mut bytes = Vec::with_capacity(
            256 * (self.nodes.len() + self.closed.len() + self.archive.len()) + 4096,
        );
        let mut spaces: Vec<(&Id, &Space)> = self
            .spaces
            .iter()
            .filter(|(_, space)| !space.props.private)
            .collect();
        spaces.sort_unstable_by_key(|(_, space)| space.props.sort_order);
        for &(&id, space) in &spaces {
            put_space(&mut bytes, id, &space.props);
            self.walk(id, |id, node, index| put_node(&mut bytes, id, node, index));
        }
        let mut active: Vec<_> = self
            .active
            .iter()
            .filter(|((_, space), _)| self.durable(*space))
            .collect();
        active.sort_unstable_by_key(|(key, _)| **key);
        for (&(window, space), &tab) in active {
            put_activate(&mut bytes, window, space, tab, NO_TIME);
        }
        for &(&id, space) in &spaces {
            put_history(&mut bytes, id, space.history());
        }
        for closed in &self.closed {
            if closed.spaces().any(|space| self.durable(space)) {
                put_closed(&mut bytes, closed);
            }
        }
        for archived in self
            .archive
            .iter()
            .filter(|archived| self.durable(archived.space))
        {
            put_archived(&mut bytes, archived);
        }
        bytes
    }
}

fn open_in(nodes: &HashMap<Id, Node>, space: Id, id: Id) -> bool {
    nodes
        .get(&id)
        .is_some_and(|node| node.space == space && node.open_tab())
}

fn dedup<T: PartialEq + Copy>(list: &mut Vec<T>) {
    let mut kept: Vec<T> = Vec::with_capacity(list.len());
    for &item in list.iter() {
        if !kept.contains(&item) {
            kept.push(item);
        }
    }
    *list = kept;
}

const fn transferred_section(
    section: Section,
    allows_pinned: bool,
    keeps_bookmark: bool,
) -> Section {
    match section {
        Section::Bookmarked if keeps_bookmark => Section::Bookmarked,
        Section::Pinned if allows_pinned => Section::Pinned,
        _ => Section::Unpinned,
    }
}

/// An older store's space: its props, its tree by section, the active tab and history, each tab's archive clock.
#[derive(Debug)]
pub struct ImportedSpace {
    pub id: Id,
    pub props: SpaceProps,
    pub roots: Vec<(Section, Vec<NewNode>)>,
    pub active: Option<Id>,
    pub history: Vec<Id>,
    pub viewed_at: HashMap<Id, i64>,
}

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::path::PathBuf;

    use super::*;

    const SPACE: Id = 1;
    const OTHER_SPACE: Id = 2;
    const PRIVATE: Id = 3;
    const WINDOW: u64 = 1;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lilo-tabs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn page(title: &str) -> Tab {
        let mut tab = Tab::default();
        tab.set(Field::Url, Some(&format!("https://example.com/{title}")));
        tab.set(Field::Title, Some(title));
        tab
    }

    fn props(sort_order: i64, private: bool) -> SpaceProps {
        SpaceProps {
            name: "Space".into(),
            private,
            sort_order,
            archive_after_hours: 12,
            ..SpaceProps::default()
        }
    }

    fn open(dir: &Path) -> Tabs {
        let mut tabs = Tabs::open(dir, 1).unwrap();
        tabs.put_space_props(SPACE, props(0, false));
        tabs.put_space_props(OTHER_SPACE, props(1, false));
        tabs.put_space_props(PRIVATE, props(2, true));
        tabs.finish(1).unwrap();
        tabs
    }

    fn create(tabs: &mut Tabs, space: Id, id: Id, section: Section) {
        tabs.create_tab(space, id, page(&id.to_string()), section, None, 1)
            .unwrap();
        tabs.finish(1).unwrap();
    }

    /// The sidebar of `space`, a line per node: section, id, parent and index, a tab's title, a split's panes.
    fn shape(tabs: &Tabs, space: Id) -> Vec<String> {
        let mut shape = Vec::new();
        tabs.walk(space, |id, node, index| {
            let parent = node
                .parent
                .map_or_else(String::new, |parent| parent.to_string());
            let title = node.tab().map_or_else(String::new, |tab| {
                let closed = if tab.closed() { " closed" } else { "" };
                format!(" {}{closed}", tab.get(Field::Title).unwrap_or_default())
            });
            let panes = node
                .folder()
                .and_then(|folder| folder.split.as_ref())
                .map_or_else(String::new, |layout| format!(" |{:?}", layout.panes()));
            shape.push(format!(
                "{}:{id}@{parent}#{index}{title}{panes}",
                node.section.name()
            ));
        });
        shape
    }

    fn log_len(dir: &Path) -> u64 {
        crate::log::drain();
        std::fs::metadata(dir.join("tabs.log")).map_or(0, |meta| meta.len())
    }

    #[test]
    fn a_switch_appends_one_small_record_and_a_title_change_one_field() {
        let dir = temp_dir("switch");
        let mut tabs = open(&dir);
        for id in 10..20 {
            create(&mut tabs, SPACE, id, Section::Unpinned);
        }
        let before = log_len(&dir);
        tabs.activate(WINDOW, SPACE, 12, 5).unwrap();
        let changes = tabs.finish(1).unwrap();
        assert_eq!(changes.active, [(WINDOW, SPACE, Some(12))]);
        assert!(changes.spaces.is_empty() && changes.tabs.is_empty());
        let switch = log_len(&dir) - before;
        assert_eq!(switch, 1 + 8 + 16 + 17 + 8, "one ACTIVATE record");
        tabs.activate(WINDOW, SPACE, 12, 6).unwrap();
        tabs.finish(1).unwrap();
        assert_eq!(
            log_len(&dir) - before,
            switch,
            "showing the shown tab writes nothing"
        );

        let before = log_len(&dir);
        tabs.update(
            13,
            &[
                (Field::Title, Some("renamed")),
                (Field::Url, Some("https://example.com/13")),
            ],
        )
        .unwrap();
        let changes = tabs.finish(1).unwrap();
        assert_eq!(changes.tabs, [(13, Field::Title)], "only what changed");
        assert_eq!(log_len(&dir) - before, 1 + 16 + 1 + 4 + 7);
        drop(tabs);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn two_windows_on_one_space_keep_their_own_active_tab() {
        let dir = temp_dir("windows");
        let mut tabs = open(&dir);
        for id in 10..14 {
            create(&mut tabs, SPACE, id, Section::Unpinned);
        }
        tabs.activate(1, SPACE, 10, 2).unwrap();
        tabs.activate(2, SPACE, 11, 3).unwrap();
        tabs.activate(1, SPACE, 12, 4).unwrap();
        assert_eq!(
            tabs.finish(1).unwrap().active,
            [(1, SPACE, Some(12)), (2, SPACE, Some(11))]
        );
        assert_eq!(
            (tabs.active(1, SPACE), tabs.active(2, SPACE)),
            (Some(12), Some(11))
        );
        assert_eq!(
            tabs.active(3, SPACE),
            Some(12),
            "a new window opens on the last activated"
        );

        tabs.close(12, true, &[], 5).unwrap();
        let changes = tabs.finish(1).unwrap();
        assert_eq!(
            changes.active,
            [(1, SPACE, Some(11))],
            "only the window that showed it moves"
        );
        assert_eq!(tabs.active(2, SPACE), Some(11));
        drop(tabs);
        let tabs = Tabs::open(&dir, 9).unwrap();
        assert_eq!(
            (tabs.active(1, SPACE), tabs.active(2, SPACE)),
            (Some(11), Some(11))
        );
        drop(tabs);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_tree_survives_a_reopen_a_torn_record_and_compactions() {
        let dir = temp_dir("reopen");
        drop(Tabs::open(&dir, 1).unwrap());
        assert!(
            !dir.join("tabs.log").exists(),
            "an untouched store writes nothing"
        );

        let mut tabs = open(&dir);
        for (id, name) in [(100, "A"), (101, "B")] {
            let folder = Folder {
                name: name.into(),
                ..Folder::default()
            };
            tabs.create_folder(SPACE, id, folder, Section::Unpinned, None)
                .unwrap();
        }
        for id in 10..300 {
            let section = if id < 15 {
                Section::Pinned
            } else {
                Section::Unpinned
            };
            create(&mut tabs, SPACE, id, section);
        }
        for id in 20..80 {
            let folder = if id % 2 == 0 { 100 } else { 101 };
            tabs.move_item(id, Some(folder), Section::Unpinned, Insert::Index(0), 2)
                .unwrap();
        }
        tabs.split(280, 281, true, false, 200, 3).unwrap();
        tabs.set_bookmarked(90, true, 3).unwrap();
        tabs.set_home(10, Some("https://example.com/home")).unwrap();
        tabs.activate(WINDOW, SPACE, 40, 4).unwrap();
        tabs.finish(1).unwrap();
        for id in 0..5000 {
            tabs.update(150, &[(Field::Title, Some(&format!("title {id}")))])
                .unwrap();
            tabs.finish(1).unwrap();
        }
        tabs.close(41, true, &[], 5).unwrap();
        tabs.archive_tabs(SPACE, &[200, 250, 251], true, 6);
        tabs.finish(1).unwrap();
        assert!(tabs.log.compacted() > 0, "the log compacted along the way");
        let before = shape(&tabs, SPACE);
        let closed: Vec<_> = tabs.recently_closed().cloned().collect();
        let archived = tabs.archived().to_vec();
        drop(tabs);
        let mut log = OpenOptions::new()
            .append(true)
            .open(dir.join("tabs.log"))
            .unwrap();
        log.write_all(&[SET, 9, 0, 0]).unwrap();
        drop(log);

        let mut tabs = Tabs::open(&dir, 9).unwrap();
        assert_eq!(shape(&tabs, SPACE), before);
        assert_eq!(tabs.active(WINDOW, SPACE), Some(40));
        assert_eq!(tabs.recently_closed().cloned().collect::<Vec<_>>(), closed);
        assert_eq!(tabs.archived(), archived);
        let home = tabs
            .node(10)
            .and_then(Node::tab)
            .and_then(|tab| tab.get(Field::HomeUrl));
        assert_eq!(home, Some("https://example.com/home"));
        create(&mut tabs, SPACE, 999, Section::Unpinned);
        let after = shape(&tabs, SPACE);
        drop(tabs);
        let tabs = Tabs::open(&dir, 9).unwrap();
        assert_eq!(shape(&tabs, SPACE), after, "a write after the tear lands");
        drop(tabs);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_private_space_never_reaches_the_log_and_a_tab_carried_out_of_it_does() {
        let dir = temp_dir("private");
        let mut tabs = open(&dir);
        let before = log_len(&dir);
        tabs.create_folder(PRIVATE, 100, Folder::default(), Section::Unpinned, None)
            .unwrap();
        for id in 10..14 {
            create(&mut tabs, PRIVATE, id, Section::Unpinned);
        }
        tabs.move_item(11, Some(100), Section::Unpinned, Insert::Index(0), 2)
            .unwrap();
        tabs.activate(WINDOW, PRIVATE, 10, 2).unwrap();
        tabs.update(10, &[(Field::Title, Some("secret"))]).unwrap();
        tabs.close(12, true, &[], 3).unwrap();
        tabs.finish(1).unwrap();
        assert_eq!(
            log_len(&dir),
            before,
            "nothing of a private space is written"
        );

        tabs.move_to_space(100, SPACE, false, 4).unwrap();
        tabs.finish(1).unwrap();
        drop(tabs);
        let tabs = Tabs::open(&dir, 9).unwrap();
        assert!(tabs.space(PRIVATE).is_none());
        assert_eq!(
            shape(&tabs, SPACE),
            ["unpinned:100@#0", "unpinned:11@100#0 11"]
        );
        assert!(tabs.recently_closed().next().is_none());
        drop(tabs);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_closed_tab_comes_back_in_place_and_the_oldest_past_25_is_forgotten() {
        let dir = temp_dir("closed");
        let mut tabs = open(&dir);
        tabs.create_folder(SPACE, 100, Folder::default(), Section::Unpinned, None)
            .unwrap();
        for id in 10..40 {
            create(&mut tabs, SPACE, id, Section::Unpinned);
        }
        tabs.move_item(10, Some(100), Section::Unpinned, Insert::Index(0), 2)
            .unwrap();
        tabs.move_item(11, Some(100), Section::Unpinned, Insert::Index(1), 2)
            .unwrap();
        tabs.finish(1).unwrap();
        tabs.close(11, true, &[], 3).unwrap();
        assert!(
            tabs.finish(1).unwrap().forget.is_empty(),
            "a recorded tab keeps its page state"
        );
        let entry = tabs.recently_closed().last().unwrap().id;
        let reopened = tabs.reopen(entry, None, Some(WINDOW), 4).unwrap();
        tabs.finish(1).unwrap();
        assert_eq!(reopened[0].id, 11);
        assert_eq!(tabs.node(11).unwrap().parent, Some(100));
        assert_eq!(tabs.index_of(11), 1);
        assert_eq!(tabs.active(WINDOW, SPACE), Some(11));

        tabs.close(10, false, &[], 5).unwrap();
        tabs.close(11, false, &[], 5).unwrap();
        let changes = tabs.finish(1).unwrap();
        assert_eq!(changes.forget, [10, 11], "unrecorded tabs are forgotten");
        assert!(tabs.node(100).is_none(), "a folder its last tab left goes");

        for id in 12..38 {
            tabs.close(id, true, &[], 6).unwrap();
        }
        let changes = tabs.finish(1).unwrap();
        assert_eq!(tabs.recently_closed().count(), RECENTLY_CLOSED);
        assert_eq!(changes.forget, [12], "the oldest past the bound");
        drop(tabs);
        let tabs = Tabs::open(&dir, 9).unwrap();
        assert_eq!(tabs.recently_closed().count(), RECENTLY_CLOSED);
        assert_eq!(tabs.recently_closed().next().unwrap().tabs[0].id, 13);
        drop(tabs);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_split_keeps_its_layout_on_its_panes_and_dissolves_under_two() {
        let dir = temp_dir("split");
        let mut tabs = open(&dir);
        for id in 10..16 {
            create(&mut tabs, SPACE, id, Section::Unpinned);
        }
        tabs.split(11, 10, false, false, 100, 2).unwrap();
        tabs.split(12, 11, true, true, 0, 2).unwrap();
        tabs.finish(1).unwrap();
        assert_eq!(
            shape(&tabs, SPACE)[..4],
            [
                "unpinned:100@#0 |[10, 12, 11]",
                "unpinned:10@100#0 10",
                "unpinned:12@100#1 12",
                "unpinned:11@100#2 11"
            ]
        );
        tabs.close(12, true, &[], 3).unwrap();
        tabs.finish(1).unwrap();
        assert_eq!(shape(&tabs, SPACE)[0], "unpinned:100@#0 |[10, 11]");
        tabs.unsplit(11, 4).unwrap();
        tabs.finish(1).unwrap();
        assert!(
            tabs.node(100).is_none(),
            "one pane left: the split dissolves"
        );
        assert_eq!(tabs.node(10).unwrap().parent, None);
        assert!(
            tabs.node(10).unwrap().viewed_at.is_some(),
            "back at the root, its archive clock runs"
        );
        let after = shape(&tabs, SPACE);
        drop(tabs);
        let tabs = Tabs::open(&dir, 9).unwrap();
        assert_eq!(shape(&tabs, SPACE), after);
        drop(tabs);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_pinned_tab_closes_to_its_home_and_stays() {
        let dir = temp_dir("home");
        let mut tabs = open(&dir);
        create(&mut tabs, SPACE, 10, Section::Unpinned);
        tabs.set_pinned(10, true, 2).unwrap();
        tabs.update(
            10,
            &[
                (Field::Url, Some("https://example.com/away")),
                (Field::Title, Some("away")),
            ],
        )
        .unwrap();
        tabs.rename(10, Some("  mine ")).unwrap();
        tabs.close(10, true, &[], 3).unwrap();
        tabs.finish(1).unwrap();
        let tab = tabs.node(10).and_then(Node::tab).unwrap();
        assert!(tab.closed());
        assert_eq!(tab.get(Field::Url), Some("https://example.com/10"));
        assert_eq!(tab.get(Field::CustomTitle), Some("mine"));
        assert!(
            tabs.recently_closed().next().is_none(),
            "a pinned tab stays in the sidebar"
        );
        tabs.activate(WINDOW, SPACE, 10, 4).unwrap();
        tabs.finish(1).unwrap();
        assert!(!tabs.node(10).and_then(Node::tab).unwrap().closed());
        drop(tabs);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_move_across_profiles_repeated_adds_nothing() {
        let (source_dir, target_dir) = (temp_dir("source"), temp_dir("target"));
        let mut source = open(&source_dir);
        let mut target = open(&target_dir);
        source
            .create_folder(SPACE, 100, Folder::default(), Section::Unpinned, None)
            .unwrap();
        for id in 10..13 {
            create(&mut source, SPACE, id, Section::Unpinned);
            source
                .move_item(id, Some(100), Section::Unpinned, Insert::Index(9), 2)
                .unwrap();
        }
        source.finish(1).unwrap();
        let node = source.subtree(100).unwrap();
        for _ in 0..2 {
            target
                .adopt(OTHER_SPACE, node.clone(), Section::Unpinned, true, false, 3)
                .unwrap();
            target.finish(1).unwrap();
            source.remove_node(100, 3);
            source.finish(1).unwrap();
        }
        let moved = shape(&target, OTHER_SPACE);
        assert_eq!(moved.len(), 4);
        assert!(source.node(100).is_none() && source.node(10).is_none());
        drop((source, target));
        assert_eq!(
            shape(&Tabs::open(&target_dir, 9).unwrap(), OTHER_SPACE),
            moved
        );
        assert!(Tabs::open(&source_dir, 9).unwrap().node(100).is_none());
        std::fs::remove_dir_all(source_dir).unwrap();
        std::fs::remove_dir_all(target_dir).unwrap();
    }

    #[test]
    fn an_import_runs_once_into_a_store_never_written() {
        let dir = temp_dir("import");
        let mut tabs = Tabs::open(&dir, 1).unwrap();
        let tab = |id: Id| NewNode {
            id,
            kind: Kind::Tab(page(&id.to_string())),
            children: Vec::new(),
        };
        let mut closed = page("closed");
        closed.set(Field::Closed, Some(""));
        let space = || ImportedSpace {
            id: SPACE,
            props: props(0, false),
            roots: vec![
                (Section::Pinned, vec![tab(10)]),
                (
                    Section::Unpinned,
                    vec![
                        NewNode {
                            id: 100,
                            kind: Kind::Folder(Folder {
                                split: Some(Layout::Pane(11)),
                                ..Folder::default()
                            }),
                            children: vec![tab(11), tab(12)],
                        },
                        NewNode {
                            id: 13,
                            kind: Kind::Tab(closed.clone()),
                            children: Vec::new(),
                        },
                        tab(14),
                    ],
                ),
            ],
            active: Some(14),
            history: vec![11, 13, 99],
            viewed_at: HashMap::from([(14, 7)]),
        };
        let archived = || Archived {
            id: 50,
            space: SPACE,
            at: 8,
            index: Some(2),
            tab: page("old"),
        };
        tabs.import(vec![space()], vec![archived()], 9).unwrap();
        let check = |tabs: &Tabs| {
            assert_eq!(
                shape(tabs, SPACE),
                [
                    "pinned:10@#0 10",
                    "unpinned:100@#0 |[11, 12]",
                    "unpinned:11@100#0 11",
                    "unpinned:12@100#1 12",
                    "unpinned:14@#1 14"
                ],
                "a closed regular tab is dropped, the split takes both panes"
            );
            assert_eq!(tabs.active(WINDOW, SPACE), Some(14));
            assert_eq!(tabs.node(14).unwrap().viewed_at, Some(7));
            assert_eq!(tabs.archived().len(), 1);
        };
        check(&tabs);
        drop(tabs);
        let mut tabs = Tabs::open(&dir, 1).unwrap();
        check(&tabs);
        tabs.delete_space(SPACE);
        tabs.finish(1).unwrap();
        tabs.import(vec![space()], vec![archived()], 9).unwrap();
        assert!(
            tabs.space(SPACE).is_none(),
            "a store already written takes no import"
        );
        drop(tabs);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_archive_puts_a_cleared_tab_back_in_place_and_expires() {
        let dir = temp_dir("archive");
        let mut tabs = open(&dir);
        for id in 10..15 {
            create(&mut tabs, SPACE, id, Section::Unpinned);
        }
        tabs.activate(WINDOW, SPACE, 14, 2).unwrap();
        let archived = tabs.archive_tabs(SPACE, &[11, 13], true, 3);
        let changes = tabs.finish(1).unwrap();
        assert_eq!(archived, [11, 13]);
        assert!(
            changes.forget.is_empty(),
            "an archived tab keeps its page state"
        );
        tabs.restore_archived(&[13, 11], 4);
        tabs.finish(1).unwrap();
        assert_eq!(
            tabs.space(SPACE).unwrap().roots(Section::Unpinned),
            [10, 11, 12, 13, 14]
        );
        tabs.archive_tabs(SPACE, &[10], false, 5);
        tabs.finish(1).unwrap();
        tabs.expire_archive(5 + ARCHIVE_MAX_AGE_MS + 1);
        assert_eq!(tabs.finish(1).unwrap().forget, [10]);
        drop(tabs);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn two_windows_on_one_space_keep_their_own_active_tab_until_one_closes() {
        let dir = temp_dir("window-actives");
        let mut tabs = open(&dir);
        for id in 10..13 {
            create(&mut tabs, SPACE, id, Section::Unpinned);
        }
        tabs.activate(1, SPACE, 10, 2).unwrap();
        tabs.activate(2, SPACE, 11, 3).unwrap();
        tabs.finish(1).unwrap();
        drop(tabs);

        let mut tabs = Tabs::open(&dir, 9).unwrap();
        assert_eq!(tabs.active(1, SPACE), Some(10));
        assert_eq!(tabs.active(2, SPACE), Some(11));
        tabs.activate(1, SPACE, 12, 4).unwrap();
        tabs.close_window(2, false, 5);
        tabs.finish(1).unwrap();
        assert_eq!(tabs.recently_closed().count(), 0);
        drop(tabs);

        let tabs = Tabs::open(&dir, 9).unwrap();
        assert_eq!(tabs.active(1, SPACE), Some(12));
        assert_eq!(
            tabs.active(2, SPACE),
            Some(12),
            "a closed window's number starts from the space's history"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_closed_window_and_a_removed_placeholder_reopen_after_a_restart() {
        let dir = temp_dir("closed-window");
        let mut tabs = open(&dir);
        for id in 10..13 {
            create(&mut tabs, SPACE, id, Section::Unpinned);
        }
        create(&mut tabs, SPACE, 20, Section::Pinned);
        tabs.activate(WINDOW, SPACE, 11, 2).unwrap();
        tabs.show(WINDOW, Some(SPACE));
        tabs.close_window(WINDOW, true, 3);
        tabs.close(20, true, &[], 4).unwrap();
        tabs.set_pinned(20, false, 5).unwrap();
        tabs.close(12, true, &[(Field::GitBranch, Some("main"))], 6)
            .unwrap();
        let changes = tabs.finish(1).unwrap();
        assert!(changes.closed);
        assert_eq!(tabs.shown().count(), 0, "a closed window shows nothing");
        drop(tabs);

        let mut tabs = Tabs::open(&dir, 9).unwrap();
        let entries: Vec<_> = tabs.recently_closed().cloned().collect();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].window, Some((SPACE, Some(11))));
        assert!(
            entries[0].tabs.is_empty(),
            "the window's tabs stay in its space"
        );
        assert_eq!(entries[1].tabs[0].section, Section::Pinned);
        assert_eq!(entries[2].tabs[0].tab.get(Field::GitBranch), Some("main"));

        tabs.reopen(entries[1].id, None, Some(WINDOW), 10).unwrap();
        tabs.finish(1).unwrap();
        let node = tabs.node(20).unwrap();
        assert_eq!(node.section, Section::Pinned);
        assert!(
            node.tab().is_some_and(Tab::closed),
            "the placeholder comes back as it was"
        );

        tabs.remove_closed_pages(i64::MIN, |_| true);
        tabs.finish(1).unwrap();
        assert_eq!(
            tabs.recently_closed().count(),
            1,
            "clearing history keeps a closed window"
        );
        tabs.delete_space(SPACE);
        assert!(tabs.finish(1).unwrap().closed);
        assert_eq!(
            tabs.recently_closed().count(),
            0,
            "its space gone, a closed window goes"
        );
        drop(tabs);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_older_archive_moves_into_a_written_store_once() {
        let dir = temp_dir("archive-import");
        let mut tabs = open(&dir);
        create(&mut tabs, SPACE, 10, Section::Unpinned);
        let archived = |id| Archived {
            id,
            space: SPACE,
            at: 8,
            index: None,
            tab: page("old"),
        };
        tabs.import(
            Vec::new(),
            vec![archived(30), archived(31), archived(10)],
            9,
        )
        .unwrap();
        assert_eq!(
            tabs.archived().len(),
            2,
            "an id the store knows is not imported"
        );
        tabs.restore_archived(&[30], 10);
        tabs.finish(1).unwrap();
        drop(tabs);

        let mut tabs = Tabs::open(&dir, 9).unwrap();
        tabs.import(Vec::new(), vec![archived(30), archived(31)], 9)
            .unwrap();
        assert_eq!(
            tabs.archived()
                .iter()
                .map(|entry| entry.id)
                .collect::<Vec<_>>(),
            [31],
            "a repeated import adds nothing, a restored tab included"
        );
        drop(tabs);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_archive_import_lost_before_its_sync_imports_again_once() {
        let dir = temp_dir("archive-import-crash");
        let mut tabs = open(&dir);
        create(&mut tabs, SPACE, 10, Section::Unpinned);
        tabs.finish(1).unwrap();
        crate::log::drain();
        let log = dir.join("tabs.log");
        let unsynced = std::fs::read(&log).unwrap();
        let archived = || Archived {
            id: 30,
            space: SPACE,
            at: 8,
            index: None,
            tab: page("old"),
        };
        tabs.import(Vec::new(), vec![archived()], 9).unwrap();
        drop(tabs);
        // A crash before the import's sync: the log holds what it held before, and the archive file is still there.
        std::fs::write(&log, unsynced).unwrap();

        let mut tabs = Tabs::open(&dir, 9).unwrap();
        assert!(tabs.archived().is_empty());
        tabs.import(Vec::new(), vec![archived()], 9).unwrap();
        tabs.import(Vec::new(), vec![archived()], 9).unwrap();
        drop(tabs);
        let tabs = Tabs::open(&dir, 9).unwrap();
        assert_eq!(
            tabs.archived()
                .iter()
                .map(|entry| entry.id)
                .collect::<Vec<_>>(),
            [30]
        );
        drop(tabs);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
