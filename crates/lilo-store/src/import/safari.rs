//! Safari: `Bookmarks.plist` (its reading list left out), `LastSession.plist`, `History.db` and the cookies file,
//! `Cookies.binarycookies`, in its container.

use std::io;
use std::path::Path;

use super::{Bookmark, Cookie, Reply, Request, malformed, with_copy};
use crate::plist::{self, Plist, REFERENCE_DATE};

/// The bookmarks bar, then every other list's bookmarks, of `Bookmarks.plist`.
pub fn bookmarks(bytes: &[u8]) -> io::Result<(Vec<Bookmark>, Vec<Bookmark>)> {
    let root = plist::parse(bytes)?;
    if !matches!(root, Plist::Dict(_)) {
        return Err(malformed("Bookmarks.plist"));
    }
    let (mut bar, mut other) = (Vec::new(), Vec::new());
    for child in root
        .get("Children")
        .map(Plist::as_array)
        .unwrap_or_default()
    {
        match child.get("Title").and_then(Plist::as_str) {
            Some("BookmarksBar") => bar = items(child, 0),
            Some("com.apple.ReadingList") => {}
            _ => match item(child, 0) {
                Some(Bookmark {
                    url: None,
                    children,
                    ..
                }) => other.extend(children),
                Some(page) => other.push(page),
                None => {}
            },
        }
    }
    Ok((bar, other))
}

fn items(list: &Plist, depth: usize) -> Vec<Bookmark> {
    list.get("Children")
        .map(Plist::as_array)
        .unwrap_or_default()
        .iter()
        .filter_map(|node| item(node, depth))
        .collect()
}

fn item(node: &Plist, depth: usize) -> Option<Bookmark> {
    match node.get("WebBookmarkType").and_then(Plist::as_str)? {
        "WebBookmarkTypeLeaf" => {
            let url = node
                .get("URLString")
                .and_then(Plist::as_str)
                .filter(|url| url.starts_with("http"))?;
            let title = node
                .get("URIDictionary")
                .and_then(|uri| uri.get("title"))
                .and_then(Plist::as_str)
                .unwrap_or(url);
            Some(Bookmark::page(title, url))
        }
        "WebBookmarkTypeList" if depth < super::MAX_DEPTH => Some(Bookmark::folder(
            node.get("Title")
                .and_then(Plist::as_str)
                .unwrap_or_default(),
            items(node, depth + 1),
        )),
        _ => None,
    }
}

/// The open tabs of `LastSession.plist`.
pub fn tabs(bytes: &[u8]) -> io::Result<Vec<Bookmark>> {
    let session = plist::parse(bytes)?;
    Ok(session
        .get("SessionWindows")
        .map(Plist::as_array)
        .unwrap_or_default()
        .iter()
        .flat_map(|window| {
            window
                .get("TabStates")
                .map(Plist::as_array)
                .unwrap_or_default()
        })
        .filter_map(|tab| {
            let url = tab
                .get("TabURL")
                .and_then(Plist::as_str)
                .filter(|url| url.starts_with("http"))?;
            let title = tab
                .get("TabTitle")
                .and_then(Plist::as_str)
                .unwrap_or_default();
            Some(Bookmark::page(title, url))
        })
        .collect())
}

