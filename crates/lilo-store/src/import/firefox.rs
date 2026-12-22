//! A Firefox or Zen profile: `places.sqlite` (bookmarks and history, one copy for both), `cookies.sqlite`,
//! `favicons.sqlite` and the session, LZ4-compressed JSON. Zen's workspaces become spaces and its essentials favorites.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::io;

use stitch_sdk::json::{self, Value};

use super::{Bookmark, Cookie, MAX_DEPTH, Reply, Request, Space, malformed, same_site, with_copy};

/// A session's tabs as the app imports them.
#[derive(Debug, Default, PartialEq)]
pub struct Session {
    pub favorites: Vec<Bookmark>,
    pub spaces: Vec<Space>,
    pub pinned: Vec<Bookmark>,
    pub open: Vec<Bookmark>,
}

/// A session is a few MB at most: a larger size is a damaged file.
const MAX_SESSION: usize = 256 << 20;

/// `mozLz40\0`, the little-endian decompressed size, then one raw LZ4 block.
pub fn mozlz4(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let size = bytes
        .strip_prefix(b"mozLz40\0")
        .and_then(|rest| rest.get(..4))
        .map(|size| u32::from_le_bytes([size[0], size[1], size[2], size[3]]) as usize)
        .filter(|&size| size > 0 && size <= MAX_SESSION)
        .ok_or_else(|| malformed("jsonlz4"))?;
    let input = &bytes[12..];
    let mut out = Vec::with_capacity(size);
    let mut at = 0;
    let byte = |at: usize| input.get(at).copied().ok_or_else(|| malformed("jsonlz4"));
    let length = |at: &mut usize, mut length: usize| -> io::Result<usize> {
        if length == 15 {
            loop {
                let more = byte(*at)?;
                *at += 1;
                length += usize::from(more);
                if more != 255 {
                    break;
                }
            }
        }
        Ok(length)
    };
    loop {
        let token = byte(at)?;
        at += 1;
        let literals = length(&mut at, usize::from(token >> 4))?;
        let end = at
            .checked_add(literals)
            .filter(|&end| end <= input.len() && out.len() + literals <= size)
            .ok_or_else(|| malformed("jsonlz4"))?;
        out.extend_from_slice(&input[at..end]);
        at = end;
        if at == input.len() {
            break;
        }
        let offset = usize::from(u16::from_le_bytes([byte(at)?, byte(at + 1)?]));
        at += 2;
        let matched = length(&mut at, usize::from(token & 15))? + 4;
        if offset == 0 || offset > out.len() || out.len() + matched > size {
            return Err(malformed("jsonlz4"));
        }
        let from = out.len() - offset;
        for copied in 0..matched {
            out.push(out[from + copied]);
        }
    }
    if out.len() == size {
        Ok(out)
    } else {
        Err(malformed("jsonlz4"))
    }
}

