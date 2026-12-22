//! A page history as WebKit saved it, in a keyed archive, turned into the one Stitch reads.
use crate::plist::{Plist, parse};

/// Stitch refuses a whole history past any of these.
const MAX_PAGES: usize = 50;
const MAX_URL: usize = 8 << 10;
const MAX_TITLE: usize = 1024;

/// The pages with their titles, empty when there is none. `None` when the bytes hold no such history.
pub(super) fn convert(bytes: &[u8]) -> Option<Vec<u8>> {
    let archive = parse(bytes).ok()?;
    let mut objects = archive.get("$objects")?.as_array().iter();
    let state = objects.find_map(|object| match object {
        Plist::Data(state) => Some(state),
        _ => None,
    })?;
    // WebKit puts a version of four bytes before the list.
    let state = parse(state.get(4..)?).ok()?;
    let history = state.get("SessionHistory")?;
    let Some(entries) = history.get("SessionHistoryEntries") else {
        return Some(Vec::new());
    };
    let Plist::Int(at) = *history.get("SessionHistoryCurrentIndex")? else {
        return None;
    };
    let mut current = None;
    let mut pages = Vec::new();
    for (index, entry) in (0..).zip(entries.as_array()) {
        let text = |key| entry.get(key).and_then(Plist::as_str).unwrap_or_default();
        let url = text("SessionHistoryEntryURL");
        let schemes = ["https://", "http://", "file://"];
        let hosted = url == "about:blank" || schemes.iter().any(|scheme| url.starts_with(scheme));
        if !hosted || url.len() > MAX_URL {
            continue;
        }
        if index == at {
            current = Some(pages.len());
        }
        let title = text("SessionHistoryEntryTitle");
        pages.push([url, &title[..title.floor_char_boundary(MAX_TITLE)]]);
    }
    let current = current?;
    let first = pages.len().saturating_sub(MAX_PAGES).min(current);
    let pages = &pages[first..pages.len().min(first + MAX_PAGES)];
    let mut out = vec![1];
    let number = |out: &mut Vec<u8>, value: usize| {
        out.extend(u32::try_from(value).unwrap_or_default().to_le_bytes());
    };
    number(&mut out, current - first);
    number(&mut out, pages.len());
    for text in pages.iter().flatten() {
        number(&mut out, text.len());
        out.extend(text.as_bytes());
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{plist::tests::encode, states::States};

    fn dict<const N: usize>(fields: [(&str, Plist); N]) -> Plist {
        Plist::Dict(fields.map(|(name, value)| (name.into(), value)).into())
    }

    fn saved(at: i64, urls: &[String]) -> Vec<u8> {
        let entries = urls.iter().map(|url| {
            dict([
                ("SessionHistoryEntryURL", Plist::String(url.clone())),
                ("SessionHistoryEntryTitle", Plist::String("é".repeat(600))),
            ])
        });
        let history = dict([
            ("SessionHistoryCurrentIndex", Plist::Int(at)),
            ("SessionHistoryEntries", Plist::Array(entries.collect())),
        ]);
        let mut state = vec![0, 0, 0, 2];
        state.extend(encode(&dict([("SessionHistory", history)])));
        let objects = vec![Plist::String("$null".into()), Plist::Data(state)];
        encode(&dict([("$objects", Plist::Array(objects))]))
    }

    #[test]
    fn stitch_restores_a_history_webkit_saved() {
        let dir = std::env::temp_dir().join(format!("lilo-states-webkit-{}", std::process::id()));
        let mut states = States::open(&dir);
        let mut urls: Vec<_> = (0..70)
            .map(|n| format!("https://example.com/{n}"))
            .collect();
        urls[60] = "webkit-extension://made-up/page.html".into();
        // The place kept, how many pages, and the first of them.
        for (at, kept) in [
            (0, Some([0, 50, 0])),
            (45, Some([26, 50, 19])),
            (69, Some([49, 50, 19])),
            (60, None),
            (70, None),
        ] {
            let bytes = saved(at, &urls);
            states.set("space", "tab", Some(&bytes)).unwrap();
            let read = states.read("space", "tab").unwrap().unwrap();
            let Some([place, count, first]) = kept else {
                assert_eq!(read, bytes);
                continue;
            };
            let url = urls[first].as_bytes();
            let mut start = vec![1];
            for number in [place, count, url.len()] {
                start.extend(u32::try_from(number).unwrap().to_le_bytes());
            }
            start.extend(url);
            assert!(read.starts_with(&start), "{at}");
            assert!(read.ends_with("é".as_bytes()));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
