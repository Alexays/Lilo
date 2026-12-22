//! Another browser's bookmarks, open tabs, history, cookies and icons, read from its files into the JSON the app imports.
//! A reader takes `{"dir", "kinds", "limit"}` and replies `{"bookmarksBar", "otherBookmarks", "favorites", "spaces",
//! "openTabs", "pinnedTabs", "history", "cookies", "errors"}`, each present only when read: a bookmark is `{"title",
//! "url"}` or a folder `{"title", "children"}`, a visit `{"url", "title", "visitCount", "lastVisitedAt"}`, a cookie
//! `{"domain", "name", "value", "path", "expires", "created", "secure", "httpOnly", "sameSite"}`, times in seconds since 1970. A
//! kind that fails is in `errors` as `[cause, message]`, the cause `locked`, `access` or `other`, and never stops the
//! others.

pub mod arc;
pub mod chromium;
pub mod firefox;
pub mod safari;
pub mod scan;
pub mod session;
pub mod webkit;

use std::collections::HashSet;
use std::io;
use std::path::Path;

use stitch_sdk::json::{self, Value};

use crate::sqlite::Db;

/// Seconds from 1601, Chromium's epoch, to 1970.
const CHROMIUM_EPOCH: f64 = 11_644_473_600.0;
/// Icons a reader takes at most: about half of what lilo-core keeps.
const MAX_FAVICONS: usize = 500;
/// Folder nesting a reader follows: a deeper or cyclic tree is cut there.
const MAX_DEPTH: usize = 32;

/// A bookmark, or a folder when `url` is None.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bookmark {
    pub title: String,
    pub url: Option<String>,
    pub children: Vec<Self>,
    /// A folder's `#rrggbb`.
    pub color: Option<String>,
    /// Set on a split view, whose children are its panes: the `vertical` of its layout.
    pub split: Option<bool>,
}

impl Bookmark {
    fn page(title: &str, url: &str) -> Self {
        Self {
            title: title.to_owned(),
            url: Some(url.to_owned()),
            ..Self::default()
        }
    }

    fn folder(title: &str, children: Vec<Self>) -> Self {
        Self {
            title: title.to_owned(),
            children,
            ..Self::default()
        }
    }
}

/// An Arc or Zen space, a Firefox workspace.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Space {
    pub name: String,
    pub icon: Option<String>,
    /// `#rrggbb`.
    pub color: Option<String>,
    pub pinned: Vec<Bookmark>,
    pub unpinned: Vec<Bookmark>,
}

/// A cookie; `encrypted` holds a Chromium value the app decrypts with the browser's key.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cookie {
    pub domain: String,
    pub name: String,
    pub value: String,
    pub encrypted: Option<Vec<u8>>,
    pub path: String,
    /// Seconds since 1970; None for a session cookie.
    pub expires: Option<f64>,
    /// Seconds since 1970; None when the store keeps none.
    pub created: Option<f64>,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: Option<&'static str>,
    /// The site a cookie of an embedded page is kept apart under.
    pub partition: Option<String>,
}

/// Chromium's and Firefox's `samesite` column.
const fn same_site(value: i64) -> Option<&'static str> {
    match value {
        0 => Some("none"),
        1 => Some("lax"),
        2 => Some("strict"),
        _ => None,
    }
}

/// What the app asked a reader for.
#[derive(Debug)]
pub struct Request<'a> {
    pub dir: &'a Path,
    kinds: Vec<&'a str>,
    /// The most visits read.
    pub limit: i64,
}

impl<'a> Request<'a> {
    pub fn new(payload: &'a Value<'_>) -> Self {
        Self {
            dir: Path::new(
                payload
                    .get("dir")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            ),
            kinds: payload
                .get("kinds")
                .and_then(Value::as_array)
                .unwrap_or_default()
                .iter()
                .filter_map(Value::as_str)
                .collect(),
            limit: payload
                .get("limit")
                .and_then(Value::as_i64)
                .unwrap_or(50_000),
        }
    }

    pub fn wants(&self, kind: &str) -> bool {
        self.kinds.contains(&kind)
    }
}

/// A reader's reply, written as it goes.
#[derive(Debug)]
pub struct Reply {
    out: Vec<u8>,
    errors: Vec<(&'static str, io::Error)>,
}

impl Default for Reply {
    fn default() -> Self {
        Self {
            out: vec![b'{'],
            errors: Vec::new(),
        }
    }
}

impl Reply {
    fn key(&mut self, name: &str) {
        if self.out.len() > 1 {
            self.out.push(b',');
        }
        json::string(&mut self.out, name);
        self.out.push(b':');
    }

