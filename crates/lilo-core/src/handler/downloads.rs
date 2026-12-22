//! The download list: the profile's in lilo-store's downloads store, a private space's in memory until its last row
//! goes. A row travels as the app's `DownloadItem` encodes it.

mod files;
mod transfer;
use std::io::{self, Write as _};
use std::{collections::HashMap, time::Instant};

use lilo_store::{
    downloads::{Download, Downloads},
    tabs::Id,
};
use stitch_sdk::json::Value;

use super::{now_ms, tabs::format_id, text};

use transfer::{Asked, Waiting};
pub use transfer::{Change, Conflict, Hooks, Wish, on_downloads};

/// One at work, on the row `row`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Transfer {
    pub row: i64,
    /// When its speed was last measured, the bytes it then had, and that speed in bytes a second.
    measured: Option<(Instant, i64)>,
    speed: i64,
}

#[derive(Debug, Default)]
pub struct Lists {
    pub profile: Downloads,
    /// By its private space and its id in that space's Stitch profile.
    pub(super) active: HashMap<(Option<Id>, u64), Transfer>,
    /// The transfers Lilo started for the user or an extension, until the server answers.
    pub(super) asked: HashMap<(Option<Id>, u64), Asked>,
    /// Those the server answered, whose file extensions are naming.
    pub(super) waiting: Vec<Waiting>,
    /// A private space's, by its partition.
    pub private: HashMap<String, Downloads>,
}

impl Lists {
    fn of(&mut self, private: Option<Id>) -> &mut Downloads {
        match private {
            Some(space) => self.private.entry(format_id(space)).or_default(),
            None => &mut self.profile,
        }
    }
}

/// Seconds since 1970, as the app keeps a download's times.
pub fn now() -> f64 {
    now_ms() as f64 / 1000.0
}