/// The tabs of a session file.
pub fn session(bytes: &[u8]) -> io::Result<Session> {
    let json = mozlz4(bytes)?;
    let root = json::parse(&json).map_err(|_| malformed("sessionstore"))?;
    let windows = root
        .get("windows")
        .and_then(Value::as_array)
        .unwrap_or_default();
    let mut session = Session::default();
    // Zen lists its workspaces in each window's `spaces` and tags each tab with `zenWorkspace`; Firefox has neither. A
    // repeated name gets a number, the same one each time, so two spaces never merge on a rerun.
    let mut index: HashMap<&str, usize> = HashMap::new();
    let mut names: HashMap<&str, usize> = HashMap::new();
    for space in windows.iter().flat_map(|window| {
        window
            .get("spaces")
            .and_then(Value::as_array)
            .unwrap_or_default()
    }) {
        let Some(uuid) = space.get("uuid").and_then(Value::as_str) else {
            continue;
        };
        if index.contains_key(uuid) {
            continue;
        }
        let title = space.get("name").and_then(Value::as_str).unwrap_or("Zen");
        let count = names.entry(title).or_default();
        *count += 1;
        // An emoji, or the path of one of Zen's own SVGs, which Lilo cannot show.
        let icon = space
            .get("icon")
            .and_then(Value::as_str)
            .filter(|icon| !icon.is_empty() && !icon.to_ascii_lowercase().ends_with(".svg"));
        // The theme's primary dot, `c` being [r, g, b] unless the color is a custom CSS string.
        let colors = space
            .get("theme")
            .and_then(|theme| theme.get("gradientColors"))
            .and_then(Value::as_array)
            .unwrap_or_default();
        let dot = colors
            .iter()
            .find(|color| color.get("isPrimary").is_some_and(Value::truthy))
            .or_else(|| colors.first());
        let rgb: Vec<i64> = dot
            .and_then(|dot| dot.get("c"))
            .and_then(Value::as_array)
            .unwrap_or_default()
            .iter()
            .filter_map(Value::as_i64)
            .collect();
        let color = (rgb.len() == 3).then(|| {
            rgb.iter().fold(String::from("#"), |mut hex, channel| {
                let _ = write!(hex, "{:02x}", channel.clamp(&0, &255));
                hex
            })
        });
        index.insert(uuid, session.spaces.len());
        session.spaces.push(Space {
            name: if *count == 1 {
                title.to_owned()
            } else {
                format!("{title} {count}")
            },
            icon: icon.map(str::to_owned),
            color,
            ..Space::default()
        });
    }
    for tab in windows.iter().flat_map(|window| {
        window
            .get("tabs")
            .and_then(Value::as_array)
            .unwrap_or_default()
    }) {
        let pinned = tab.get("pinned").is_some_and(Value::truthy);
        let entries = tab
            .get("entries")
            .and_then(Value::as_array)
            .unwrap_or_default();
        let current = tab
            .get("index")
            .and_then(Value::as_i64)
            .unwrap_or_else(|| i64::try_from(entries.len()).unwrap_or(i64::MAX));
        let at = usize::try_from(current.saturating_sub(1).max(0))
            .unwrap_or(0)
            .min(entries.len().saturating_sub(1));
        let mut entry = entries.get(at);
        // A Zen pin keeps the page it was pinned on, which it returns to, apart from where it was browsed since.
        if pinned
            && let Some(initial) = tab
                .get("_zenPinnedInitialState")
                .and_then(|state| state.get("entry"))
                .filter(|entry| entry.as_object().is_some())
        {
            entry = Some(initial);
        }
        let Some(url) = entry
            .and_then(|entry| entry.get("url"))
            .and_then(Value::as_str)
            .filter(|url| url.starts_with("http"))
        else {
            continue;
        };
        let title = tab
            .get("zenStaticLabel")
            .and_then(Value::as_str)
            .or_else(|| {
                entry
                    .and_then(|entry| entry.get("title"))
                    .and_then(Value::as_str)
            })
            .unwrap_or_default();
        let item = Bookmark::page(title, url);
        let space = tab
            .get("zenWorkspace")
            .and_then(Value::as_str)
            .and_then(|uuid| index.get(uuid));
        if tab.get("zenEssential").is_some_and(Value::truthy) {
            session.favorites.push(item);
        } else if let Some(&space) = space {
            let space = &mut session.spaces[space];
            if pinned {
                space.pinned.push(item);
            } else {
                space.unpinned.push(item);
            }
        } else if pinned {
            session.pinned.push(item);
        } else {
            session.open.push(item);
        }
    }
    Ok(session)
}

type Places = (Vec<Bookmark>, Vec<Bookmark>);

/// A row of `moz_bookmarks`, under its parent.
struct Node {
    id: i64,
    kind: i64,
    title: String,
    url: Option<String>,
}

fn children(by_parent: &HashMap<i64, Vec<Node>>, id: i64, depth: usize) -> Vec<Bookmark> {
    if depth >= MAX_DEPTH {
        return Vec::new();
    }
    by_parent
        .get(&id)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|node| match (node.kind, &node.url) {
            (2, _) => Some(Bookmark::folder(
                &node.title,
                children(by_parent, node.id, depth + 1),
            )),
            (1, Some(url)) if url.starts_with("http") => Some(Bookmark::page(&node.title, url)),
            _ => None,
        })
        .collect()
}