    /// Runs one kind's read: its value, or its error.
    pub fn attempt<T>(
        &mut self,
        kind: &'static str,
        read: impl FnOnce() -> io::Result<T>,
        write: impl FnOnce(&mut Self, T),
    ) {
        match read() {
            Ok(value) => write(self, value),
            Err(error) => self.errors.push((kind, error)),
        }
    }

    pub fn fail(&mut self, kind: &'static str, error: io::Error) {
        self.errors.push((kind, error));
    }

    pub fn bookmarks(&mut self, name: &str, items: &[Bookmark]) {
        self.key(name);
        bookmarks(&mut self.out, items);
    }

    pub fn spaces(&mut self, spaces: &[Space]) {
        self.key("spaces");
        self.out.push(b'[');
        for (at, space) in spaces.iter().enumerate() {
            if at > 0 {
                self.out.push(b',');
            }
            self.out.extend_from_slice(b"{\"name\":");
            json::string(&mut self.out, &space.name);
            for (key, value) in [("icon", &space.icon), ("color", &space.color)] {
                if let Some(value) = value {
                    self.out.push(b',');
                    json::string(&mut self.out, key);
                    self.out.push(b':');
                    json::string(&mut self.out, value);
                }
            }
            self.out.extend_from_slice(b",\"pinned\":");
            bookmarks(&mut self.out, &space.pinned);
            self.out.extend_from_slice(b",\"unpinned\":");
            bookmarks(&mut self.out, &space.unpinned);
            self.out.push(b'}');
        }
        self.out.push(b']');
    }

    /// Visits, each `(url, title, visit count, seconds since 1970)`.
    pub fn history(&mut self, visits: &[(String, String, i64, f64)]) {
        self.key("history");
        self.out.push(b'[');
        for (at, (url, title, count, time)) in visits.iter().enumerate() {
            if at > 0 {
                self.out.push(b',');
            }
            self.out.extend_from_slice(b"{\"url\":");
            json::string(&mut self.out, url);
            self.out.extend_from_slice(b",\"title\":");
            json::string(&mut self.out, title);
            self.out.extend_from_slice(b",\"visitCount\":");
            json::number(&mut self.out, *count as f64);
            self.out.extend_from_slice(b",\"lastVisitedAt\":");
            json::number(&mut self.out, *time);
            self.out.push(b'}');
        }
        self.out.push(b']');
    }

    pub fn cookies(&mut self, cookies: &[Cookie]) {
        self.key("cookies");
        self.out.push(b'[');
        for (at, cookie) in cookies.iter().enumerate() {
            let out = &mut self.out;
            if at > 0 {
                out.push(b',');
            }
            out.extend_from_slice(b"{\"domain\":");
            json::string(out, &cookie.domain);
            out.extend_from_slice(b",\"name\":");
            json::string(out, &cookie.name);
            if let Some(encrypted) = &cookie.encrypted {
                out.extend_from_slice(b",\"encrypted\":\"");
                base64(out, encrypted);
                out.push(b'"');
            } else {
                out.extend_from_slice(b",\"value\":");
                json::string(out, &cookie.value);
            }
            out.extend_from_slice(b",\"path\":");
            json::string(out, &cookie.path);
            if let Some(expires) = cookie.expires {
                out.extend_from_slice(b",\"expires\":");
                json::number(out, expires);
            }
            if let Some(created) = cookie.created {
                out.extend_from_slice(b",\"created\":");
                json::number(out, created);
            }
            out.extend_from_slice(if cookie.secure {
                b",\"secure\":true"
            } else {
                b",\"secure\":false"
            });
            out.extend_from_slice(if cookie.http_only {
                b",\"httpOnly\":true"
            } else {
                b",\"httpOnly\":false"
            });
            if let Some(same_site) = cookie.same_site {
                out.extend_from_slice(b",\"sameSite\":");
                json::string(out, same_site);
            }
            if let Some(partition) = &cookie.partition {
                out.extend_from_slice(b",\"partition\":");
                json::string(out, partition);
            }
            out.push(b'}');
        }
        self.out.push(b']');
    }

    /// Any value, written by `write`.
    pub fn raw(&mut self, name: &str, write: impl FnOnce(&mut Vec<u8>)) {
        self.key(name);
        write(&mut self.out);
    }