/// Whether `haystack` holds `needle`, ASCII letters in any case, as SQL's `LIKE` matches.
fn contains(haystack: &str, needle: &str) -> bool {
    needle.is_empty()
        || haystack
            .as_bytes()
            .windows(needle.len())
            .any(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
}

/// Whether `row` passes Chrome's `DownloadQuery` filters in `payload`: any of `states`, every `query` term in the url or
/// the destination path (a "-term" in neither), the exact `url` and destination path `filename`, and `id`.
fn matches(row: &Download, payload: &Value<'_>) -> bool {
    let list = |key| {
        payload
            .get(key)
            .and_then(Value::as_array)
            .unwrap_or_default()
    };
    let states = list("states");
    let terms = list("query").iter().filter_map(Value::as_str);
    payload
        .get("id")
        .and_then(Value::as_i64)
        .is_none_or(|id| row.id == id)
        && (states.is_empty()
            || states
                .iter()
                .any(|state| state.as_str() == Some(row.state.as_str())))
        && text(payload, "url").is_none_or(|url| row.url == url)
        && text(payload, "filename").is_none_or(|path| row.destination == path)
        && terms
            .filter(|term| !term.is_empty() && *term != "-")
            .all(|term| {
                let (excluded, term) = term
                    .strip_prefix('-')
                    .map_or((false, term), |term| (true, term));
                (contains(&row.url, term) || contains(&row.destination, term)) != excluded
            })
}

pub(super) fn run(
    lists: &mut Lists,
    action: &str,
    payload: &Value<'_>,
    out: &mut Vec<u8>,
) -> io::Result<()> {
    let partition = text(payload, "partition");
    let id = payload.get("id").and_then(Value::as_i64).unwrap_or(0);
    let item = || {
        payload
            .get("item")
            .and_then(Download::parse)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "no download"))
    };
    if action == "downloads.insert" {
        let list = match partition {
            Some(partition) => lists.private.entry(partition.to_owned()).or_default(),
            None => &mut lists.profile,
        };
        let _ = write!(out, "{}", list.insert(item()?));
        return Ok(());
    }
    let list = match partition {
        Some(partition) => lists.private.get_mut(partition),
        None => Some(&mut lists.profile),
    };
    match (action, list) {
        ("downloads.update", Some(list)) => list.update(item()?),
        ("downloads.fileMissing", Some(list)) => list.mark_missing(id),
        ("downloads.delete", Some(list)) => {
            list.remove(id);
            if let Some(partition) = partition.filter(|_| list.is_empty()) {
                lists.private.remove(partition);
            }
        }
        // The row, with its resume data, or null.
        ("downloads.get", list) => match list.and_then(|list| list.get(id)) {
            Some(row) => row.write(out, true),
            None => out.extend_from_slice(b"null"),
        },
        // The rows that match, newest first, up to `limit`, with only whether they have resume data.
        ("downloads.search", list) => {
            let limit = payload
                .get("limit")
                .and_then(Value::as_i64)
                .map_or(usize::MAX, |limit| usize::try_from(limit).unwrap_or(0));
            out.push(b'[');
            for row in list
                .map(|list| list.newest())
                .unwrap_or_default()
                .into_iter()
                .filter(|row| matches(row, payload))
                .take(limit)
            {
                if out.len() > 1 {
                    out.push(b',');
                }
                row.write(out, false);
            }
            out.push(b']');
        }
        // The profile's, from an older store: `[DownloadItem]`, ids kept.
        ("downloads.import", _) => {
            let rows = payload
                .get("items")
                .and_then(Value::as_array)
                .unwrap_or_default()
                .iter()
                .filter_map(Download::parse)
                .filter(|row| row.id > 0)
                .collect();
            lists.profile.import(rows, now())?;
        }
        ("downloads.update" | "downloads.fileMissing" | "downloads.delete", None) => {}
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("unknown action {action}"),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::handler::Core;

    fn call(core: &Core, action: &str, payload: &str) -> String {
        let message = format!(r#"{{"action":"{action}","payload":{payload}}}"#);
        String::from_utf8(core.handle(message.as_bytes())).unwrap()
    }

    fn row(url: &str, path: &str, state: &str, started: u32) -> String {
        format!(
            r#"{{"url":"{url}","filename":"f","destinationPath":"{path}","bytesReceived":0,"totalBytes":-1,"state":"{state}","startedAt":{started},"fileMissing":false,"source":"wk","resumeData":"AAEC"}}"#
        )
    }

    fn insert(core: &Core, partition: &str, row: &str) -> String {
        call(
            core,
            "downloads.insert",
            &format!(r#"{{{partition}"item":{row}}}"#),
        )
    }

    /// The ids `payload` finds, in order.
    fn ids(core: &Core, payload: &str) -> String {
        let reply = call(core, "downloads.search", payload);
        reply
            .match_indices(r#"{"id":"#)
            .map(|(at, _)| reply[at + 6..].split(',').next().unwrap().to_owned())
            .collect::<Vec<_>>()
            .join(",")
    }

    #[test]
    fn search_filters_as_chrome_and_a_private_space_keeps_its_own_rows_in_memory() {
        let dir = std::env::temp_dir().join(format!("lilo-downloads-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let core = Core::open(&dir, |_| {}).unwrap();
        let rows = [
            row(
                "https://example.com/Report.pdf",
                "/d/report.pdf",
                "complete",
                1,
            ),
            row("https://example.org/a_b.zip", "/d/a%b.zip", "paused", 2),
            row("https://example.net/c.zip", "/d/c.zip", "interrupted", 3),
        ];
        let inserted: Vec<String> = rows.iter().map(|row| insert(&core, "", row)).collect();
        assert_eq!(inserted, ["1", "2", "3"]);
        assert_eq!(ids(&core, "{}"), "3,2,1", "newest first");
        assert_eq!(ids(&core, r#"{"limit":1}"#), "3");
        assert_eq!(ids(&core, r#"{"query":["REPORT"]}"#), "1", "any case");
        assert_eq!(
            ids(&core, r#"{"query":["_b","%"]}"#),
            "2",
            "literal wildcards"
        );
        assert_eq!(ids(&core, r#"{"query":["-zip"]}"#), "1");
        assert_eq!(ids(&core, r#"{"states":["paused","complete"]}"#), "2,1");
        assert_eq!(ids(&core, r#"{"url":"https://example.net/c.zip"}"#), "3");
        assert_eq!(ids(&core, r#"{"filename":"/d/c.zip","id":3}"#), "3");
        assert!(call(&core, "downloads.search", r#"{"id":2}"#).contains(r#""hasResumeData":true"#));
        assert!(call(&core, "downloads.get", r#"{"id":2}"#).contains(r#""resumeData":"AAEC""#));
        call(&core, "downloads.fileMissing", r#"{"id":1}"#);
        assert!(call(&core, "downloads.get", r#"{"id":1}"#).contains(r#""fileMissing":true"#));
        call(&core, "downloads.delete", r#"{"id":3}"#);
        assert_eq!(call(&core, "downloads.get", r#"{"id":3}"#), "null");

        let private = row("https://example.com/p", "/d/p", "complete", 9);
        assert_eq!(
            insert(&core, r#""partition":"space","#, &private),
            "1",
            "a private space numbers its own rows"
        );
        assert_eq!(ids(&core, r#"{"partition":"space"}"#), "1");
        call(&core, "downloads.delete", r#"{"partition":"space","id":1}"#);
        assert_eq!(ids(&core, r#"{"partition":"space"}"#), "");

        assert_eq!(core.running_downloads(), 0, "a paused one waits already");
        let running = row("https://example.com/r", "/d/r", "inProgress", 10);
        insert(&core, r#""partition":"space","#, &running);
        assert_eq!(insert(&core, "", &running), "4");
        assert_eq!(core.running_downloads(), 2);
        call(&core, "downloads.delete", r#"{"id":4}"#);
        drop(core);

        let core = Core::open(&dir, |_| {}).unwrap();
        assert_eq!(ids(&core, "{}"), "2,1");
        let older =
            row("https://example.com/older", "/d/o", "complete", 0).replacen('{', r#"{"id":7,"#, 1);
        call(
            &core,
            "downloads.import",
            &format!(r#"{{"items":[{older}]}}"#),
        );
        assert_eq!(
            ids(&core, "{}"),
            "2,1",
            "an import fills only a store never written"
        );
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
