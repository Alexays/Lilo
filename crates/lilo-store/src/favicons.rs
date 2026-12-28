//! Favicons: each site's icon at the size a Retina sidebar draws it (a PNG up to 64 px, or an SVG up to 16 KB), as its
//! raw bytes and type, with its dominant color. Kept by site within a data store: the profile's, or a private space's,
//! which never reaches the disk. Past `MAX_BYTES`, the least recently used go first. Replies carry `data:` URLs, encoded
//! as they are written.
//!
//! Served from memory, each icon as its own record. Each change to the profile's icons appends a record to
//! `favicons.log` through the writer thread of `log`; once the log outgrows twice its last compaction, the icons' records
//! are handed over as the whole log, shared with no copy, least recently used first, so a replay puts them back in that
//! order. A store never changed writes nothing.
//!
//! Record, little endian: kind (u8). `PUT`: checked (i64), then the lengths of the site, color, icon url, type and
//! bytes (u32 each), then their bytes. `REMOVE`: site length (u32), site.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::Arc;

use memmap2::Mmap;
use stitch_sdk::json;

use crate::log::Log;

/// 4 MiB, about 1300 icons of 3 KB: a 64 px PNG takes 1.5 to 4.5 KB.
pub const MAX_BYTES: usize = 4 << 20;
/// A 64 px PNG or a 16 KB SVG, with room to spare.
const MAX_ICON: usize = 24 * 1024;
/// A log under this many bytes never compacts: a few dozen icons cost less appended than rewritten.
const COMPACT_FLOOR: u64 = 256 * 1024;
const PUT: u8 = 1;
const REMOVE: u8 = 2;
/// A `PUT` record's bytes before its fields.
const HEADER: usize = 29;

/// The replies a window holds icons in, each its own map: every icon crosses the bridge once per window and list.
#[derive(Debug, Clone, Copy)]
pub enum List {
    HistoryPage,
    HistoryResults,
    ArchivedTabs,
    Sidebar,
}

#[derive(Debug)]
pub struct Icon {
    /// Its `PUT` record, checked to hold UTF-8 text fields: shared with the writer by a compaction.
    record: Arc<[u8]>,
    used: i64,
}

impl Icon {
    /// Field `at` of the record: site, color, icon url, type, bytes.
    fn field(&self, at: usize) -> &[u8] {
        let length = |at: usize| {
            u32::from_le_bytes(
                self.record[9 + 4 * at..13 + 4 * at]
                    .try_into()
                    .unwrap_or_default(),
            ) as usize
        };
        let start = HEADER + (0..at).map(length).sum::<usize>();
        &self.record[start..start + length(at)]
    }

    fn text(&self, at: usize) -> &str {
        std::str::from_utf8(self.field(at)).unwrap_or_default()
    }

    /// `#RRGGBB`, or empty when the icon has none.
    pub fn color(&self) -> &str {
        self.text(1)
    }

    /// Where it was loaded from, or empty.
    pub fn icon_url(&self) -> &str {
        self.text(2)
    }

    /// When it was last fetched, in ms.
    pub fn checked(&self) -> i64 {
        i64::from_le_bytes(self.record[1..9].try_into().unwrap_or_default())
    }

    /// `image/png` or `image/svg+xml`, say.
    fn mime(&self) -> &str {
        self.text(3)
    }

    fn data(&self) -> &[u8] {
        self.field(4)
    }

    fn bytes(&self) -> usize {
        self.record.len() - HEADER
    }