    pub fn finish(mut self) -> Vec<u8> {
        if !self.errors.is_empty() {
            self.key("errors");
            self.out.push(b'{');
            for (at, (kind, error)) in self.errors.iter().enumerate() {
                if at > 0 {
                    self.out.push(b',');
                }
                json::string(&mut self.out, kind);
                self.out.extend_from_slice(b":[");
                json::string(&mut self.out, cause(error));
                self.out.push(b',');
                json::string(&mut self.out, &error.to_string());
                self.out.push(b']');
            }
            self.out.push(b'}');
        }
        self.out.push(b'}');
        self.out
    }
}

/// What the import summary shows of a failure.
pub fn cause(error: &io::Error) -> &'static str {
    match error.kind() {
        io::ErrorKind::ResourceBusy => "locked",
        io::ErrorKind::PermissionDenied => "access",
        _ => "other",
    }
}

fn bookmarks(out: &mut Vec<u8>, items: &[Bookmark]) {
    out.push(b'[');
    for (at, item) in items.iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        out.extend_from_slice(b"{\"title\":");
        json::string(out, &item.title);
        if let Some(url) = &item.url {
            out.extend_from_slice(b",\"url\":");
            json::string(out, url);
        } else {
            out.extend_from_slice(b",\"children\":");
            bookmarks(out, &item.children);
            if let Some(color) = &item.color {
                out.extend_from_slice(b",\"color\":");
                json::string(out, color);
            }
            if let Some(vertical) = item.split {
                out.extend_from_slice(if vertical {
                    b",\"split\":true"
                } else {
                    b",\"split\":false"
                });
            }
        }
        out.push(b'}');
    }
    out.push(b']');
}

pub fn malformed(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("malformed {what}"))
}

/// Standard base64, padded.
pub fn base64(out: &mut Vec<u8>, bytes: &[u8]) {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    for chunk in bytes.chunks(3) {
        let value = chunk.iter().enumerate().fold(0u32, |value, (at, &byte)| {
            value | u32::from(byte) << (16 - 8 * at)
        });
        for at in 0..4 {
            out.push(if at <= chunk.len() {
                ALPHABET[(value >> (18 - 6 * at)) as usize & 63]
            } else {
                b'='
            });
        }
    }
}

/// The bytes `text` is the base64 of.
pub fn unbase64(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=');
    let mut out = Vec::with_capacity(text.len() / 4 * 3 + 2);
    for group in text.as_bytes().chunks(4) {
        let mut bits = 0;
        for byte in group {
            let value = match byte {
                b'A'..=b'Z' => byte - b'A',
                b'a'..=b'z' => byte - b'a' + 26,
                b'0'..=b'9' => byte - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return None,
            };
            bits = bits << 6 | u32::from(value);
        }
        bits <<= 6 * (4 - group.len());
        if group.len() == 1 {
            return None;
        }
        out.extend_from_slice(&bits.to_be_bytes()[1..group.len()]);
    }
    Some(out)
}

/// The lowercased host of an absolute URL, without user or port.
pub fn host(url: &str) -> Option<String> {
    let rest = &url[url.find("://")? + 3..];
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let authority = &authority[authority.rfind('@').map_or(0, |at| at + 1)..];
    let host = if authority.starts_with('[') {
        &authority[..=authority.find(']')?]
    } else {
        &authority[..authority.find(':').unwrap_or(authority.len())]
    };
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// The icons of `hosts`' pages, from `rows`' `(page URL, image)`, each host's first one: `[{"host", "dataURL"}]`.
fn favicons(
    db: &Db,
    sql: &str,
    hosts: &HashSet<String, impl std::hash::BuildHasher>,
    mime: impl Fn(&[u8]) -> Option<&'static str>,
    out: &mut Vec<u8>,
) -> io::Result<()> {
    let mut seen = HashSet::new();
    out.push(b'[');
    db.rows(sql, |row| {
        if seen.len() >= MAX_FAVICONS {
            return;
        }
        let Some(host) = row.text(0).and_then(host) else {
            return;
        };
        let Some(image) = row.blob(1) else { return };
        let Some(mime) = mime(image) else { return };
        if !hosts.contains(&host) || !seen.insert(host.clone()) {
            return;
        }
        if seen.len() > 1 {
            out.push(b',');
        }
        out.extend_from_slice(b"{\"host\":");
        json::string(out, &host);
        out.extend_from_slice(b",\"dataURL\":\"data:");
        out.extend_from_slice(mime.as_bytes());
        out.extend_from_slice(b";base64,");
        base64(out, image);
        out.extend_from_slice(b"\"}");
    })?;
    out.push(b']');
    Ok(())
}

/// The hosts of a favicons request, `{"dir", "hosts"}`.
fn hosts(payload: &Value<'_>) -> HashSet<String> {
    payload
        .get("hosts")
        .and_then(Value::as_array)
        .unwrap_or_default()
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_ascii_lowercase)
        .collect()
}