fn bookmarks(db: &crate::sqlite::Db) -> io::Result<Places> {
    let mut by_parent: HashMap<i64, Vec<Node>> = HashMap::new();
    let mut roots: HashMap<String, i64> = HashMap::new();
    db.rows(
        "SELECT b.id, b.type, b.parent, b.title, b.guid, p.url FROM moz_bookmarks b
         LEFT JOIN moz_places p ON p.id = b.fk ORDER BY b.parent, b.position",
        |row| {
            let (Some(id), Some(parent)) = (row.int(0), row.int(2)) else {
                return;
            };
            if let Some(guid) = row.text(4) {
                roots.insert(guid.to_owned(), id);
            }
            by_parent.entry(parent).or_default().push(Node {
                id,
                kind: row.int(1).unwrap_or(0),
                title: row.text(3).unwrap_or_default().to_owned(),
                url: row.text(5).map(str::to_owned),
            });
        },
    )?;
    let root = |guid: &str| {
        roots
            .get(guid)
            .map(|&id| children(&by_parent, id, 0))
            .unwrap_or_default()
    };
    let other = ["menu________", "unfiled_____", "mobile______"]
        .into_iter()
        .flat_map(root)
        .collect();
    Ok((root("toolbar_____"), other))
}

fn history(db: &crate::sqlite::Db, limit: i64) -> io::Result<Vec<(String, String, i64, f64)>> {
    let mut visits = Vec::new();
    db.rows(
        &format!(
            "SELECT url, title, visit_count, last_visit_date FROM moz_places
             WHERE visit_count > 0 AND hidden = 0 AND last_visit_date IS NOT NULL AND url LIKE 'http%'
             ORDER BY last_visit_date DESC LIMIT {limit}"
        ),
        |row| {
            if let Some(url) = row.text(0) {
                visits.push((
                    url.to_owned(),
                    row.text(1).unwrap_or_default().to_owned(),
                    row.int(2).unwrap_or(1),
                    row.int(3).unwrap_or(0) as f64 / 1_000_000.0,
                ));
            }
        },
    )?;
    Ok(visits)
}

fn cookies(db: &crate::sqlite::Db) -> io::Result<Vec<Cookie>> {
    let mut cookies = Vec::new();
    db.rows(
        "SELECT host, name, value, path, expiry, isSecure, isHttpOnly, sameSite, creationTime FROM moz_cookies",
        |row| {
            let (Some(domain), Some(name)) = (row.text(0), row.text(1)) else {
                return;
            };
            let expiry = row.int(4).unwrap_or(0);
            // Newer Firefox stores milliseconds, older seconds.
            let seconds = if expiry > 100_000_000_000 {
                expiry as f64 / 1000.0
            } else {
                expiry as f64
            };
            cookies.push(Cookie {
                domain: domain.to_owned(),
                name: name.to_owned(),
                value: row.text(2).unwrap_or_default().to_owned(),
                encrypted: None,
                path: row.text(3).unwrap_or("/").to_owned(),
                expires: (expiry != 0).then_some(seconds),
                // Microseconds.
                created: row
                    .int(8)
                    .filter(|&created| created != 0)
                    .map(|created| created as f64 / 1_000_000.0),
                secure: row.int(5).unwrap_or(0) != 0,
                http_only: row.int(6).unwrap_or(0) != 0,
                same_site: same_site(row.int(7).unwrap_or(-1)),
                partition: None,
            });
        },
    )?;
    Ok(cookies)
}

pub fn read(request: &Request<'_>) -> Vec<u8> {
    let dir = request.dir;
    let mut reply = Reply::default();
    let (wants_bookmarks, wants_history) = (request.wants("bookmarks"), request.wants("history"));
    if wants_bookmarks || wants_history {
        let read = with_copy(&dir.join("places.sqlite"), |db| {
            Ok((
                wants_bookmarks.then(|| bookmarks(db)),
                wants_history.then(|| history(db, request.limit)),
            ))
        });
        match read {
            Ok((places, visits)) => {
                if let Some(places) = places {
                    reply.attempt(
                        "bookmarks",
                        || places,
                        |reply, (bar, other)| {
                            reply.bookmarks("bookmarksBar", &bar);
                            reply.bookmarks("otherBookmarks", &other);
                        },
                    );
                }
                if let Some(visits) = visits {
                    reply.attempt("history", || visits, |reply, visits| reply.history(&visits));
                }
            }
            Err(error) => {
                for kind in ["bookmarks", "history"] {
                    if request.wants(kind) {
                        reply.fail(kind, io::Error::new(error.kind(), error.to_string()));
                    }
                }
            }
        }
    }
    if request.wants("cookies") {
        reply.attempt(
            "cookies",
            || with_copy(&dir.join("cookies.sqlite"), cookies),
            |reply, cookies| reply.cookies(&cookies),
        );
    }
    if request.wants("tabs") {
        reply.attempt(
            "tabs",
            || {
                let path = [
                    "sessionstore-backups/recovery.jsonlz4",
                    "sessionstore.jsonlz4",
                ]
                .into_iter()
                .map(|name| dir.join(name))
                .find(|path| path.exists())
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no sessionstore"))?;
                session(&std::fs::read(path)?)
            },
            |reply, session| {
                reply.bookmarks("favorites", &session.favorites);
                reply.spaces(&session.spaces);
                reply.bookmarks("pinnedTabs", &session.pinned);
                reply.bookmarks("openTabs", &session.open);
            },
        );
    }
    reply.finish()
}

