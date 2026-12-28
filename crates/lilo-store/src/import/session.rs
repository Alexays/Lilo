//! The open tabs of a Chromium profile's last session, replayed from its SNSS command log: `SNSS`, an i32 version, then
//! `[u16 size][u8 id][payload]` records, little endian. Most payloads are structs; navigations and group names are
//! Pickles, a length first, then 4-byte aligned fields.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

use super::{Bookmark, malformed};

/// Chromium's `TabGroupColorId` order, onto Lilo's folder colors: grey, blue, red, yellow, green, pink, purple, cyan,
/// orange.
const COLORS: [&str; 9] = [
    "#8a9ba8", "#5b7cff", "#ff8a5b", "#ffcc57", "#5fd79a", "#f06aa6", "#9b7cff", "#4ecdc4",
    "#ff8a5b",
];

/// The newest `Sessions/Session_<time>`, or the one file of older versions.
pub fn file(profile: &Path) -> Option<PathBuf> {
    let sessions = std::fs::read_dir(profile.join("Sessions"));
    let newest = sessions
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let time: u64 = name.to_str()?.strip_prefix("Session_")?.parse().ok()?;
            Some((time, entry.path()))
        })
        .max();
    newest.map(|(_, path)| path).or_else(|| {
        ["Current Session", "Last Session"]
            .map(|name| profile.join(name))
            .into_iter()
            .find(|path| path.exists())
    })
}

fn int(bytes: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn token(bytes: &[u8], at: usize) -> Option<u128> {
    Some(u128::from_le_bytes(
        bytes.get(at..at + 16)?.try_into().ok()?,
    ))
}

/// A Pickle's text of `unit`-byte characters at `at`, and where the next field starts.
fn text(bytes: &[u8], at: usize, unit: usize) -> Option<(&[u8], usize)> {
    let length = usize::try_from(int(bytes, at)?).ok()?.checked_mul(unit)?;
    let start = at + 4;
    let text = bytes.get(start..start.checked_add(length)?)?;
    Some((text, start + length.next_multiple_of(4)))
}

fn utf16(bytes: &[u8]) -> String {
    let units = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c));
    char::decode_utf16(units)
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

#[derive(Default)]
struct Tab {
    window: Option<i32>,
    index: i32,
    /// Each entry's address and title.
    navigations: BTreeMap<i32, (String, String)>,
    selected: i32,
    pinned: bool,
    group: Option<u128>,
}

impl Tab {
    /// Takes `count` entries out from `from`; the later ones shift down.
    fn prune(&mut self, from: i32, count: i32) {
        let end = from.saturating_add(count.max(0));
        self.navigations = std::mem::take(&mut self.navigations)
            .into_iter()
            .filter(|(at, _)| *at < from || *at >= end)
            .map(|(at, entry)| (if at < from { at } else { at - (end - from) }, entry))
            .collect();
        if self.selected >= end {
            self.selected -= end - from;
        } else if self.selected >= from {
            self.selected = from;
        }
    }

    /// The entry shown: pruning can leave none selected, the nearest before it then, else the last.
    fn shown(&self) -> Option<&(String, String)> {
        let before = self.navigations.range(..=self.selected).next_back();
        let entry = before.or_else(|| self.navigations.last_key_value());
        entry.map(|(_, entry)| entry)
    }
}

