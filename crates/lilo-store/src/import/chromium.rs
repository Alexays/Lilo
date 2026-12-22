//! A Chromium profile (Chrome, Arc, Brave, Edge...): its `Bookmarks` JSON, `History`, `Cookies` and `Favicons`
//! databases, and its last session. A cookie's encrypted value is the app's to decrypt: the key is in the Keychain.

use std::collections::HashSet;
use std::io;

use stitch_sdk::json::{self, Value};

use super::{
    Bookmark, CHROMIUM_EPOCH, Cookie, Reply, Request, malformed, same_site, session, with_copy,
};

/// The bookmark bar, then the other and synced roots, of a `Bookmarks` file.
pub fn bookmarks(bytes: &[u8]) -> io::Result<(Vec<Bookmark>, Vec<Bookmark>)> {
    let root = json::parse(bytes).map_err(|_| malformed("Bookmarks"))?;
    let roots = root
        .get("roots")
        .filter(|roots| roots.as_object().is_some())
        .ok_or_else(|| malformed("Bookmarks"))?;
    let mut other = children(roots.get("other"));
    other.extend(children(roots.get("synced")));
    Ok((children(roots.get("bookmark_bar")), other))
}

fn children(node: Option<&Value<'_>>) -> Vec<Bookmark> {
    node.and_then(|node| node.get("children"))
        .and_then(Value::as_array)
        .unwrap_or_default()
        .iter()
        .filter_map(|child| {
            let title = child
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            match child.get("type").and_then(Value::as_str) {
                Some("url") => {
                    let url = child.get("url").and_then(Value::as_str)?;
                    url.starts_with("http").then(|| Bookmark::page(title, url))
                }
                Some("folder") => Some(Bookmark::folder(title, children(Some(child)))),
                _ => None,
            }
        })
        .collect()
}

fn seconds(micros: i64) -> f64 {
    micros as f64 / 1_000_000.0 - CHROMIUM_EPOCH
}

pub fn read(request: &Request<'_>) -> Vec<u8> {
    let dir = request.dir;
    let mut reply = Reply::default();
    if request.wants("bookmarks") {
        reply.attempt(
            "bookmarks",
            || bookmarks(&std::fs::read(dir.join("Bookmarks"))?),
            |reply, (bar, other)| {
                reply.bookmarks("bookmarksBar", &bar);
                reply.bookmarks("otherBookmarks", &other);
            },
        );
    }
    if request.wants("tabs") {
        reply.attempt(
            "tabs",
            || {
                let path = session::file(dir)
                    .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no session"))?;
                session::tabs(&std::fs::read(path)?)
            },
            |reply, (pinned, open)| {
                reply.bookmarks("pinnedTabs", &pinned);
                reply.bookmarks("openTabs", &open);
            },
        );
    }
    if request.wants("history") {
        reply.attempt(
            "history",
            || {
                with_copy(&dir.join("History"), |db| {
                    let mut visits = Vec::new();
                    db.rows(
                        &format!(
                            "SELECT url, title, visit_count, last_visit_time FROM urls
                             WHERE hidden = 0 AND (url LIKE 'http://%' OR url LIKE 'https://%')
                             ORDER BY last_visit_time DESC LIMIT {}",
                            request.limit
                        ),
                        |row| {
                            if let Some(url) = row.text(0) {
                                visits.push((
                                    url.to_owned(),
                                    row.text(1).unwrap_or_default().to_owned(),
                                    row.int(2).unwrap_or(1),
                                    seconds(row.int(3).unwrap_or(0)),
                                ));
                            }
                        },
                    )?;
                    Ok(visits)
                })
            },
            |reply, visits| reply.history(&visits),
        );
    }
    if request.wants("cookies") {
        let network = dir.join("Network/Cookies");
        let path = if network.exists() {
            network
        } else {
            dir.join("Cookies")
        };
        reply.attempt(
            "cookies",
            || with_copy(&path, cookies),
            |reply, (version, cookies)| {
                reply.raw("cookieVersion", |out| json::integer(out, version));
                reply.cookies(&cookies);
            },
        );
    }
    reply.finish()
}

