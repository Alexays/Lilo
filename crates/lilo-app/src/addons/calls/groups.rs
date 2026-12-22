//! `chrome.tabGroups`: a group is a folder of the sidebar, in a color Chrome has.
use super::super::placement::{short, window_id};
use super::{Answer, Caller, Id, NULL, Value, failed, number, object, string};
use lilo_store::tabs::{Folder, Insert, Section, Tabs};

/// Chrome's colors of groups.
const COLORS: [(&str, u32); 9] = [
    ("grey", 0x009a_a0a6),
    ("blue", 0x001a_73e8),
    ("red", 0x00d9_3025),
    ("yellow", 0x00f9_ab00),
    ("green", 0x0018_8038),
    ("pink", 0x00d0_1884),
    ("purple", 0x00a1_42f4),
    ("cyan", 0x0000_7b83),
    ("orange", 0x00fa_903e),
];

/// The color of Chrome's nearest to a folder's, `#rrggbb`.
fn nearest(color: &str) -> &'static str {
    let Ok(color) = u32::from_str_radix(color.trim_start_matches('#'), 16) else {
        return "grey";
    };
    let far = |other: u32| {
        let apart = |shift: u32| ((color >> shift) & 255).abs_diff((other >> shift) & 255);
        [0, 8, 16]
            .map(|shift| apart(shift).pow(2))
            .iter()
            .sum::<u32>()
    };
    let near = COLORS.iter().min_by_key(|(_, other)| far(*other));
    near.map_or("grey", |(name, _)| name)
}

/// Whether `text` is as `pattern` says, whose `*` stands for any text and `?` for any character.
fn like(pattern: &[char], text: &[char]) -> bool {
    match pattern {
        [] => text.is_empty(),
        ['*', rest @ ..] => (0..=text.len()).any(|at| like(rest, &text[at..])),
        [first, rest @ ..] => text
            .split_first()
            .is_some_and(|(c, text)| (c == first || *first == '?') && like(rest, text)),
    }
}

/// The folder that is `tab`'s group.
pub(in crate::addons) fn group_of(tabs: &Tabs, tab: Id) -> Option<Id> {
    let folder = tabs.node(tab)?.parent?;
    let split = &tabs.node(folder)?.folder()?.split;
    split.is_none().then_some(folder)
}

/// The groups of `space`, but those the user locked, in the sidebar's order.
fn groups(tabs: &Tabs, space: Id) -> Vec<Id> {
    let mut found = Vec::new();
    let sections = [Section::Pinned, Section::Unpinned].iter().rev();
    let roots = sections.flat_map(|&section| tabs.children(space, None, section).iter().rev());
    let mut left: Vec<Id> = roots.copied().collect();
    while let Some(id) = left.pop() {
        let folder = tabs.node(id).and_then(|node| node.folder());
        let Some(folder) = folder.filter(|folder| folder.split.is_none()) else {
            continue;
        };
        if folder.lock.is_none() || folder.unlocked {
            left.extend(folder.children.iter().rev());
            found.push(id);
        }
    }
    found
}

fn described(tabs: &Tabs, space: Id, id: Id) -> Option<Value<'static>> {
    let folder = tabs.node(id)?.folder()?;
    Some(object(vec![
        ("id", Value::Int(short(id))),
        ("collapsed", Value::Bool(folder.collapsed)),
        ("color", string(nearest(&folder.color))),
        ("title", string(&folder.name)),
        ("windowId", Value::Int(window_id(space))),
        ("shared", Value::Bool(false)),
    ]))
}

