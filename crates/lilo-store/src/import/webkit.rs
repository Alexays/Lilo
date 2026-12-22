//! The storage of pages and extensions that a Lilo on WebKit left in WebKit's own folder.

use std::io;
use std::path::Path;

use stitch_sdk::json;

use super::{malformed, with_copy};
use crate::sqlite::Db;

/// The items of an extension's `chrome.storage` area, as one JSON object. A value that is not JSON is left out.
pub fn extension_storage(db: &Db) -> io::Result<String> {
    let mut out = vec![b'{'];
    db.rows("SELECT key, value FROM extension_storage", |row| {
        let value = row.text(1).filter(|value| json::parse(*value).is_ok());
        if let Some((key, value)) = row.text(0).zip(value) {
            if out.len() > 1 {
                out.push(b',');
            }
            json::string(&mut out, key);
            out.push(b':');
            out.extend_from_slice(value.as_bytes());
        }
    })?;
    out.push(b'}');
    String::from_utf8(out).map_err(|_| malformed("extension storage"))
}

/// The `localStorage` of `origin` in the pages of `top`, itself an origin, in UTF-16.
#[derive(Debug, PartialEq, Eq)]
pub struct Area {
    pub origin: String,
    pub top: String,
    pub items: Vec<(Vec<u16>, Vec<u16>)>,
}

/// Visits each area with items of a profile's `store`, one at a time. One that cannot be read is passed over.
pub fn local_storage(store: &Path, mut visit: impl FnMut(Area)) {
    let list = |dir: &Path| std::fs::read_dir(dir).into_iter().flatten().flatten();
    for dir in list(&store.join("Origins")).flat_map(|top| list(&top.path())) {
        let dir = dir.path();
        let file = dir.join("LocalStorage/localstorage.sqlite3");
        if !file.is_file() {
            continue;
        }
        let names = std::fs::read(dir.join("origin")).ok();
        let Some((top, origin)) = names.as_deref().and_then(origins) else {
            continue;
        };
        let mut items = Vec::new();
        let read = with_copy(&file, |db| {
            db.rows("SELECT key, value FROM ItemTable", |row| {
                let key = row.text(0).map(|key| key.encode_utf16().collect());
                let value = row.blob(1).map(|value| {
                    let units = value.as_chunks().0.iter();
                    units.map(|unit| u16::from_le_bytes(*unit)).collect()
                });
                items.extend(key.zip(value));
            })
        });
        if read.is_ok() && !items.is_empty() {
            visit(Area { origin, top, items });
        }
    }
}

/// The two origins of WebKit's `origin` file: the page's, then the one of the frame.
fn origins(mut rest: &[u8]) -> Option<(String, String)> {
    let mut origin = || {
        // A length in characters, whether each takes one byte, then the characters.
        let mut text = || {
            let length = u32::from_le_bytes(rest.split_off(..4)?.try_into().ok()?);
            let length = usize::try_from(length).ok()?;
            if *rest.split_off_first()? == 0 {
                let units = rest.split_off(..length.checked_mul(2)?)?.as_chunks().0;
                let units: Vec<_> = units.iter().map(|unit| u16::from_le_bytes(*unit)).collect();
                String::from_utf16(&units).ok()
            } else {
                let latin = rest.split_off(..length)?;
                Some(latin.iter().map(|&byte| char::from(byte)).collect())
            }
        };
        let (scheme, host): (String, String) = (text()?, text()?);
        let port = if *rest.split_off_first()? == 0 {
            String::new()
        } else {
            let port = rest.split_off(..2)?.try_into().ok()?;
            format!(":{}", u16::from_le_bytes(port))
        };
        Some(format!("{scheme}://{host}{port}"))
    };
    let both = (origin()?, origin()?);
    rest.is_empty().then_some(both)
}

#[cfg(test)]
mod tests {
    use super::super::tests::Folder;
    use super::*;

    #[test]
    fn an_extension_keeps_every_item_that_is_json() {
        let folder = Folder::new("webkit-extension");
        folder.db(
            "LocalStorage.db",
            r#"CREATE TABLE extension_storage (key TEXT PRIMARY KEY, value TEXT NOT NULL);
               INSERT INTO extension_storage VALUES ('a "key"', '{"deep":[1,null]}'), ('bad', '{'), ('text', '"é"');"#,
        );
        let items = with_copy(&folder.0.join("LocalStorage.db"), extension_storage).unwrap();
        assert_eq!(items, r#"{"a \"key\"":{"deep":[1,null]},"text":"é"}"#);
    }

    #[test]
    fn each_area_is_read_with_its_origins_and_a_damaged_one_passed_over() {
        let folder = Folder::new("webkit-local");
        let latin = |text: &str| {
            let mut out = u32::try_from(text.len()).unwrap().to_le_bytes().to_vec();
            out.push(1);
            out.extend(text.bytes());
            out
        };
        let wide = |text: &str| {
            let units: Vec<_> = text.encode_utf16().collect();
            let mut out = u32::try_from(units.len()).unwrap().to_le_bytes().to_vec();
            out.push(0);
            out.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
            out
        };
        let top = [latin("https"), wide("top.example"), vec![0]].concat();
        let frame = [
            latin("http"),
            latin("127.0.0.1"),
            vec![1],
            8080_u16.to_le_bytes().to_vec(),
        ]
        .concat();
        for (name, names) in [("whole", [top, frame].concat()), ("cut", latin("https"))] {
            let dir = format!("Origins/top/{name}");
            std::fs::create_dir_all(folder.0.join(&dir).join("LocalStorage")).unwrap();
            std::fs::write(folder.0.join(&dir).join("origin"), names).unwrap();
            // The value holds half a surrogate pair, as a page may store.
            folder.db(
                &format!("{dir}/LocalStorage/localstorage.sqlite3"),
                "CREATE TABLE ItemTable (key TEXT UNIQUE, value BLOB NOT NULL);
                 INSERT INTO ItemTable VALUES ('token', x'610000D8'), ('empty', x'');",
            );
        }
        let mut found = Vec::new();
        local_storage(&folder.0, |area| found.push(area));
        let token = |key: &str, value: &[u16]| (key.encode_utf16().collect(), value.to_vec());
        assert_eq!(
            found,
            [Area {
                origin: "http://127.0.0.1:8080".into(),
                top: "https://top.example".into(),
                items: vec![token("token", &[0x61, 0xD800]), token("empty", &[])],
            }]
        );
    }
}