/// The meta table's version, which says whether a decrypted value starts with its domain's hash, and the cookies: a
/// partitioned (CHIPS) one would land as a first-party cookie, possibly over the site's own of the same name, so it
/// stays out. A profile from before CHIPS has no partition column.
fn cookies(db: &crate::sqlite::Db) -> io::Result<(u64, Vec<Cookie>)> {
    let mut version = 0;
    db.rows("SELECT value FROM meta WHERE key = 'version'", |row| {
        version = row
            .text(0)
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
    })?;
    let partitioned = db
        .columns("cookies")?
        .iter()
        .any(|column| column == "top_frame_site_key");
    let mut cookies = Vec::new();
    let sql = format!(
        "SELECT host_key, name, value, encrypted_value, path, expires_utc, is_secure, is_httponly, samesite, creation_utc FROM cookies{}",
        if partitioned {
            " WHERE top_frame_site_key = ''"
        } else {
            ""
        }
    );
    db.rows(&sql, |row| {
        let (Some(domain), Some(name)) = (row.text(0), row.text(1)) else {
            return;
        };
        let value = row.text(2).unwrap_or_default();
        let expires = row.int(5).unwrap_or(0);
        cookies.push(Cookie {
            domain: domain.to_owned(),
            name: name.to_owned(),
            value: value.to_owned(),
            encrypted: value
                .is_empty()
                .then(|| row.blob(3).unwrap_or_default().to_vec()),
            path: row.text(4).unwrap_or("/").to_owned(),
            expires: (expires != 0).then(|| seconds(expires)),
            created: row.int(9).filter(|&created| created != 0).map(seconds),
            secure: row.int(6).unwrap_or(0) != 0,
            http_only: row.int(7).unwrap_or(0) != 0,
            same_site: same_site(row.int(8).unwrap_or(-1)),
            partition: None,
        });
    })?;
    Ok((version, cookies))
}