/// `cook`, the page count and sizes, big endian, then pages of little-endian cookie records, each starting with its
/// size, whose strings are at offsets from the record's start; dates are seconds since 2001. Every page lies in the
/// file, every record in its page after the one before, every string in its record: what the cookies hold grows linearly
/// with the file.
pub fn cookies(bytes: &[u8]) -> io::Result<Vec<Cookie>> {
    fn slice(bytes: &[u8], at: usize, length: usize) -> io::Result<&[u8]> {
        at.checked_add(length)
            .and_then(|end| bytes.get(at..end))
            .ok_or_else(|| malformed("Cookies.binarycookies"))
    }
    let bad = || malformed("Cookies.binarycookies");
    let add = |a: usize, b: usize| a.checked_add(b).ok_or_else(bad);
    let word = |bytes: &[u8], at: usize, big: bool| -> io::Result<usize> {
        let word: [u8; 4] = slice(bytes, at, 4)?.try_into().map_err(|_| bad())?;
        Ok(if big {
            u32::from_be_bytes(word)
        } else {
            u32::from_le_bytes(word)
        } as usize)
    };
    if !bytes.starts_with(b"cook") {
        return Err(bad());
    }
    let pages = word(bytes, 4, true)?;
    let mut start = add(8, pages.checked_mul(4).ok_or_else(bad)?)?;
    let mut cookies = Vec::new();
    for index in 0..pages {
        let size = word(bytes, 8 + index * 4, true)?;
        let page = slice(bytes, start, size)?;
        let mut free = 0;
        for record in 0..word(page, 4, false)? {
            let at = word(page, add(8, record * 4)?, false)?;
            if at < free {
                return Err(bad());
            }
            let record = slice(page, at, word(page, at, false)?)?;
            free = at + record.len();
            let flags = word(record, 8, false)?;
            let date = |at: usize| -> io::Result<f64> {
                Ok(f64::from_le_bytes(
                    slice(record, at, 8)?.try_into().map_err(|_| bad())?,
                ))
            };
            let (expiry, created) = (date(40)?, date(48)?);
            let field = |at: usize| -> io::Result<String> {
                let rest = record.get(word(record, at, false)?..).ok_or_else(bad)?;
                let end = rest.iter().position(|&byte| byte == 0).ok_or_else(bad)?;
                String::from_utf8(rest[..end].to_vec()).map_err(|_| bad())
            };
            let value = field(28)?;
            // A property list follows the strings, the value being the last.
            let rest = record.get(add(word(record, 28, false)?, value.len() + 1)?..);
            let more = rest.and_then(|rest| plist::parse(rest).ok());
            let partition = more.as_ref().and_then(|more| more.get("StoragePartition"));
            cookies.push(Cookie {
                domain: field(16)?,
                name: field(20)?,
                value,
                path: field(24)?,
                expires: (expiry != 0.0).then_some(expiry + REFERENCE_DATE),
                created: (created != 0.0).then_some(created + REFERENCE_DATE),
                secure: flags & 1 != 0,
                http_only: flags & 4 != 0,
                same_site: match flags & 0x18 {
                    0 => Some("none"),
                    0x08 => Some("lax"),
                    0x18 => Some("strict"),
                    _ => None,
                },
                // WebKit names a site by its domain alone, mostly. A cookie kept apart is Secure, and so its site.
                partition: partition.and_then(Plist::as_str).map(|site| {
                    let scheme = if site.contains("://") { "" } else { "https://" };
                    format!("{scheme}{site}")
                }),
                encrypted: None,
            });
        }
        start += size;
    }
    Ok(cookies)
}