/// The pinned and the open tabs, those of a group in a folder. A tail cut short, by a browser mid-write, ends the replay
/// with what was read.
pub fn tabs(bytes: &[u8]) -> io::Result<(Vec<Bookmark>, Vec<Bookmark>)> {
    if !bytes.starts_with(b"SNSS") || !matches!(int(bytes, 4), Some(1 | 3)) {
        return Err(malformed("Session"));
    }
    let mut tabs: BTreeMap<i32, Tab> = BTreeMap::new();
    // In the order the log first names them, each with its type: 0 for a normal window.
    let mut windows: Vec<(i32, i32)> = Vec::new();
    let mut closed = HashSet::new();
    let mut groups: HashMap<u128, (String, i32)> = HashMap::new();
    let mut rest = &bytes[8..];
    while let Some((size, after)) = rest.split_first_chunk::<2>() {
        let size = usize::from(u16::from_le_bytes(*size));
        let Some((record, next)) = after.split_at_checked(size) else {
            break;
        };
        rest = next;
        let Some((&command, payload)) = record.split_first() else {
            break;
        };
        let Some(id) = int(payload, 0) else { continue };
        let value = int(payload, 4);
        let mut window = |id: i32, kind: Option<i32>| {
            let known = windows.iter_mut().find(|(known, _)| *known == id);
            match (known, kind) {
                (Some(known), Some(kind)) => known.1 = kind,
                (Some(_), None) => {}
                (None, kind) => windows.push((id, kind.unwrap_or(0))),
            }
        };
        match command {
            // SetTabWindow: the window, then the tab.
            0 => {
                if let Some(tab) = value {
                    window(id, None);
                    tabs.entry(tab).or_default().window = Some(id);
                }
            }
            // SetTabIndexInWindow
            2 => tabs.entry(id).or_default().index = value.unwrap_or(0),
            // TabNavigationPathPrunedFromBack
            5 => {
                if let (Some(count), Some(tab)) = (value, tabs.get_mut(&id)) {
                    tab.navigations.retain(|&at, _| at < count);
                }
            }
            // UpdateTabNavigation, a Pickle: tab, entry, address, title.
            6 => {
                if let (Some(tab), Some(at), Some((url, next))) =
                    (value, int(payload, 8), text(payload, 12, 1))
                {
                    let title = text(payload, next, 2).map(|(title, _)| utf16(title));
                    let url = String::from_utf8_lossy(url).into_owned();
                    let entry = (url, title.unwrap_or_default());
                    tabs.entry(tab).or_default().navigations.insert(at, entry);
                }
            }
            // SetSelectedNavigationIndex
            7 => tabs.entry(id).or_default().selected = value.unwrap_or(0),
            // SetSelectedTabInIndex, SetWindowBounds3
            8 | 14 => window(id, None),
            // SetWindowType
            9 => window(id, Some(value.unwrap_or(0))),
            // TabNavigationPathPrunedFromFront
            11 => {
                if let (Some(count), Some(tab)) = (value, tabs.get_mut(&id)) {
                    tab.prune(0, count);
                }
            }
            // SetPinnedState
            12 => tabs.entry(id).or_default().pinned = payload.get(4).is_some_and(|&on| on != 0),
            // TabClosed
            16 => {
                tabs.remove(&id);
            }
            // WindowClosed
            17 => {
                closed.insert(id);
            }
            // TabNavigationPathPruned
            24 => {
                if let (Some(from), Some(count), Some(tab)) =
                    (value, int(payload, 8), tabs.get_mut(&id))
                {
                    tab.prune(from.max(0), count);
                }
            }
            // SetTabGroup: the tab, padding, the group's token, whether it has one.
            25 => {
                let group = token(payload, 8);
                tabs.entry(id).or_default().group =
                    group.filter(|_| payload.get(24).is_some_and(|&on| on != 0));
            }
            // SetTabGroupMetadata2, a Pickle: token, title, color.
            27 => {
                if let (Some(group), Some((title, next))) =
                    (token(payload, 4), text(payload, 20, 2))
                {
                    let color = int(payload, next).unwrap_or(0);
                    groups.insert(group, (utf16(title), color));
                }
            }
            _ => {}
        }
    }

    windows.retain(|(id, kind)| *kind == 0 && !closed.contains(id));
    let order: HashMap<i32, usize> = (0..).zip(&windows).map(|(at, (id, _))| (*id, at)).collect();
    let mut live: Vec<_> = tabs
        .into_values()
        .filter_map(|tab| Some((*order.get(&tab.window?)?, tab)))
        .collect();
    live.sort_by_key(|(window, tab)| (*window, tab.index));
    let (mut pinned, mut open) = (Vec::new(), Vec::new());
    let mut folders: HashMap<u128, usize> = HashMap::new();
    for (_, tab) in live {
        let Some((url, title)) = tab.shown() else {
            continue;
        };
        if !["http://", "https://", "file://"]
            .iter()
            .any(|s| url.starts_with(s))
        {
            continue;
        }
        let page = Bookmark::page(title, url);
        if tab.pinned {
            pinned.push(page);
        } else if let Some(group) = tab.group {
            let at = *folders.entry(group).or_insert_with(|| {
                let (title, color) = groups.remove(&group).unwrap_or_default();
                let color = usize::try_from(color).unwrap_or(0).min(COLORS.len() - 1);
                open.push(Bookmark {
                    color: Some(COLORS[color].to_owned()),
                    ..Bookmark::folder(&title, Vec::new())
                });
                open.len() - 1
            });
            open[at].children.push(page);
        } else {
            open.push(page);
        }
    }
    Ok((pinned, open))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::tests::{Folder, fuzz};

    /// Writes a session as Chromium's session_service_commands.cc lays it out.
    struct Log(Vec<u8>);

    impl Default for Log {
        fn default() -> Self {
            Self([b"SNSS".as_slice(), &3_i32.to_le_bytes()].concat())
        }
    }

    impl Log {
        fn command(&mut self, id: u8, payload: &[u8]) {
            let size = u16::try_from(payload.len() + 1).unwrap();
            self.0.extend(size.to_le_bytes());
            self.0.push(id);
            self.0.extend(payload);
        }

        fn ints(&mut self, id: u8, values: &[i32]) {
            let payload: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
            self.command(id, &payload);
        }

        fn tab(&mut self, window: i32, tab: i32, index: i32, entries: &[(&str, &str)], at: i32) {
            self.ints(0, &[window, tab]);
            self.ints(2, &[tab, index]);
            for (entry, (url, title)) in (0..).zip(entries) {
                let mut pickle = vec![0; 4];
                pickle.extend([tab, entry].iter().flat_map(|v: &i32| v.to_le_bytes()));
                string(&mut pickle, url.as_bytes(), 1);
                let title: Vec<u8> = title.encode_utf16().flat_map(u16::to_le_bytes).collect();
                string(&mut pickle, &title, 2);
                string(&mut pickle, b"state", 1);
                self.command(6, &pickle);
            }
            self.ints(7, &[tab, at]);
        }
    }

    fn string(out: &mut Vec<u8>, bytes: &[u8], unit: usize) {
        out.extend(i32::try_from(bytes.len() / unit).unwrap().to_le_bytes());
        out.extend(bytes);
        out.resize(out.len().next_multiple_of(4), 0);
    }

    #[test]
    fn a_session_gives_each_live_tabs_current_page_by_window_then_place() {
        let mut log = Log::default();
        log.ints(9, &[7, 0]);
        log.tab(7, 1, 1, &[("https://a.example/", "A")], 0);
        let visited = [
            ("https://old.example/", "Old"),
            ("https://b.example/", "B"),
            ("https://next.example/", "Next"),
        ];
        log.tab(7, 2, 0, &visited, 1);
        log.tab(7, 3, 2, &[("chrome://newtab/", "New Tab")], 0);
        log.tab(7, 5, 4, &[("https://closed.example/", "Closed")], 0);
        log.ints(16, &[5, 0]);
        // Its first entry goes, then the last one.
        log.tab(8, 6, 0, &visited, 1);
        log.ints(11, &[6, 1]);
        log.ints(5, &[6, 1]);
        log.tab(9, 7, 0, &[("https://closed-window.example/", "W")], 0);
        log.ints(17, &[9, 0]);
        log.ints(9, &[10, 1]);
        log.tab(10, 8, 0, &[("https://popup.example/", "Popup")], 0);
        let (pinned, open) = tabs(&log.0).unwrap();
        assert!(pinned.is_empty());
        let urls: Vec<_> = open.iter().map(|tab| tab.url.as_deref().unwrap()).collect();
        assert_eq!(
            urls,
            [
                "https://b.example/",
                "https://a.example/",
                "https://b.example/"
            ]
        );
    }

    #[test]
    fn pins_stay_apart_and_a_group_is_a_folder_with_its_color() {
        let (pinned, open) = tabs(include_bytes!("../../fuzz/corpus/session/Session")).unwrap();
        assert_eq!(pinned, [Bookmark::page("Mail", "https://mail.example/")]);
        let group = Bookmark {
            color: Some("#5b7cff".into()),
            ..Bookmark::folder(
                "Work",
                vec![
                    Bookmark::page("Caf\u{e9} \u{1F600}", "https://docs.example/"),
                    Bookmark::page("Sheets", "https://sheets.example/"),
                ],
            )
        };
        assert_eq!(
            open,
            [group, Bookmark::page("News", "https://news.example/")]
        );
    }

    #[test]
    fn a_session_cut_short_gives_what_was_read_and_another_file_is_an_error() {
        let mut log = Log::default();
        log.tab(1, 1, 0, &[("https://a.example/", "A")], 0);
        let whole = log.0.len();
        log.tab(1, 2, 1, &[("https://b.example/", "B")], 0);
        for cut in whole..log.0.len() {
            let (_, open) = tabs(&log.0[..cut]).unwrap();
            assert_eq!(open[0].url.as_deref(), Some("https://a.example/"), "{cut}");
        }
        assert!(tabs(b"SNS").is_err() && tabs(br#"{"roots":{}}"#).is_err());
    }

    #[test]
    fn the_newest_session_file_wins_by_number() {
        let folder = Folder::new("session-file");
        assert_eq!(file(&folder.0), None);
        std::fs::write(folder.0.join("Last Session"), b"").unwrap();
        assert_eq!(file(&folder.0), Some(folder.0.join("Last Session")));
        std::fs::create_dir(folder.0.join("Sessions")).unwrap();
        for name in ["Session_9", "Session_10", "Tabs_11"] {
            std::fs::write(folder.0.join("Sessions").join(name), b"").unwrap();
        }
        assert_eq!(file(&folder.0), Some(folder.0.join("Sessions/Session_10")));
    }

    #[test]
    fn a_session_survives_any_bytes() {
        fuzz("session", |bytes| {
            let _ = tabs(bytes);
        });
    }
}
