//! Arc's `StorableSidebar.json`: its spaces, their pinned and open tabs, and the favorites, each owned by a profile.

use std::collections::HashMap;
use std::io;

use stitch_sdk::json::{self, Value};

use super::{Bookmark, MAX_DEPTH, Reply, Request, Space, malformed};

/// A tree under construction: taking an item out as it is placed ends a cycle and a repeat alike.
struct Items<'v>(HashMap<&'v str, &'v Value<'v>>);

impl Items<'_> {
    fn children(&mut self, id: &str, depth: usize) -> Vec<Bookmark> {
        let children = self.0.remove(id).and_then(|item| item.get("childrenIds"));
        children
            .and_then(Value::as_array)
            .unwrap_or_default()
            .iter()
            .filter_map(Value::as_str)
            .filter_map(|child| self.node(child, depth))
            .collect()
    }

    fn node(&mut self, id: &str, depth: usize) -> Option<Bookmark> {
        let item = *self.0.get(id)?;
        let data = item.get("data")?;
        let title = item.get("title").and_then(Value::as_str);
        if let Some(tab) = data.get("tab") {
            let url = tab.get("savedURL").and_then(Value::as_str)?;
            let title = title.or_else(|| tab.get("savedTitle").and_then(Value::as_str));
            return url
                .starts_with("http")
                .then(|| Bookmark::page(title.unwrap_or_default(), url));
        }
        let split = data.get("splitView").map(|split| {
            split.get("layoutOrientation").and_then(Value::as_str) == Some("vertical")
        });
        if depth >= MAX_DEPTH || split.is_none() && data.get("list").is_none() {
            return None;
        }
        Some(Bookmark {
            split,
            ..Bookmark::folder(title.unwrap_or_default(), self.children(id, depth + 1))
        })
    }
}

/// The favorites and the spaces `profile` owns, `profiles` being every one of Arc's.
pub fn sidebar(
    bytes: &[u8],
    profile: &str,
    profiles: &[&str],
) -> io::Result<(Vec<Bookmark>, Vec<Space>)> {
    let root = json::parse(bytes).map_err(|_| malformed("StorableSidebar.json"))?;
    let main = root
        .get("sidebar")
        .and_then(|sidebar| sidebar.get("containers"))
        .and_then(Value::as_array)
        .unwrap_or_default()
        .iter()
        .find(|container| container.get("spaces").is_some())
        .ok_or_else(|| malformed("StorableSidebar.json"))?;
    let mut items = Items(HashMap::new());
    for item in main
        .get("items")
        .and_then(Value::as_array)
        .unwrap_or_default()
    {
        if let Some(id) = item.get("id").and_then(Value::as_str) {
            items.0.entry(id).or_insert(item);
        }
    }
    // `{"default": true}`, or a folder under `User Data`; one that is no profile's falls to the first.
    let owns = |key: Option<&Value<'_>>| {
        let owner = key
            .and_then(|key| {
                key.get("custom")?
                    .get("_0")?
                    .get("directoryBasename")?
                    .as_str()
            })
            .unwrap_or("Default");
        owner == profile || !profiles.contains(&owner) && profiles.first() == Some(&profile)
    };

    // Profile keys and container ids alternate: a container belongs to the key before it.
    let mut favorites = Vec::new();
    let mut owner = None;
    for entry in main
        .get("topAppsContainerIDs")
        .and_then(Value::as_array)
        .unwrap_or_default()
    {
        match entry.as_str() {
            Some(id) if owns(owner) => favorites.extend(items.children(id, 0)),
            Some(_) => {}
            None => owner = Some(entry),
        }
    }

    let mut names: HashMap<&str, usize> = HashMap::new();
    let mut spaces = Vec::new();
    for space in main
        .get("spaces")
        .and_then(Value::as_array)
        .unwrap_or_default()
    {
        if space.as_object().is_none() || !owns(space.get("profile")) {
            continue;
        }
        let containers = space
            .get("containerIDs")
            .and_then(Value::as_array)
            .unwrap_or_default();
        let mut container = |label| {
            let at = containers.iter().position(|id| id.as_str() == Some(label));
            at.and_then(|at| containers.get(at + 1)?.as_str())
                .map(|id| items.children(id, 0))
                .unwrap_or_default()
        };
        let (pinned, unpinned) = (container("pinned"), container("unpinned"));
        let info = space.get("customInfo");
        let icon = info.and_then(|info| info.get("iconType"));
        // Older files keep only the emoji's code point.
        let icon = icon.and_then(|icon| match icon.get("emoji_v2").and_then(Value::as_str) {
            Some(emoji) => Some(emoji.to_owned()),
            None => {
                char::from_u32(u32::try_from(icon.get("emoji")?.as_i64()?).ok()?).map(String::from)
            }
        });
        let tone = info.and_then(|info| {
            info.get("windowTheme")?
                .get("primaryColorPalette")?
                .get("midTone")
        });
        // Extended sRGB components can leave 0...1.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to a byte"
        )]
        let part = |key| {
            let part = tone?.get(key)?.as_f64()?;
            Some((part.clamp(0.0, 1.0) * 255.0) as u8)
        };
        let color = part("red").zip(part("green")).zip(part("blue"));
        // A rerun finds a space by its name: a repeated one gets the same number each time.
        let title = space.get("title").and_then(Value::as_str).unwrap_or("Arc");
        let count = names.entry(title).or_default();
        *count += 1;
        spaces.push(Space {
            name: if *count == 1 {
                title.to_owned()
            } else {
                format!("{title} {count}")
            },
            icon,
            color: color.map(|((red, green), blue)| format!("#{red:02x}{green:02x}{blue:02x}")),
            pinned,
            unpinned,
        });
    }
    Ok((favorites, spaces))
}