/// `request.dir` is `~/Library/Safari`; `cookies` the cookies file.
pub fn read(request: &Request<'_>, cookies: &Path) -> Vec<u8> {
    let dir = request.dir;
    let mut reply = Reply::default();
    if request.wants("bookmarks") {
        reply.attempt(
            "bookmarks",
            || bookmarks(&std::fs::read(dir.join("Bookmarks.plist"))?),
            |reply, (bar, other)| {
                reply.bookmarks("bookmarksBar", &bar);
                reply.bookmarks("otherBookmarks", &other);
            },
        );
    }
    if request.wants("tabs") {
        reply.attempt(
            "tabs",
            || tabs(&std::fs::read(dir.join("LastSession.plist"))?),
            |reply, open| reply.bookmarks("openTabs", &open),
        );
    }
    if request.wants("history") {
        reply.attempt(
            "history",
            || {
                with_copy(&dir.join("History.db"), |db| {
                    let mut visits = Vec::new();
                    db.rows(
                        &format!(
                            "SELECT i.url, i.visit_count, MAX(v.visit_time) AS time,
                               (SELECT title FROM history_visits WHERE history_item = i.id ORDER BY visit_time DESC LIMIT 1)
                             FROM history_items i JOIN history_visits v ON v.history_item = i.id
                             GROUP BY i.id ORDER BY time DESC LIMIT {}",
                            request.limit
                        ),
                        |row| {
                            let Some(url) = row.text(0).filter(|url| url.starts_with("http")) else {
                                return;
                            };
                            visits.push((
                                url.to_owned(),
                                row.text(3).unwrap_or_default().to_owned(),
                                row.int(1).unwrap_or(1),
                                row.real(2).unwrap_or(0.0) + REFERENCE_DATE,
                            ));
                        },
                    )?;
                    Ok(visits)
                })
            },
            |reply, visits| reply.history(&visits),
        );
    }
    if request.wants("cookies") {
        reply.attempt(
            "cookies",
            || self::cookies(&std::fs::read(cookies)?),
            |reply, cookies| reply.cookies(&cookies),
        );
    }
    reply.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::tests::{Folder, fuzz};
    use crate::plist::tests::encode;

    fn dict(entries: &[(&str, Plist)]) -> Plist {
        Plist::Dict(
            entries
                .iter()
                .map(|(key, value)| ((*key).to_owned(), value.clone()))
                .collect(),
        )
    }

    fn text(value: &str) -> Plist {
        Plist::String(value.to_owned())
    }

    fn leaf(url: &str, title: Option<&str>) -> Plist {
        let mut entries = vec![
            ("WebBookmarkType", text("WebBookmarkTypeLeaf")),
            ("URLString", text(url)),
        ];
        if let Some(title) = title {
            entries.push(("URIDictionary", dict(&[("title", text(title))])));
        }
        dict(&entries)
    }

    fn list(title: &str, children: Vec<Plist>) -> Plist {
        dict(&[
            ("Title", text(title)),
            ("WebBookmarkType", text("WebBookmarkTypeList")),
            ("Children", Plist::Array(children)),
        ])
    }

    /// A one-page, one-cookie file in Safari's layout.
    pub fn binary_cookies(strings: [&str; 4], flags: u32, expiry: f64) -> Vec<u8> {
        let mut record = Vec::new();
        let mut offsets = Vec::new();
        let mut cursor = 56u32;
        for text in strings {
            offsets.push(cursor);
            cursor += u32::try_from(text.len()).unwrap() + 1;
        }
        for word in [
            cursor, 0, flags, 0, offsets[0], offsets[1], offsets[2], offsets[3], 0, 0,
        ] {
            record.extend_from_slice(&word.to_le_bytes());
        }
        record.extend_from_slice(&expiry.to_le_bytes());
        record.extend_from_slice(&expiry.to_le_bytes());
        for text in strings {
            record.extend_from_slice(text.as_bytes());
            record.push(0);
        }
        let mut page = vec![0, 0, 1, 0];
        for word in [1u32, 16, 0] {
            page.extend_from_slice(&word.to_le_bytes());
        }
        page.extend_from_slice(&record);
        let mut file = b"cook".to_vec();
        file.extend_from_slice(&1u32.to_be_bytes());
        file.extend_from_slice(&u32::try_from(page.len()).unwrap().to_be_bytes());
        file.extend_from_slice(&page);
        file
    }

    #[test]
    fn reads_the_bar_and_menu_and_skips_the_reading_list() {
        let root = dict(&[(
            "Children",
            Plist::Array(vec![
                list(
                    "BookmarksBar",
                    vec![leaf("https://news.example/", Some("News"))],
                ),
                list(
                    "BookmarksMenu",
                    vec![
                        leaf("https://menu.example/", Some("Menu")),
                        leaf("ftp://x/", None),
                    ],
                ),
                list(
                    "com.apple.ReadingList",
                    vec![leaf("https://later.example/", None)],
                ),
            ]),
        )]);
        assert_eq!(
            bookmarks(&encode(&root)).unwrap(),
            (
                vec![Bookmark::page("News", "https://news.example/")],
                vec![Bookmark::page("Menu", "https://menu.example/")]
            )
        );
        let session = dict(&[(
            "SessionWindows",
            Plist::Array(vec![dict(&[(
                "TabStates",
                Plist::Array(vec![
                    dict(&[
                        ("TabURL", text("https://open.example/")),
                        ("TabTitle", text("Open")),
                    ]),
                    dict(&[("TabURL", text("about:blank"))]),
                ]),
            )])]),
        )]);
        assert_eq!(
            tabs(&encode(&session)).unwrap(),
            [Bookmark::page("Open", "https://open.example/")]
        );
    }

    #[test]
    fn reads_cookies_and_history_and_rejects_a_cut_cookie_file() {
        let folder = Folder::new("safari");
        let file = folder.0.join("Cookies.binarycookies");
        std::fs::write(
            &file,
            binary_cookies([".example.com", "sid", "/", "v"], 5, 800_000_000.0),
        )
        .unwrap();
        folder.db(
            "History.db",
            "CREATE TABLE history_items (id INTEGER PRIMARY KEY, url TEXT, visit_count INTEGER);
             CREATE TABLE history_visits (id INTEGER PRIMARY KEY, history_item INTEGER, visit_time REAL, title TEXT);
             INSERT INTO history_items VALUES (1, 'https://a.example/', 2), (2, 'file:///x', 1);
             INSERT INTO history_visits VALUES (1, 1, 100.0, 'Old'), (2, 1, 200.0, 'New'), (3, 2, 300.0, 'X');",
        );
        let reply = folder.read(
            |payload| read(&Request::new(payload), &file),
            r#""history","cookies""#,
        );
        assert_eq!(
            reply,
            concat!(
                r#"{"history":[{"url":"https://a.example/","title":"New","visitCount":2,"lastVisitedAt":978307400}],"#,
                r#""cookies":[{"domain":".example.com","name":"sid","value":"v","path":"/","expires":1778307200,"created":1778307200,"secure":true,"httpOnly":true,"sameSite":"none"}]}"#
            )
        );
        assert!(cookies(b"cook\0\0\0\x01").is_err());
        let file = binary_cookies([".example.com", "sid", "/", "v"], 5, 800_000_000.0);
        for cut in 0..file.len() {
            assert!(cookies(&file[..cut]).is_err(), "cut at {cut}");
        }
        // The page's offset table made two entries long, both naming its one record: records may not overlap, so a
        // file cannot repeat its bytes.
        let twice = |count: u32| {
            let mut file = file.clone();
            file[16..20].copy_from_slice(&count.to_le_bytes());
            file[20..24].copy_from_slice(&20u32.to_le_bytes());
            file.splice(24..24, 20u32.to_le_bytes());
            let size = u32::try_from(file.len() - 12).unwrap();
            file[8..12].copy_from_slice(&size.to_be_bytes());
            file
        };
        assert_eq!(cookies(&twice(1)).unwrap().len(), 1);
        assert!(cookies(&twice(2)).is_err());
    }

    #[test]
    fn a_cookie_keeps_its_same_site_and_the_site_it_is_apart_under() {
        for (bits, same_site) in [
            (0, Some("none")),
            (0x08, Some("lax")),
            (0x10, None),
            (0x18, Some("strict")),
        ] {
            let file = binary_cookies(["a.example", "sid", "/", "v"], 1 | bits, 0.0);
            let cookie = cookies(&file).unwrap().remove(0);
            assert_eq!((cookie.same_site, cookie.partition), (same_site, None));
            assert_eq!(cookie.expires, None);
        }
        // The value is the last string, so what follows it stands for the list WebKit adds.
        for site in ["https://top.example", "top.example"] {
            let top = dict(&[("StoragePartition", text(site))]);
            let mut file = binary_cookies(["a.example", "sid", "/", "v"], 1, 0.0);
            let list = encode(&top);
            for (at, big) in [(8, true), (28, false)] {
                let size: [u8; 4] = file[at..at + 4].try_into().unwrap();
                let more = u32::try_from(list.len()).unwrap();
                let size = if big {
                    (u32::from_be_bytes(size) + more).to_be_bytes()
                } else {
                    (u32::from_le_bytes(size) + more).to_le_bytes()
                };
                file[at..at + 4].copy_from_slice(&size);
            }
            file.extend(list);
            let cookie = cookies(&file).unwrap().remove(0);
            assert_eq!(cookie.value, "v");
            assert_eq!(cookie.partition.as_deref(), Some("https://top.example"));
        }
    }

    #[test]
    fn plists_and_cookies_survive_any_bytes() {
        fuzz("safari", |bytes| {
            let _ = bookmarks(bytes);
            let _ = tabs(bytes);
            let _ = cookies(bytes);
        });
    }
}
