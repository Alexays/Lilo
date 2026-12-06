//! Favicons: each site's icon at the size a Retina sidebar draws it (a PNG up to 64 px, or an SVG up to 16 KB), as its
//! raw bytes and type, with its dominant color. Kept by site within a data store: the profile's, or a private space's,
//! which never reaches the disk. Past `MAX_BYTES`, the least recently used go first. Replies carry `data:` URLs, encoded
//! as they are written.
//!
//! Served from memory. Each change to the profile's icons appends a record to `favicons.log`, unsynced like a WAL commit
//! under synchronous=NORMAL; once the log outgrows twice its last compaction it is rewritten, synced, least recently used
//! first, so a replay puts them back in that order. A store never changed writes nothing.
//!
//! Record, little endian: kind (u8). `PUT`: checked (i64), then the lengths of the site, color, icon url, type and
//! bytes (u32 each), then their bytes. `REMOVE`: site length (u32), site.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

use stitch_sdk::{json, sync};

/// 4 MiB, about 1300 icons of 3 KB: a 64 px PNG takes 1.5 to 4.5 KB.
pub const MAX_BYTES: usize = 4 << 20;
/// A 64 px PNG or a 16 KB SVG, with room to spare.
const MAX_ICON: usize = 24 * 1024;
/// A compaction streams through this much memory, whatever the store holds.
const COMPACT_BUFFER: usize = 64 * 1024;
/// A log under this many bytes never compacts: a few dozen icons cost less appended than rewritten.
const COMPACT_FLOOR: u64 = 256 * 1024;
const PUT: u8 = 1;
const REMOVE: u8 = 2;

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
    /// `image/png` or `image/svg+xml`, say.
    mime: Box<str>,
    data: Box<[u8]>,
    /// `#RRGGBB`, or empty when the icon has none.
    pub color: Box<str>,
    /// Where it was loaded from, or empty.
    pub icon_url: Box<str>,
    /// When it was last fetched, in ms.
    pub checked: i64,
    used: i64,
}

impl Icon {
    fn bytes(&self, key: &str) -> usize {
        key.len() + self.mime.len() + self.data.len() + self.color.len() + self.icon_url.len()
    }