    /// Writes the icon as a JSON string holding its `data:` URL.
    pub fn write_data_url(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(b"\"data:");
        out.extend_from_slice(self.mime().as_bytes());
        out.extend_from_slice(b";base64,");
        base64(out, self.data());
        out.push(b'"');
    }
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
/// Each byte's value in `BASE64`, or 64 when it is none.
const BASE64_VALUES: [u8; 256] = {
    let mut values = [64; 256];
    let mut at: u8 = 0;
    while at < 64 {
        values[BASE64[at as usize] as usize] = at;
        at += 1;
    }
    values
};

fn base64(out: &mut Vec<u8>, bytes: &[u8]) {
    out.reserve(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let triple = chunk.iter().enumerate().fold(0u32, |triple, (at, &byte)| {
            triple | u32::from(byte) << (16 - 8 * at)
        });
        for at in 0..4 {
            out.push(if at <= chunk.len() {
                BASE64[(triple >> (18 - 6 * at) & 63) as usize]
            } else {
                b'='
            });
        }
    }
}

/// An icon to store: what `put` and `import` take.
#[derive(Debug)]
pub struct Put<'a> {
    pub data_url: &'a str,
    pub color: &'a str,
    pub icon_url: &'a str,
    pub checked: i64,
}

/// The key of a site's icon: the site in the profile's store, after the private space's id in its own. A site never
/// holds a `/`, so only a private key does.
pub fn key(partition: Option<&str>, site: &str) -> String {
    partition.map_or_else(
        || site.to_owned(),
        |partition| format!("{partition}/{site}"),
    )
}

fn durable(key: &str) -> bool {
    !key.contains('/')
}