/// `{"dir", "profile", "profiles"}`: the tabs of a profile, from the folder of `StorableSidebar.json`.
pub fn read(payload: &Value<'_>) -> Vec<u8> {
    let mut reply = Reply::default();
    let profile = payload.get("profile").and_then(Value::as_str);
    let profiles: Vec<&str> = payload
        .get("profiles")
        .and_then(Value::as_array)
        .unwrap_or_default()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    reply.attempt(
        "tabs",
        || {
            let path = Request::new(payload).dir.join("StorableSidebar.json");
            sidebar(
                &std::fs::read(path)?,
                profile.unwrap_or_default(),
                &profiles,
            )
        },
        |reply, (favorites, spaces)| {
            reply.bookmarks("favorites", &favorites);
            reply.spaces(&spaces);
        },
    );
    reply.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::tests::fuzz;

    const SIDEBAR: &[u8] = include_bytes!("../../fuzz/corpus/arc/sidebar.json");

    #[test]
    fn a_profile_gets_its_favorites_and_spaces_with_folders_and_splits() {
        let profiles = ["Default", "Profile 1"];
        let (favorites, spaces) = sidebar(SIDEBAR, "Default", &profiles).unwrap();
        assert_eq!(favorites, [Bookmark::page("Mail", "https://mail.example/")]);
        let split = Bookmark {
            split: Some(true),
            ..Bookmark::folder(
                "",
                vec![
                    Bookmark::page("Left", "https://left.example/"),
                    Bookmark::page("Right", "https://right.example/"),
                ],
            )
        };
        let work = Space {
            name: "Work".into(),
            icon: Some("\u{1F4BC}".into()),
            color: Some("#ff8000".into()),
            pinned: vec![
                Bookmark::folder(
                    "Docs",
                    vec![Bookmark::page("Spec", "https://spec.example/")],
                ),
                Bookmark::page("Board", "https://board.example/"),
            ],
            unpinned: vec![split],
        };
        // The third space's owner is no known profile: it falls to the first.
        let again = Space {
            name: "Work 2".into(),
            icon: Some("\u{1F33F}".into()),
            ..Space::default()
        };
        assert_eq!(spaces, [work, again]);

        let (favorites, spaces) = sidebar(SIDEBAR, "Profile 1", &profiles).unwrap();
        assert_eq!(favorites, [Bookmark::page("Chat", "https://chat.example/")]);
        let names: Vec<_> = spaces.iter().map(|space| space.name.as_str()).collect();
        assert_eq!(names, ["Home"]);
    }

    #[test]
    fn a_sidebar_survives_any_bytes_and_an_unknown_shape_is_an_error() {
        assert!(
            sidebar(
                br#"{"sidebar":{"containers":[{"global":{}}]}}"#,
                "Default",
                &[]
            )
            .is_err()
        );
        fuzz("arc", |bytes| {
            let _ = sidebar(bytes, "Default", &["Default"]);
        });
    }
}
