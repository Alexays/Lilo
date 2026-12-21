use super::{Core, Field, Id, Section, Tab, Tabs, Value, fresh, io, parse_id, text};
use lilo_store::tabs::MAX_PANES;

pub(super) fn create(
    tabs: &mut Tabs,
    space: Id,
    url: &str,
    select: Option<u64>,
    now: i64,
) -> io::Result<Id> {
    let mut tab = Tab::default();
    tab.set(Field::Url, Some(url));
    let id = fresh(tabs);
    tabs.create_tab(space, id, tab, Section::Unpinned, select, now)?;
    Ok(id)
}

fn leave(
    tabs: &mut Tabs,
    window: u64,
    space: Id,
    active: Id,
    id: Id,
    now: i64,
) -> io::Result<bool> {
    let Some((_, layout)) = tabs.split_of(id) else {
        return Ok(false);
    };
    if id == active {
        let panes = layout.panes();
        let Some(at) = panes.iter().position(|&pane| pane == id) else {
            return Ok(false);
        };
        let next = panes.get(at + 1).or_else(|| panes[..at].last());
        if let Some(&next) = next {
            tabs.activate(window, space, next, now)?;
        }
    }
    tabs.unsplit(id, now)?;
    Ok(true)
}

impl Core {
    pub fn split_command(
        &self,
        window: u64,
        action: &str,
        payload: &Value<'_>,
    ) -> io::Result<bool> {
        self.edit_tabs(|tabs, now| {
            let Some(space) = tabs.shown_space(window) else {
                return Ok(false);
            };
            let Some(active) = tabs.active(window, space) else {
                return Ok(false);
            };
            let valid = |id: &Id| {
                tabs.node(*id)
                    .is_some_and(|n| n.space == space && n.open_tab())
                    && !tabs.locked(*id)
            };
            let parse = |key| text(payload, key).and_then(parse_id).filter(valid);
            let source = parse("tabId");
            if action == "unsplitTab" {
                return source.map_or(Ok(false), |id| leave(tabs, window, space, active, id, now));
            }
            if action == "closeSplitView" {
                let Some((folder, _)) = tabs.split_of(active) else {
                    return Ok(false);
                };
                tabs.delete_folder(folder, false, now)?;
                return Ok(true);
            }
            let target = if payload.get("targetTabId").is_some() {
                parse("targetTabId")
            } else {
                Some(active).filter(valid)
            };
            let Some(target) = target else {
                return Ok(false);
            };
            let side = if action == "newSplitView" {
                "right"
            } else {
                text(payload, "side").unwrap_or_default()
            };
            if !matches!(side, "left" | "right" | "top" | "bottom" | "replace") {
                return Ok(false);
            }
            let group = tabs.split_of(target);
            if side == "replace"
                && group.is_none_or(|(id, _)| tabs.split_of(active).is_none_or(|(a, _)| a != id))
            {
                return Ok(false);
            }
            let url = match action {
                "splitTab"
                    if source.is_some_and(|id| {
                        id != target
                            && tabs
                                .node(id)
                                .is_some_and(|n| n.section != Section::Bookmarked)
                    }) =>
                {
                    None
                }
                "newSplitView" => Some(""),
                "splitURL" => {
                    let Some(url) = text(payload, "url")
                        .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
                    else {
                        return Ok(false);
                    };
                    Some(url)
                }
                _ => return Ok(false),
            };
            if side != "replace"
                && let Some((group, _)) = group
                && let Some(folder) = tabs.node(group).and_then(|n| n.folder())
                && folder.children.len() >= MAX_PANES
                && (url.is_some() || !source.is_some_and(|id| folder.children.contains(&id)))
            {
                return Ok(false);
            }
            let target = if let Some(book) = tabs
                .node(target)
                .filter(|n| n.section == Section::Bookmarked)
            {
                let url = book
                    .tab()
                    .and_then(|t| t.get(Field::Url))
                    .unwrap_or_default()
                    .to_owned();
                create(tabs, space, &url, None, now)?
            } else {
                target
            };
            let id = match url {
                Some(url) => create(tabs, space, url, None, now)?,
                None => source.expect("validated tab"),
            };
            if side == "replace" {
                tabs.replace_pane(target, id, now)?;
            } else {
                tabs.split(
                    id,
                    target,
                    matches!(side, "top" | "bottom"),
                    matches!(side, "left" | "top"),
                    fresh(tabs),
                    now,
                )?;
            }
            tabs.activate(window, space, id, now)?;
            Ok(true)
        })
    }
}