/// A record of the log, read in place.
enum Record<'a> {
    Put(&'a str),
    Remove(&'a str),
}

/// The record `bytes` starts with, and its length; none for a torn one.
fn record(bytes: &[u8]) -> Option<(Record<'_>, usize)> {
    let u32_at = |offset: usize| {
        Some(u32::from_le_bytes(bytes.get(offset..offset + 4)?.try_into().ok()?) as usize)
    };
    let field = |start: usize, length: usize| bytes.get(start..start + length);
    let text = |start: usize, length: usize| std::str::from_utf8(field(start, length)?).ok();
    match *bytes.first()? {
        REMOVE => {
            let length = u32_at(1)?;
            Some((Record::Remove(text(5, length)?), 5 + length))
        }
        PUT => {
            let lengths = [
                u32_at(9)?,
                u32_at(13)?,
                u32_at(17)?,
                u32_at(21)?,
                u32_at(25)?,
            ];
            let mut starts = [0; 5];
            let mut start = HEADER;
            for (at, length) in lengths.iter().enumerate() {
                starts[at] = start;
                start += length;
            }
            for at in 1..4 {
                text(starts[at], lengths[at])?;
            }
            field(starts[4], lengths[4])?;
            Some((Record::Put(text(starts[0], lengths[0])?), start))
        }
        _ => None,
    }
}

/// The `PUT` record of `put` at `key`, its base64 data URL, padded or not, decoded straight into it: one allocation,
/// which the icon and the log then share. None for a URL that is not an icon's.
fn put_record(key: &str, put: &Put<'_>) -> Option<Arc<[u8]>> {
    let (mime, text) = put.data_url.strip_prefix("data:")?.split_once(";base64,")?;
    let valid = |byte: u8| byte.is_ascii_alphanumeric() || b"+-./".contains(&byte);
    if !mime.starts_with("image/")
        || !mime.bytes().all(valid)
        || text.len() > MAX_ICON.div_ceil(3) * 4
    {
        return None;
    }
    let text = text.trim_end_matches('=').as_bytes();
    if text.len() % 4 == 1 {
        return None;
    }
    let fields: [&[u8]; 4] = [
        key.as_bytes(),
        put.color.as_bytes(),
        put.icon_url.as_bytes(),
        mime.as_bytes(),
    ];
    let data = text.len() / 4 * 3 + (text.len() % 4).saturating_sub(1);
    let length = HEADER + fields.iter().map(|field| field.len()).sum::<usize>() + data;
    let mut record: Arc<[u8]> = std::iter::repeat_n(0, length).collect();
    let out = Arc::get_mut(&mut record)?;
    out[0] = PUT;
    out[1..9].copy_from_slice(&put.checked.to_le_bytes());
    let lengths = fields.iter().map(|field| field.len()).chain([data]);
    for (at, length) in lengths.enumerate() {
        let length = u32::try_from(length).unwrap_or(u32::MAX);
        out[9 + 4 * at..13 + 4 * at].copy_from_slice(&length.to_le_bytes());
    }
    let mut at = HEADER;
    for field in fields {
        out[at..at + field.len()].copy_from_slice(field);
        at += field.len();
    }
    for chunk in text.chunks(4) {
        let mut quad = 0u32;
        for (index, &char) in chunk.iter().enumerate() {
            let value = BASE64_VALUES[char as usize];
            if value == 64 {
                return None;
            }
            quad |= u32::from(value) << (18 - 6 * index);
        }
        let bytes = &quad.to_be_bytes()[1..chunk.len()];
        out[at..at + bytes.len()].copy_from_slice(bytes);
        at += bytes.len();
    }
    Some(record)
}

#[derive(Debug)]
pub struct Favicons {
    icons: HashMap<Box<str>, Icon>,
    /// Keys by `used`, least recently used first.
    order: BTreeMap<i64, Box<str>>,
    /// The `used` of the most and least recently used icons: a use takes the next above, an import the next below.
    newest: i64,
    oldest: i64,
    bytes: usize,
    /// What each window already holds, by list: keys.
    sent: HashMap<u64, [HashSet<Box<str>>; 4]>,
    log: Log,
}

impl Favicons {
    /// Opens the icons kept in `dir`.
    pub fn open(dir: &Path) -> io::Result<Self> {
        let path = dir.join("favicons.log");
        let mut favicons = Self {
            icons: HashMap::new(),
            order: BTreeMap::new(),
            newest: 0,
            oldest: 0,
            bytes: 0,
            sent: HashMap::new(),
            log: Log::new(path.clone(), 0),
        };
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(favicons),
            Err(error) => return Err(error),
        };
        // Mapped, not read: a copy of a log of megabytes would stay in the heap, freed but dirty.
        // SAFETY: nothing writes the log while it is mapped: its writes start with the store this opens.
        #[expect(unsafe_code, reason = "a memory map has no safe constructor")]
        let bytes = unsafe { Mmap::map(&file)? };
        let valid = favicons.replay(&bytes) as u64;
        favicons.log = Log::new(path, valid);
        Ok(favicons)
    }

    /// Applies the records of `bytes`, and how many bytes they took: the rest is a torn record.
    fn replay(&mut self, bytes: &[u8]) -> usize {
        let mut at = 0;
        while let Some((record, taken)) = record(&bytes[at..]) {
            match record {
                Record::Put(key) => {
                    let icon = Icon {
                        record: bytes[at..at + taken].into(),
                        used: 0,
                    };
                    self.insert(key.into(), icon);
                }
                Record::Remove(key) => {
                    self.take(key);
                }
            }
            at += taken;
        }
        at
    }

    /// Puts the icon in as the most recently used, then lets the least recently used go past the cap.
    fn insert(&mut self, key: Box<str>, mut icon: Icon) {
        self.take(&key);
        self.newest += 1;
        icon.used = self.newest;
        self.bytes += icon.bytes();
        self.order.insert(icon.used, key.clone());
        self.icons.insert(key, icon);
        while self.bytes > MAX_BYTES
            && let Some((_, oldest)) = self.order.pop_first()
        {
            if let Some(icon) = self.icons.remove(&oldest) {
                self.bytes -= icon.bytes();
            }
        }
    }

    fn take(&mut self, key: &str) -> Option<Icon> {
        let icon = self.icons.remove(key)?;
        self.order.remove(&icon.used);
        self.bytes -= icon.bytes();
        Some(icon)
    }

    /// The icon at `key`, which counts as a use.
    pub fn get(&mut self, key: &str) -> Option<&Icon> {
        let icon = self.icons.get_mut(key)?;
        if icon.used != self.newest {
            let owned = self.order.remove(&icon.used).unwrap_or_else(|| key.into());
            self.newest += 1;
            icon.used = self.newest;
            self.order.insert(icon.used, owned);
        }
        Some(icon)
    }

    /// Stores the icon at `key`, and whether it changed: the same bytes from the same place only count as a use and
    /// a fetch. A changed icon goes to every window again.
    pub fn put(&mut self, key: &str, put: &Put<'_>) -> io::Result<bool> {
        let Some(record) = put_record(key, put) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a favicon data URL",
            ));
        };
        // The same record but for when it was fetched.
        if let Some(icon) = self.icons.get_mut(key)
            && icon.record[9..] == record[9..]
        {
            let checked = put.checked.to_le_bytes();
            // A compaction in flight holds the record: the icon takes a copy.
            if let Some(record) = Arc::get_mut(&mut icon.record) {
                record[1..9].copy_from_slice(&checked);
            } else {
                let mut record = icon.record.to_vec();
                record[1..9].copy_from_slice(&checked);
                icon.record = record.into();
            }
            self.get(key);
            return Ok(false);
        }
        for lists in self.sent.values_mut() {
            for list in lists {
                list.remove(key);
            }
        }
        let icon = Icon {
            record: Arc::clone(&record),
            used: 0,
        };
        self.insert(key.into(), icon);
        if durable(key) {
            self.write(record);
        }
        Ok(true)
    }

    /// Removes the icon at `key`, so the next page load fetches it again.
    pub fn remove(&mut self, key: &str) -> io::Result<()> {
        if self.take(key).is_none() || !durable(key) {
            return Ok(());
        }
        let mut record = Vec::with_capacity(5 + key.len());
        record.push(REMOVE);
        record.extend_from_slice(&u32::try_from(key.len()).unwrap_or(u32::MAX).to_le_bytes());
        record.extend_from_slice(key.as_bytes());
        self.write(record.into());
        Ok(())
    }

    /// Adds the icons of sites it has none of, as the least recently used, until the cap: another browser's icons, or
    /// an older store's, newest first. Synced, directory included, before it returns: the caller may drop its copy.
    pub fn import<'a>(
        &mut self,
        icons: impl IntoIterator<Item = (String, Put<'a>)>,
    ) -> io::Result<()> {
        let mut added = false;
        for (key, put) in icons {
            if self.icons.contains_key(key.as_str()) {
                continue;
            }
            let Some(record) = put_record(&key, &put) else {
                continue;
            };
            let icon = Icon {
                record,
                used: self.oldest - 1,
            };
            let bytes = icon.bytes();
            if self.bytes + bytes > MAX_BYTES {
                break;
            }
            self.oldest -= 1;
            self.bytes += bytes;
            let key: Box<str> = key.into();
            self.order.insert(icon.used, key.clone());
            self.icons.insert(key, icon);
            added = true;
        }
        if !added {
            return Ok(());
        }
        let records = self.records();
        self.log.replace(records, Vec::new());
        self.log.sync()
    }

    /// Writes `{"site":"data URL",...}`, each encoded once: the icons of `sites` within `partition` that `window`'s `list` does not hold
    /// yet, each once, then counts them as held. Without a window, every icon found.
    pub fn join<'s>(
        &mut self,
        out: &mut Vec<u8>,
        window: Option<u64>,
        list: List,
        partition: Option<&str>,
        sites: impl IntoIterator<Item = &'s str>,
    ) {
        out.push(b'{');
        let mut first = true;
        let mut seen = HashSet::new();
        for site in sites {
            if site.is_empty() || !seen.insert(site) {
                continue;
            }
            let key: Cow<'_, str> = match partition {
                Some(partition) => Cow::Owned(format!("{partition}/{site}")),
                None => Cow::Borrowed(site),
            };
            if let Some(window) = window
                && self
                    .sent
                    .get(&window)
                    .is_some_and(|lists| lists[list as usize].contains(key.as_ref()))
            {
                continue;
            }
            let Some(icon) = self.get(key.as_ref()) else {
                continue;
            };
            if !first {
                out.push(b',');
            }
            first = false;
            json::string(out, site);
            out.push(b':');
            icon.write_data_url(out);
            if let Some(window) = window {
                self.sent.entry(window).or_default()[list as usize].insert(key.into_owned().into());
            }
        }
        out.push(b'}');
    }

    /// Forgets what `window` holds: it closed, or its interface reloaded.
    pub fn forget(&mut self, window: u64) {
        self.sent.remove(&window);
    }

    /// Frees a private space's icons: it closed.
    pub fn drop_partition(&mut self, partition: &str) {
        let prefix = key(Some(partition), "");
        let keys: Vec<Box<str>> = self
            .icons
            .keys()
            .filter(|key| key.starts_with(&prefix))
            .cloned()
            .collect();
        for key in &keys {
            self.take(key);
        }
        for lists in self.sent.values_mut() {
            for list in lists {
                list.retain(|key| !key.starts_with(&prefix));
            }
        }
    }

    /// Appends `record` to the log, or hands the icons over as the whole log once due.
    fn write(&mut self, record: Arc<[u8]>) {
        self.log.append_shared(record);
        if self.log.due(COMPACT_FLOOR) {
            let records = self.records();
            self.log.replace(records, Vec::new());
        }
    }

    /// The profile's icons' records, least recently used first.
    fn records(&self) -> Vec<Arc<[u8]>> {
        self.order
            .values()
            .filter(|key| durable(key))
            .map(|key| Arc::clone(&self.icons[key].record))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::path::PathBuf;

    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lilo-favicons-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn icon(data_url: &str) -> Put<'_> {
        Put {
            data_url,
            color: "#112233",
            icon_url: "",
            checked: 1,
        }
    }

    fn sized(index: usize, length: usize) -> String {
        format!("data:image/png;base64,{index:0>length$}")
    }

    fn data_url(icon: &Icon) -> String {
        let mut out = Vec::new();
        icon.write_data_url(&mut out);
        String::from_utf8(out).unwrap().trim_matches('"').to_owned()
    }

    fn keys(favicons: &Favicons) -> Vec<&str> {
        favicons.order.values().map(|key| &**key).collect()
    }

    #[test]
    fn the_least_recently_used_go_past_the_cap_and_a_reopen_keeps_the_order() {
        let dir = temp_dir("lru");
        let mut favicons = Favicons::open(&dir).unwrap();
        favicons
            .put("a.example", &icon("data:image/png;base64,QQ"))
            .unwrap();
        drop(favicons);
        assert!(
            Favicons::open(&dir).unwrap().get("a.example").is_some(),
            "an appended put survives a reopen"
        );

        let mut favicons = Favicons::open(&dir).unwrap();
        let count = MAX_BYTES / 21_000 + 5;
        for index in 0..count {
            favicons
                .put(&format!("{index}.example"), &icon(&sized(index, 28_000)))
                .unwrap();
            if index == 1 {
                assert!(favicons.get("a.example").is_some());
            }
        }
        assert!(favicons.bytes <= MAX_BYTES);
        assert!(favicons.get("0.example").is_none(), "the oldest went first");
        assert!(favicons.get("a.example").is_none(), "a use only delays it");
        assert!(
            favicons.log.compacted() > COMPACT_FLOOR,
            "the log compacted along the way"
        );
        let last = format!("{}.example", count - 1);
        let before: Vec<String> = keys(&favicons)
            .iter()
            .map(|key| (*key).to_owned())
            .collect();
        let held = favicons.bytes;
        drop(favicons);

        let mut log = OpenOptions::new()
            .append(true)
            .open(dir.join("favicons.log"))
            .unwrap();
        log.write_all(&[PUT, 9, 0]).unwrap();
        let mut favicons = Favicons::open(&dir).unwrap();
        assert_eq!(favicons.bytes, held);
        assert_eq!(keys(&favicons), before, "the replay keeps the order");
        assert!(favicons.get(&last).is_some());
        favicons.remove(&last).unwrap();
        favicons
            .put("after.example", &icon("data:image/png;base64,QQ"))
            .unwrap();
        drop(favicons);
        let mut favicons = Favicons::open(&dir).unwrap();
        assert!(favicons.get(&last).is_none(), "a removal survives a reopen");
        assert!(
            favicons.get("after.example").is_some(),
            "a write after a torn record survives a reopen"
        );
        drop(favicons);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_compaction_keeps_the_order_of_use() {
        let dir = temp_dir("order");
        let mut favicons = Favicons::open(&dir).unwrap();
        for site in ["a.example", "b.example"] {
            favicons
                .put(site, &icon("data:image/png;base64,QQ"))
                .unwrap();
        }
        favicons.get("a.example");
        let mut index = 0;
        while favicons.log.compacted() == 0 {
            favicons
                .put(&format!("{index}.example"), &icon(&sized(index, 28_000)))
                .unwrap();
            index += 1;
        }
        drop(favicons);
        let favicons = Favicons::open(&dir).unwrap();
        assert_eq!(keys(&favicons)[..2], ["b.example", "a.example"]);
        drop(favicons);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_same_icon_again_writes_nothing_and_private_icons_never_reach_the_disk() {
        let dir = temp_dir("same");
        let mut favicons = Favicons::open(&dir).unwrap();
        let private = key(Some("space"), "a.example");
        assert!(
            favicons
                .put(&private, &icon("data:image/png;base64,QQ"))
                .unwrap()
        );
        assert!(
            !dir.join("favicons.log").exists(),
            "a private icon writes nothing"
        );
        assert!(
            favicons.get("a.example").is_none(),
            "nor does the profile see it"
        );

        assert!(
            favicons
                .put("a.example", &icon("data:image/png;base64,QQ"))
                .unwrap()
        );
        let written = favicons.log.writes();
        let again = Put {
            checked: 2,
            ..icon("data:image/png;base64,QQ")
        };
        assert!(!favicons.put("a.example", &again).unwrap());
        assert_eq!(favicons.log.writes(), written);
        assert_eq!(favicons.get("a.example").unwrap().checked(), 2);
        assert!(
            favicons
                .put("a.example", &icon("data:image/png;base64,Qg"))
                .unwrap()
        );
        assert!(favicons.log.writes() > written);
        assert!(
            favicons
                .put("b.example", &icon("data:text/html,x"))
                .is_err()
        );
        assert!(
            favicons
                .put("b.example", &icon("data:image/png;base64,Q"))
                .is_err()
        );
        favicons
            .put(
                &key(Some("space"), "b.example"),
                &icon("data:image/svg+xml;base64,PHN2Zy8+"),
            )
            .unwrap();
        assert_eq!(
            data_url(favicons.get(&key(Some("space"), "b.example")).unwrap()),
            "data:image/svg+xml;base64,PHN2Zy8+"
        );
        favicons.drop_partition("space");
        assert!(
            favicons.get(&private).is_none(),
            "a closed private space frees its icons"
        );
        assert_eq!(keys(&favicons), ["a.example"]);
        let records = favicons.records();
        favicons.log.replace(records, Vec::new());
        drop(favicons);
        let mut favicons = Favicons::open(&dir).unwrap();
        assert!(favicons.get(&private).is_none());
        assert_eq!(
            data_url(favicons.get("a.example").unwrap()),
            "data:image/png;base64,Qg==",
            "kept as bytes, encoded padded"
        );
        drop(favicons);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_window_gets_each_icon_once_per_list_until_it_changes_or_the_window_forgets() {
        let dir = temp_dir("join");
        let mut favicons = Favicons::open(&dir).unwrap();
        favicons
            .put("a.example", &icon("data:image/png;base64,QQ"))
            .unwrap();
        favicons
            .put("b.example", &icon("data:image/png;base64,Qg"))
            .unwrap();
        let join = |favicons: &mut Favicons, window, list, sites: &[&str]| {
            let mut out = Vec::new();
            favicons.join(&mut out, window, list, None, sites.iter().copied());
            String::from_utf8(out).unwrap()
        };
        let sites = ["a.example", "none.example", "a.example", "b.example"];
        assert_eq!(
            join(&mut favicons, Some(1), List::HistoryPage, &sites),
            r#"{"a.example":"data:image/png;base64,QQ==","b.example":"data:image/png;base64,Qg=="}"#
        );
        assert_eq!(
            join(&mut favicons, Some(1), List::HistoryPage, &sites),
            "{}"
        );
        assert_eq!(
            join(&mut favicons, Some(1), List::HistoryResults, &["b.example"]),
            r#"{"b.example":"data:image/png;base64,Qg=="}"#
        );
        assert_eq!(
            join(&mut favicons, Some(2), List::HistoryPage, &["b.example"]),
            r#"{"b.example":"data:image/png;base64,Qg=="}"#
        );
        favicons
            .put("a.example", &icon("data:image/png;base64,Qw"))
            .unwrap();
        assert_eq!(
            join(&mut favicons, Some(1), List::HistoryPage, &sites),
            r#"{"a.example":"data:image/png;base64,Qw=="}"#
        );
        favicons.forget(1);
        assert_eq!(
            join(&mut favicons, Some(1), List::HistoryPage, &["b.example"]),
            r#"{"b.example":"data:image/png;base64,Qg=="}"#
        );
        assert_eq!(
            join(&mut favicons, None, List::HistoryPage, &["b.example"]),
            r#"{"b.example":"data:image/png;base64,Qg=="}"#
        );
        drop(favicons);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_import_adds_only_missing_icons_as_the_oldest_and_is_durable() {
        let dir = temp_dir("import");
        let mut favicons = Favicons::open(&dir).unwrap();
        favicons
            .put("kept.example", &icon("data:image/png;base64,QQ"))
            .unwrap();
        let imported = |site: &str, data_url| (site.to_owned(), icon(data_url));
        favicons
            .import([
                imported("kept.example", "data:image/png;base64,Qg"),
                imported("newer.example", "data:image/png;base64,Qw"),
                imported("older.example", "data:image/png;base64,RA"),
                imported("page.example", "data:text/html,x"),
            ])
            .unwrap();
        assert_eq!(
            keys(&favicons),
            ["older.example", "newer.example", "kept.example"]
        );
        let writes = favicons.log.writes();
        favicons
            .import([imported("newer.example", "data:image/png;base64,Qw")])
            .unwrap();
        assert_eq!(
            favicons.log.writes(),
            writes,
            "an import adding nothing writes nothing"
        );
        drop(favicons);
        let mut favicons = Favicons::open(&dir).unwrap();
        assert_eq!(
            keys(&favicons),
            ["older.example", "newer.example", "kept.example"]
        );
        assert_eq!(
            data_url(favicons.get("kept.example").unwrap()),
            "data:image/png;base64,QQ=="
        );

        let full: Vec<_> = (0..MAX_BYTES / 21_000 + 10)
            .map(|index| (format!("{index}.example"), sized(index, 28_000)))
            .collect();
        favicons
            .import(full.iter().map(|(site, url)| (site.clone(), icon(url))))
            .unwrap();
        assert!(favicons.bytes <= MAX_BYTES);
        assert!(
            favicons.get("kept.example").is_some(),
            "an import never evicts"
        );
        assert!(
            favicons.get("0.example").is_some(),
            "the newest imported go in first"
        );
        assert!(favicons.get(&full.last().unwrap().0).is_none());
        drop(favicons);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