    /// Writes the icon as a JSON string holding its `data:` URL.
    pub fn write_data_url(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(b"\"data:");
        out.extend_from_slice(self.mime.as_bytes());
        out.extend_from_slice(b";base64,");
        base64(out, &self.data);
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

/// The type and bytes of a base64 `data:image/...` URL, padded or not.
fn decode(data_url: &str) -> Option<(&str, Vec<u8>)> {
    let (mime, text) = data_url.strip_prefix("data:")?.split_once(";base64,")?;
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
    let mut data = Vec::with_capacity(text.len() * 3 / 4);
    for chunk in text.chunks(4) {
        let mut quad = 0u32;
        for (at, &char) in chunk.iter().enumerate() {
            let value = BASE64_VALUES[char as usize];
            if value == 64 {
                return None;
            }
            quad |= u32::from(value) << (18 - 6 * at);
        }
        data.extend_from_slice(&quad.to_be_bytes()[1..chunk.len()]);
    }
    Some((mime, data))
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

fn put_record(out: &mut impl Write, key: &str, icon: &Icon) -> io::Result<()> {
    let fields: [&[u8]; 5] = [
        key.as_bytes(),
        icon.color.as_bytes(),
        icon.icon_url.as_bytes(),
        icon.mime.as_bytes(),
        &icon.data,
    ];
    out.write_all(&[PUT])?;
    out.write_all(&icon.checked.to_le_bytes())?;
    for field in fields {
        out.write_all(&u32::try_from(field.len()).unwrap_or(u32::MAX).to_le_bytes())?;
    }
    for field in fields {
        out.write_all(field)?;
    }
    Ok(())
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
    path: PathBuf,
    /// Opened by the first write: until then the file may not exist.
    log: Option<File>,
    log_len: u64,
    /// The log ends in part of a record, a crash's or a failed write's: the next write cuts it off first.
    torn: bool,
    compacted_len: u64,
}

impl Favicons {
    /// Opens the icons kept in `dir`.
    pub fn open(dir: &Path) -> io::Result<Self> {
        let mut favicons = Self {
            icons: HashMap::new(),
            order: BTreeMap::new(),
            newest: 0,
            oldest: 0,
            bytes: 0,
            sent: HashMap::new(),
            path: dir.join("favicons.log"),
            log: None,
            log_len: 0,
            torn: false,
            compacted_len: 0,
        };
        match std::fs::read(&favicons.path) {
            Ok(bytes) => {
                let valid = favicons.replay(&bytes);
                favicons.torn = valid < bytes.len();
                favicons.log_len = valid as u64;
                favicons.compacted_len = valid as u64;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        Ok(favicons)
    }

    /// Applies the records of `bytes`, and how many bytes they took: the rest is a torn record.
    fn replay(&mut self, bytes: &[u8]) -> usize {
        let mut at = 0;
        loop {
            let rest = &bytes[at..];
            let u32_at = |offset: usize| {
                Some(u32::from_le_bytes(rest.get(offset..offset + 4)?.try_into().ok()?) as usize)
            };
            let field = |start: usize, length: usize| rest.get(start..start + length);
            let text = |start: usize, length: usize| {
                std::str::from_utf8(field(start, length)?)
                    .ok()
                    .map(Box::from)
            };
            let taken = match rest.first() {
                Some(&REMOVE) => (|| {
                    let length = u32_at(1)?;
                    let key = text(5, length)?;
                    self.take(&key);
                    Some(5 + length)
                })(),
                Some(&PUT) => (|| {
                    let checked = i64::from_le_bytes(rest.get(1..9)?.try_into().ok()?);
                    let lengths = [
                        u32_at(9)?,
                        u32_at(13)?,
                        u32_at(17)?,
                        u32_at(21)?,
                        u32_at(25)?,
                    ];
                    let mut starts = [0; 5];
                    let mut start = 29;
                    for (at, length) in lengths.iter().enumerate() {
                        starts[at] = start;
                        start += length;
                    }
                    let icon = Icon {
                        mime: text(starts[3], lengths[3])?,
                        data: field(starts[4], lengths[4])?.into(),
                        color: text(starts[1], lengths[1])?,
                        icon_url: text(starts[2], lengths[2])?,
                        checked,
                        used: 0,
                    };
                    self.insert(text(starts[0], lengths[0])?, icon);
                    Some(start)
                })(),
                _ => None,
            };
            let Some(taken) = taken else { return at };
            at += taken;
        }
    }

    /// Puts the icon in as the most recently used, then lets the least recently used go past the cap.
    fn insert(&mut self, key: Box<str>, mut icon: Icon) {
        self.take(&key);
        self.newest += 1;
        icon.used = self.newest;
        self.bytes += icon.bytes(&key);
        self.order.insert(icon.used, key.clone());
        self.icons.insert(key, icon);
        while self.bytes > MAX_BYTES
            && let Some((_, oldest)) = self.order.pop_first()
        {
            if let Some(icon) = self.icons.remove(&oldest) {
                self.bytes -= icon.bytes(&oldest);
            }
        }
    }

    fn take(&mut self, key: &str) -> Option<Icon> {
        let icon = self.icons.remove(key)?;
        self.order.remove(&icon.used);
        self.bytes -= icon.bytes(key);
        Some(icon)
    }

    /// The icon at `key`, which counts as a use.
    pub fn get(&mut self, key: &str) -> Option<&Icon> {
        let icon = self.icons.get_mut(key)?;
        if icon.used != self.newest {
            self.order.remove(&icon.used);
            self.newest += 1;
            icon.used = self.newest;
            self.order.insert(icon.used, key.into());
        }
        Some(icon)
    }

    /// Stores the icon at `key`, and whether it changed: the same bytes from the same place only count as a use and
    /// a fetch. A changed icon goes to every window again.
    pub fn put(&mut self, key: &str, put: &Put<'_>) -> io::Result<bool> {
        let Some((mime, data)) = decode(put.data_url) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a favicon data URL",
            ));
        };
        if let Some(icon) = self.icons.get_mut(key)
            && *icon.mime == *mime
            && *icon.data == *data
            && *icon.color == *put.color
            && *icon.icon_url == *put.icon_url
        {
            icon.checked = put.checked;
            self.get(key);
            return Ok(false);
        }
        let icon = Icon {
            mime: mime.into(),
            data: data.into(),
            color: put.color.into(),
            icon_url: put.icon_url.into(),
            checked: put.checked,
            used: 0,
        };
        for lists in self.sent.values_mut() {
            for list in lists {
                list.remove(key);
            }
        }
        if durable(key) {
            let mut record = Vec::with_capacity(32 + icon.bytes(key));
            put_record(&mut record, key, &icon)?;
            self.insert(key.into(), icon);
            self.write(&record)?;
        } else {
            self.insert(key.into(), icon);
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
        self.write(&record)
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
            let Some((mime, data)) = decode(put.data_url) else {
                continue;
            };
            let icon = Icon {
                mime: mime.into(),
                data: data.into(),
                color: put.color.into(),
                icon_url: put.icon_url.into(),
                checked: put.checked,
                used: self.oldest - 1,
            };
            let bytes = icon.bytes(&key);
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
        self.compact()?;
        sync(&File::open(
            self.path.parent().unwrap_or_else(|| Path::new(".")),
        )?)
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
            let key = key(partition, site);
            if let Some(window) = window
                && self
                    .sent
                    .get(&window)
                    .is_some_and(|lists| lists[list as usize].contains(key.as_str()))
            {
                continue;
            }
            let Some(icon) = self.get(&key) else { continue };
            if !first {
                out.push(b',');
            }
            first = false;
            json::string(out, site);
            out.push(b':');
            icon.write_data_url(out);
            if let Some(window) = window {
                self.sent.entry(window).or_default()[list as usize].insert(key.into());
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

    /// Appends `record` to the log, then compacts it once it outgrows twice its last compaction.
    fn write(&mut self, record: &[u8]) -> io::Result<()> {
        let log = match &mut self.log {
            Some(log) => log,
            None => self.log.insert(
                OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&self.path)?,
            ),
        };
        if self.torn {
            log.set_len(self.log_len)?;
        }
        // Until the write returns, the log may end in part of the record.
        self.torn = true;
        log.write_all(record)?;
        self.torn = false;
        self.log_len += record.len() as u64;
        if self.log_len > 2 * self.compacted_len.max(COMPACT_FLOOR) {
            self.compact()?;
        }
        Ok(())
    }

    /// Replaces the log with the profile's icons, least recently used first.
    fn compact(&mut self) -> io::Result<()> {
        let part = self.path.with_extension("log.part");
        let written = (|| -> io::Result<u64> {
            let mut writer = BufWriter::with_capacity(COMPACT_BUFFER, File::create(&part)?);
            for key in self.order.values().filter(|key| durable(key)) {
                put_record(&mut writer, key, &self.icons[key])?;
            }
            let file = writer
                .into_inner()
                .map_err(io::IntoInnerError::into_error)?;
            sync(&file)?;
            let length = file.metadata()?.len();
            drop(file);
            std::fs::rename(&part, &self.path)?;
            Ok(length)
        })();
        let length = written.inspect_err(|_| {
            let _ = std::fs::remove_file(&part);
        })?;
        self.log = Some(OpenOptions::new().append(true).open(&self.path)?);
        self.torn = false;
        self.log_len = length;
        self.compacted_len = length;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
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
        assert!(favicons.log_len < 2 * favicons.compacted_len.max(COMPACT_FLOOR) + 30_000);
        assert!(
            favicons.compacted_len > 0,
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
        let written = favicons.log_len;
        let again = Put {
            checked: 2,
            ..icon("data:image/png;base64,QQ")
        };
        assert!(!favicons.put("a.example", &again).unwrap());
        assert_eq!(favicons.log_len, written);
        assert_eq!(favicons.get("a.example").unwrap().checked, 2);
        assert!(
            favicons
                .put("a.example", &icon("data:image/png;base64,Qg"))
                .unwrap()
        );
        assert!(favicons.log_len > written);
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
        favicons.compact().unwrap();
        drop(favicons);
        let mut favicons = Favicons::open(&dir).unwrap();
        assert!(favicons.get(&private).is_none());
        assert_eq!(
            data_url(favicons.get("a.example").unwrap()),
            "data:image/png;base64,Qg==",
            "kept as bytes, encoded padded"
        );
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
        let compacted = favicons.compacted_len;
        favicons
            .import([imported("newer.example", "data:image/png;base64,Qw")])
            .unwrap();
        assert_eq!(
            favicons.compacted_len, compacted,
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
        std::fs::remove_dir_all(dir).unwrap();
    }
}