/// The icons of `hosts`' pages up to 64 px, the largest first: a PNG or an SVG.
pub fn favicons<S: std::hash::BuildHasher>(
    request: &Request<'_>,
    hosts: &HashSet<String, S>,
    out: &mut Vec<u8>,
) -> io::Result<()> {
    with_copy(&request.dir.join("favicons.sqlite"), |db| {
        super::favicons(
            db,
            "SELECT p.page_url, i.data FROM moz_pages_w_icons p
             JOIN moz_icons_to_pages ip ON ip.page_id = p.id JOIN moz_icons i ON i.id = ip.icon_id
             WHERE i.width <= 64 ORDER BY i.width DESC",
            hosts,
            |data| {
                if data.starts_with(&[0x89, b'P', b'N', b'G']) {
                    Some("image/png")
                } else if data.starts_with(b"<svg") {
                    Some("image/svg+xml")
                } else {
                    None
                }
            },
            out,
        )
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::import::tests::{Folder, fuzz};

    /// A session file of `json`, its LZ4 block all literals.
    pub fn compress(json: &str) -> Vec<u8> {
        let mut file = b"mozLz40\0".to_vec();
        file.extend_from_slice(&u32::try_from(json.len()).unwrap().to_le_bytes());
        let literals = json.len();
        file.push(if literals >= 15 {
            0xf0
        } else {
            u8::try_from(literals).unwrap() << 4
        });
        if literals >= 15 {
            let mut rest = literals - 15;
            while rest >= 255 {
                file.push(255);
                rest -= 255;
            }
            file.push(u8::try_from(rest).unwrap());
        }
        file.extend_from_slice(json.as_bytes());
        file
    }

    #[test]
    fn a_block_with_matches_decompresses() {
        // "abcabcabcabc!": three literals, a match of nine at offset 3, then the last literal.
        let mut good = b"mozLz40\0".to_vec();
        good.extend_from_slice(&13u32.to_le_bytes());
        good.extend_from_slice(&[0x35, b'a', b'b', b'c', 3, 0, 0x10, b'!']);
        assert_eq!(mozlz4(&good).unwrap(), b"abcabcabcabc!");
        assert!(
            mozlz4(&good[..good.len() - 2]).is_err(),
            "a block that ends in a match is cut"
        );
        let mut empty = b"mozLz40\0".to_vec();
        empty.extend_from_slice(&[0, 0, 0, 0, 1, 2, 3]);
        assert!(mozlz4(&empty).is_err(), "a zero size is a damaged file");
    }

    #[test]
    fn zen_workspaces_become_spaces_and_essentials_favorites() {
        let session = session(&compress(
            r#"{"windows": [{
                "spaces": [
                    {"uuid": "{w1}", "name": "Work", "icon": "💼",
                     "theme": {"gradientColors": [{"c": [0, 0, 0]}, {"c": [255, 128, 0], "isPrimary": true}]}},
                    {"uuid": "{w2}", "name": "Work", "icon": "chrome://browser/skin/zen-icons/selectable/star.svg"}
                ],
                "tabs": [
                    {"pinned": true, "zenEssential": true, "index": 1, "entries": [{"url": "https://chat.example/", "title": "Chat"}]},
                    {"pinned": true, "zenWorkspace": "{w1}", "zenStaticLabel": "Board", "index": 1,
                     "entries": [{"url": "https://board.example/item/7", "title": "Item 7"}],
                     "_zenPinnedInitialState": {"entry": {"url": "https://board.example/", "title": "Board home"}}},
                    {"zenWorkspace": "{w1}", "index": 1, "entries": [{"url": "https://docs.example/", "title": "Docs"}]},
                    {"zenWorkspace": "{w2}", "index": 1, "entries": [{"url": "https://read.example/", "title": "Read"}]},
                    {"zenWorkspace": "{gone}", "index": 2, "entries": [{"url": "https://old.example/"}, {"url": "https://loose.example/", "title": "Loose"}]},
                    {"pinned": true, "index": 1, "entries": [{"url": "https://mail.example/", "title": "Mail"}]}
                ]
            }]}"#,
        ))
        .unwrap();
        assert_eq!(
            session,
            Session {
                favorites: vec![Bookmark::page("Chat", "https://chat.example/")],
                spaces: vec![
                    Space {
                        name: "Work".into(),
                        icon: Some("💼".into()),
                        color: Some("#ff8000".into()),
                        pinned: vec![Bookmark::page("Board", "https://board.example/")],
                        unpinned: vec![Bookmark::page("Docs", "https://docs.example/")],
                    },
                    Space {
                        name: "Work 2".into(),
                        unpinned: vec![Bookmark::page("Read", "https://read.example/")],
                        ..Space::default()
                    },
                ],
                pinned: vec![Bookmark::page("Mail", "https://mail.example/")],
                open: vec![Bookmark::page("Loose", "https://loose.example/")],
            }
        );
    }

    #[test]
    fn reads_places_and_cookies_and_a_missing_places_fails_both_kinds() {
        let folder = Folder::new("firefox");
        let read = |kinds| folder.read(|payload| read(&Request::new(payload)), kinds);
        let missing = read(r#""bookmarks","history""#);
        assert!(
            missing.starts_with(r#"{"errors":{"bookmarks":["other","#)
                && missing.contains(r#""history":["other","#),
            "{missing}"
        );
        folder.db(
            "places.sqlite",
            "CREATE TABLE moz_places (id INTEGER PRIMARY KEY, url TEXT, title TEXT, visit_count INTEGER, hidden INTEGER, last_visit_date INTEGER);
             CREATE TABLE moz_bookmarks (id INTEGER PRIMARY KEY, type INTEGER, fk INTEGER, parent INTEGER, position INTEGER, title TEXT, guid TEXT);
             INSERT INTO moz_places VALUES (1, 'https://dev.example/', 'Dev', 4, 0, 1700000000000000);
             INSERT INTO moz_bookmarks VALUES (1, 2, NULL, 0, 0, '', 'root________'), (2, 2, NULL, 1, 0, 'toolbar', 'toolbar_____'),
               (3, 1, 1, 2, 0, 'Dev', 'aaaaaaaaaaaa'), (4, 2, NULL, 1, 1, 'menu', 'menu________'), (5, 2, NULL, 4, 0, 'Loop', 'bbbbbbbbbbbb'),
               (6, 2, NULL, 6, 0, 'Self', 'cccccccccccc');",
        );
        folder.db(
            "cookies.sqlite",
            "CREATE TABLE moz_cookies (host TEXT, name TEXT, value TEXT, path TEXT, expiry INTEGER, isSecure INTEGER, isHttpOnly INTEGER, sameSite INTEGER,
               creationTime INTEGER);
             INSERT INTO moz_cookies VALUES (NULL, 'a', '1', '/', 4102444800, 0, 0, 0, 0), ('.b.example', 'b', NULL, NULL, NULL, NULL, NULL, NULL, NULL),
               ('.c.example', 'c', 'v', '/x', 4102444800000, 1, 1, 2, 1700000000000000);",
        );
        assert_eq!(
            read(r#""bookmarks","history","cookies""#),
            concat!(
                r#"{"bookmarksBar":[{"title":"Dev","url":"https://dev.example/"}],"otherBookmarks":[{"title":"Loop","children":[]}],"#,
                r#""history":[{"url":"https://dev.example/","title":"Dev","visitCount":4,"lastVisitedAt":1700000000}],"#,
                r#""cookies":[{"domain":".b.example","name":"b","value":"","path":"/","secure":false,"httpOnly":false},"#,
                r#"{"domain":".c.example","name":"c","value":"v","path":"/x","expires":4102444800,"created":1700000000,"secure":true,"httpOnly":true,"sameSite":"strict"}]}"#
            )
        );
    }

    #[test]
    fn sessions_survive_any_bytes() {
        fuzz("firefox", |bytes| {
            let _ = session(bytes);
        });
    }
}