/// The icons of `hosts`' pages up to 64 px, the largest first.
pub fn favicons<S: std::hash::BuildHasher>(
    request: &Request<'_>,
    hosts: &HashSet<String, S>,
    out: &mut Vec<u8>,
) -> io::Result<()> {
    with_copy(&request.dir.join("Favicons"), |db| {
        super::favicons(
            db,
            "SELECT m.page_url, b.image_data FROM icon_mapping m JOIN favicon_bitmaps b ON b.icon_id = m.icon_id
             WHERE b.width <= 64 ORDER BY b.width DESC",
            hosts,
            |_| Some("image/png"),
            out,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::tests::{Folder, fuzz};

    const BOOKMARKS: &str = r#"{"roots": {
      "bookmark_bar": {"children": [
        {"type": "url", "name": "Mail", "url": "https://mail.example/"},
        {"type": "folder", "name": "Work", "children": [{"type": "url", "name": "Docs", "url": "https://docs.example/"}]},
        {"type": "url", "name": "Local", "url": "chrome://settings"}
      ]},
      "other": {"children": [{"type": "url", "name": "Recipe", "url": "https://food.example/"}]},
      "synced": {"children": []}
    }}"#;

    #[test]
    fn reads_bookmarks_history_and_cookies_each_failing_alone() {
        let folder = Folder::new("chromium");
        std::fs::write(folder.0.join("Bookmarks"), BOOKMARKS).unwrap();
        folder.db(
            "History",
            "CREATE TABLE urls (id INTEGER PRIMARY KEY, url TEXT, title TEXT, visit_count INTEGER, last_visit_time INTEGER, hidden INTEGER DEFAULT 0);
             INSERT INTO urls (url, title, visit_count, last_visit_time) VALUES
               ('https://a.example/', 'A', 3, 13300000000000000), ('https://b.example/', NULL, 1, 13200000000000000),
               ('file:///etc', 'F', 1, 13400000000000000);
             INSERT INTO urls (url, title, visit_count, last_visit_time, hidden) VALUES ('https://hidden.example/', 'H', 1, 1, 1);",
        );
        std::fs::create_dir_all(folder.0.join("Network")).unwrap();
        folder.db(
            "Network/Cookies",
            "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT); INSERT INTO meta VALUES ('version', '24');
             CREATE TABLE cookies (host_key TEXT, top_frame_site_key TEXT, name TEXT, value TEXT, encrypted_value BLOB,
               path TEXT, expires_utc INTEGER, is_secure INTEGER, is_httponly INTEGER, samesite INTEGER, creation_utc INTEGER);
             INSERT INTO cookies VALUES ('.widget.example', '', 'sid', 'own', x'', '/', 0, 1, 1, 0, 13300000000000000),
               ('.widget.example', 'https://host.example', 'sid', 'embedded', x'', '/', 0, 1, 1, 0, 0),
               ('.example.com', '', 'enc', '', x'763130', '/', 13300000000000000, 0, 0, 1, 0);",
        );
        let reply = folder.read(
            |payload| read(&Request::new(payload)),
            r#""bookmarks","history","cookies""#,
        );
        assert_eq!(
            reply,
            concat!(
                r#"{"bookmarksBar":[{"title":"Mail","url":"https://mail.example/"},{"title":"Work","children":[{"title":"Docs","url":"https://docs.example/"}]}],"#,
                r#""otherBookmarks":[{"title":"Recipe","url":"https://food.example/"}],"#,
                r#""history":[{"url":"https://a.example/","title":"A","visitCount":3,"lastVisitedAt":1655526400},"#,
                r#"{"url":"https://b.example/","title":"","visitCount":1,"lastVisitedAt":1555526400}],"#,
                r#""cookieVersion":24,"cookies":[{"domain":".widget.example","name":"sid","value":"own","path":"/","created":1655526400,"secure":true,"httpOnly":true,"sameSite":"none"},"#,
                r#"{"domain":".example.com","name":"enc","encrypted":"djEw","path":"/","expires":1655526400,"secure":false,"httpOnly":false,"sameSite":"lax"}]}"#
            )
        );

        std::fs::write(folder.0.join("Bookmarks"), r#"{"roots": {"bookmark_bar":"#).unwrap();
        std::fs::remove_file(folder.0.join("History")).unwrap();
        let reply = folder.read(
            |payload| read(&Request::new(payload)),
            r#""bookmarks","history""#,
        );
        assert!(
            reply.starts_with(
                r#"{"errors":{"bookmarks":["other","malformed Bookmarks"],"history":["other","#
            ),
            "{reply}"
        );
    }

    #[test]
    fn favicons_take_each_hosts_largest_icon_up_to_64_px() {
        let folder = Folder::new("chromium-favicons");
        folder.db(
            "Favicons",
            "CREATE TABLE icon_mapping (page_url TEXT, icon_id INTEGER);
             CREATE TABLE favicon_bitmaps (icon_id INTEGER, width INTEGER, image_data BLOB);
             INSERT INTO icon_mapping VALUES ('https://a.example/x', 1), ('https://a.example/y', 2), ('https://b.example/', 3);
             INSERT INTO favicon_bitmaps VALUES (1, 16, x'01'), (2, 32, x'02'), (3, 128, x'03');",
        );
        let mut out = Vec::new();
        let payload = json::parse(r#"{"hosts":["a.example","b.example"]}"#).unwrap();
        let mut request = Request::new(&payload);
        request.dir = &folder.0;
        favicons(&request, &super::super::hosts(&payload), &mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            r#"[{"host":"a.example","dataURL":"data:image/png;base64,Ag=="}]"#
        );
    }

    #[test]
    fn bookmarks_survive_any_bytes() {
        fuzz("chromium", |bytes| {
            let _ = bookmarks(bytes);
        });
    }
}