/// Runs a reader: `arc` (a profile's part of the sidebar in `dir`, as `{"profile", "profiles"}` say), `chromium`,
/// `firefox` or `safari`, or `chromium.favicons` or `firefox.favicons`.
pub fn run(action: &str, payload: &Value<'_>, out: &mut Vec<u8>) -> io::Result<()> {
    match action {
        "arc" => out.extend_from_slice(&arc::read(payload)),
        "chromium" => out.extend_from_slice(&chromium::read(&Request::new(payload))),
        "firefox" => out.extend_from_slice(&firefox::read(&Request::new(payload))),
        "safari" => out.extend_from_slice(&safari::read(
            &Request::new(payload),
            Path::new(
                payload
                    .get("cookies")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            ),
        )),
        "chromium.favicons" => chromium::favicons(&Request::new(payload), &hosts(payload), out)?,
        "firefox.favicons" => firefox::favicons(&Request::new(payload), &hosts(payload), out)?,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("unknown action {action}"),
            ));
        }
    }
    Ok(())
}

/// Copies the database at `path`, with its WAL and shared memory files so rows a running browser has not checkpointed
/// are read, into a folder of its own, and runs `read` on the copy, which is then deleted. Reading the browser's own
/// file would wait on its locks, and closing it could checkpoint it.
pub fn with_copy<T>(path: &Path, read: impl FnOnce(&Db) -> io::Result<T>) -> io::Result<T> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COPIES: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "LiloImport-{}-{}",
        std::process::id(),
        COPIES.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir)?;
    let result = (|| {
        let copy = dir.join(path.file_name().unwrap_or_default());
        std::fs::copy(path, &copy)?;
        for suffix in ["-wal", "-shm"] {
            let (mut from, mut to) = (path.as_os_str().to_owned(), copy.as_os_str().to_owned());
            from.push(suffix);
            to.push(suffix);
            match std::fs::copy(&from, &to) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                copied => {
                    copied?;
                }
            }
        }
        read(&Db::open(&copy, false)?)
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A temporary folder, removed on drop.
    #[derive(Debug)]
    pub struct Folder(pub std::path::PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("lilo-import-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        /// Creates the database `name` with `sql`.
        pub fn db(&self, name: &str, sql: &str) {
            let path = self.0.join(name);
            let _ = std::fs::remove_file(&path);
            Db::open(&path, true).unwrap().exec(sql).unwrap();
        }

        pub fn read(&self, read: impl FnOnce(&Value<'_>) -> Vec<u8>, kinds: &str) -> String {
            let payload = format!(
                r#"{{"dir":{},"kinds":[{kinds}]}}"#,
                String::from_utf8({
                    let mut out = Vec::new();
                    json::string(&mut out, self.0.to_str().unwrap());
                    out
                })
                .unwrap()
            );
            let payload = json::parse(&payload).unwrap();
            String::from_utf8(read(&payload)).unwrap()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Runs `parse` over each seed of the fuzz target `target`, then over random bytes and seeds with random bytes
    /// flipped: none may panic. A tiny xorshift keeps each run the same.
    pub fn fuzz(target: &str, parse: impl Fn(&[u8])) {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fuzz/corpus")
            .join(target);
        let seeds: Vec<Vec<u8>> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
            .collect();
        assert!(!seeds.is_empty(), "no seed in {}", dir.display());
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for seed in &seeds {
            parse(seed);
        }
        for round in 0..2000 {
            #[expect(clippy::cast_possible_truncation, reason = "random bytes")]
            let bytes: Vec<u8> = if round % 2 == 0 {
                (0..next() % 512).map(|_| next() as u8).collect()
            } else {
                let mut bytes = seeds[round / 2 % seeds.len()].clone();
                for _ in 0..=next() % 8 {
                    if !bytes.is_empty() {
                        let at = (next() % bytes.len() as u64) as usize;
                        bytes[at] = next() as u8;
                    }
                }
                bytes.truncate((next() % (bytes.len() as u64 + 1)) as usize);
                bytes
            };
            parse(&bytes);
        }
    }

    #[test]
    fn hosts_and_base64() {
        assert_eq!(
            host("https://User@Example.COM:8080/a?b").as_deref(),
            Some("example.com")
        );
        assert_eq!(host("http://[::1]:80/").as_deref(), Some("[::1]"));
        assert_eq!(host("about:blank"), None);
        let mut out = Vec::new();
        base64(&mut out, b"Man, ma");
        assert_eq!(out, b"TWFuLCBtYQ==");
    }
}