impl Caller<'_> {
    /// The groups of the session, with their space.
    pub(super) fn listed_groups(&self) -> Vec<(Id, Id, Value<'static>)> {
        let spaces = self.spaces();
        self.profile.core.with_tabs(|tabs| {
            let all = spaces.iter().flat_map(|&space| {
                let own = groups(tabs, space).into_iter();
                own.filter_map(move |id| Some((id, space, described(tabs, space, id)?)))
            });
            all.collect()
        })
    }

    fn group(&self, named: Option<&Value<'_>>) -> Result<(Id, Id, Value<'static>), String> {
        let wanted = number(named).unwrap_or(-1);
        let mut listed = self.listed_groups().into_iter();
        let found = listed.find(|&(id, ..)| short(id) == wanted);
        found.ok_or_else(|| format!("No group with id: {wanted}."))
    }

    pub(super) fn groups(&self, method: &str, args: &[Value<'_>]) -> Answer {
        let first = args.first().unwrap_or(&Value::Null);
        match method {
            // A place among a window's tabs is none among the sections and folders of the sidebar.
            "tabGroups.get" | "tabGroups.move" => Ok(Some(self.group(args.first())?.2.to_string())),
            "tabGroups.query" => {
                let window = first.get("windowId").filter(|id| **id != Value::Null);
                let window = window
                    .map(|_| self.space(first.get("windowId")))
                    .transpose()?;
                let title = first.get("title").and_then(Value::as_str);
                let title: Option<Vec<char>> = title.map(|title| title.chars().collect());
                let mut found = self.listed_groups();
                found.retain(|(_, space, group)| {
                    let same = |key| {
                        let wanted = first.get(key).filter(|wanted| **wanted != Value::Null);
                        wanted.is_none_or(|wanted| group.get(key) == Some(wanted))
                    };
                    let named = group
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let named: Vec<char> = named.chars().collect();
                    window.is_none_or(|window| window == *space)
                        && ["collapsed", "color", "shared"].iter().all(|key| same(key))
                        && title.as_ref().is_none_or(|title| like(title, &named))
                });
                let found = found.into_iter().map(|(.., group)| group).collect();
                Ok(Some(Value::Array(found).to_string()))
            }
            "tabGroups.update" => {
                let (id, ..) = self.group(args.first())?;
                let changes = args.get(1).unwrap_or(&Value::Null);
                let text = |key| changes.get(key).and_then(Value::as_str);
                let color = text("color").map(|name| {
                    let known = COLORS.iter().find(|(known, _)| *known == name);
                    known.ok_or_else(|| format!("Invalid color: {name}."))
                });
                let color = color.transpose()?;
                let edited = self.profile.core.edit_tabs(|tabs, _| {
                    tabs.edit_folder(id, |folder| {
                        if let Some(name) = text("title") {
                            folder.name = name.into();
                        }
                        if let Some((_, color)) = color {
                            folder.color = format!("#{color:06x}").into();
                        }
                        if let Some(Value::Bool(on)) = changes.get("collapsed") {
                            folder.collapsed = *on;
                        }
                    })
                });
                edited.map_err(failed)?;
                Ok(Some(self.group(args.first())?.2.to_string()))
            }
            _ => Err(format!("{method} is not available")),
        }
    }

    /// `tabs.group` and `tabs.ungroup`. As in Chrome, a group goes with its last tab.
    pub(super) fn regroup(&self, method: &str, first: &Value<'_>) -> Answer {
        let grouping = method == "tabs.group";
        let ids = if grouping {
            first.get("tabIds").unwrap_or(&Value::Null)
        } else {
            first
        };
        let ids = ids.as_array().unwrap_or_else(|| std::slice::from_ref(ids));
        let held = ids
            .iter()
            .map(|id| self.tab(Some(id).filter(|id| **id != Value::Null)));
        let held = held.collect::<Result<Vec<_>, _>>()?;
        let Some(&(tab, space)) = held.first() else {
            return Err("No tabs to group".into());
        };
        let into = first.get("groupId").filter(|_| grouping);
        let into = into.map(|_| self.group(first.get("groupId"))).transpose()?;
        let made_in = first
            .get("createProperties")
            .and_then(|made| made.get("windowId"));
        let made_in = made_in.map(|window| self.space(Some(window))).transpose()?;
        let mut others = held.iter().map(|(_, space)| *space);
        let elsewhere = into.as_ref().map(|(_, space, _)| *space).or(made_in);
        if grouping
            && (others.any(|other| other != space) || elsewhere.is_some_and(|to| to != space))
        {
            return Err("Tabs must be in the window of their group".into());
        }
        let group = self.profile.core.edit_tabs(|tabs, now| {
            let last = Insert::Index(usize::MAX);
            let left: Vec<_> = held
                .iter()
                .filter_map(|(id, _)| group_of(tabs, *id))
                .collect();
            let group = match &into {
                Some((id, ..)) => Some(*id),
                None if grouping => {
                    let (id, folder) = (
                        tabs.fresh_id(),
                        Folder {
                            color: "#9aa0a6".into(),
                            ..Folder::default()
                        },
                    );
                    let loose = tabs.node(tab).is_some_and(|node| {
                        node.section == Section::Unpinned && node.parent.is_none()
                    });
                    let at = loose.then(|| tabs.index_of(tab));
                    tabs.create_folder(space, id, folder, Section::Unpinned, None)?;
                    if let Some(at) = at {
                        tabs.move_item(id, None, Section::Unpinned, Insert::Index(at), now)?;
                    }
                    Some(id)
                }
                None => None,
            };
            let section = group.and_then(|id| tabs.node(id)).map(|node| node.section);
            for &(id, _) in &held {
                if grouping || group_of(tabs, id).is_some() {
                    tabs.move_item(id, group, section.unwrap_or(Section::Unpinned), last, now)?;
                }
            }
            for id in left {
                let folder = tabs.node(id).and_then(|node| node.folder());
                if folder.is_some_and(|folder| folder.children.is_empty()) && group != Some(id) {
                    tabs.delete_folder(id, false, now)?;
                }
            }
            Ok(group)
        });
        let group = group.map_err(failed)?;
        Ok(Some(
            group.map_or_else(|| NULL.into(), |id| short(id).to_string()),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_has_the_nearest_of_chrome_s_colors() {
        for (color, name) in [
            ("#5865f2", "blue"),
            ("#ff0000", "red"),
            ("#9aa0a6", "grey"),
            ("none", "grey"),
        ] {
            assert_eq!(nearest(color), name, "{color}");
        }
    }

    #[test]
    fn a_title_is_asked_for_by_pattern() {
        let matches = |pattern: &str, text: &str| {
            let chars = |text: &str| text.chars().collect::<Vec<_>>();
            like(&chars(pattern), &chars(text))
        };
        assert!(matches("W*k", "Work") && matches("W?rk", "Work"));
        assert!(matches("", "") && matches("*", ""));
        assert!(!matches("Wor", "Work") && !matches("work", "Work"));
    }
}
