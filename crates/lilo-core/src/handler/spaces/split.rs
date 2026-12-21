use super::{Core, Field, Id, Section, Tab, Tabs, Value, io, parse_id, text};
use lilo_store::tabs::{Layout, MAX_PANES};

pub(super) fn create(
    tabs: &mut Tabs,
    space: Id,
    url: &str,
    select: Option<u64>,
    now: i64,
) -> io::Result<Id> {
    let mut tab = Tab::default();
    tab.set(Field::Url, Some(url));
    let id = tabs.fresh_id();
    tabs.create_tab(space, id, tab, Section::Unpinned, select, now)?;
    Ok(id)
}

/// The side a move of the active pane goes to.
fn side_of(action: &str) -> Option<&'static str> {
    Some(match action {
        "movePaneLeft" => "left",
        "movePaneRight" => "right",
        "movePaneUp" => "top",
        "movePaneDown" => "bottom",
        _ => return None,
    })
}

/// Each pane with its left, top, right and bottom edges, as shares of the split.
fn frames(layout: &Layout, frame: [f64; 4], out: &mut Vec<(Id, [f64; 4])>) {
    match layout {
        Layout::Pane(id) => out.push((*id, frame)),
        Layout::Split {
            vertical,
            ratio,
            first,
            second,
        } => {
            let axis = usize::from(*vertical);
            let cut = frame[axis] + (frame[axis + 2] - frame[axis]) * ratio;
            let (mut before, mut after) = (frame, frame);
            before[axis + 2] = cut;
            after[axis] = cut;
            frames(first, before, out);
            frames(second, after, out);
        }
    }
}

/// The pane touching `id` on `side`, the top or left one of several.
fn beside(layout: &Layout, id: Id, side: &str) -> Option<Id> {
    const NEAR: f64 = 1e-6;
    let mut panes = Vec::new();
    frames(layout, [0., 0., 1., 1.], &mut panes);
    let (_, own) = *panes.iter().find(|(pane, _)| *pane == id)?;
    let (axis, before) = (
        usize::from(matches!(side, "top" | "bottom")),
        matches!(side, "left" | "top"),
    );
    let cross = 1 - axis;
    let touches = |other: &[f64; 4]| {
        let gap = if before {
            own[axis] - other[axis + 2]
        } else {
            other[axis] - own[axis + 2]
        };
        let shared = own[cross + 2].min(other[cross + 2]) - own[cross].max(other[cross]);
        gap.abs() < NEAR && shared > NEAR
    };
    let found = panes.iter().find(|(_, frame)| touches(frame));
    found.map(|(pane, _)| *pane)
}

impl Core {
    /// The pane the active one trades places with, for one of the pane moves.
    pub fn pane_beside(&self, window: u64, action: &str) -> Option<Id> {
        let side = side_of(action)?;
        self.with_tabs(|tabs| {
            let active = tabs.active(window, tabs.shown_space(window)?)?;
            beside(tabs.split_of(active)?.1, active, side)
        })
    }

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
            if action == "resizeSplit" {
                let ratio = payload.get("ratio").and_then(Value::as_f64);
                return Ok(match (parse("before"), parse("after"), ratio) {
                    (Some(a), Some(b), Some(r)) => tabs.resize_split(active, [a, b], r),
                    _ => false,
                });
            }
            if let Some(side) = side_of(action) {
                let split = tabs.split_of(active);
                let Some(target) = split.and_then(|(_, layout, _)| beside(layout, active, side))
                else {
                    return Ok(false);
                };
                tabs.replace_pane(target, active, now)?;
                return Ok(true);
            }
            let source = parse("tabId");
            if action == "unsplitTab" {
                let Some(id) = source else { return Ok(false) };
                let Some((_, _, panes)) = tabs.split_of(id) else {
                    return Ok(false);
                };
                if id == active
                    && let Some(at) = panes.iter().position(|&pane| pane == id)
                    && let Some(&next) = panes.get(at + 1).or_else(|| panes[..at].last())
                {
                    tabs.activate(window, space, next, now)?;
                }
                tabs.unsplit(id, now)?;
                return Ok(true);
            }
            if action == "closeSplitView" {
                let Some((folder, _, _)) = tabs.split_of(active) else {
                    return Ok(false);
                };
                tabs.delete_folder(folder, false, now)?;
                return Ok(true);
            }
            let target = payload
                .get("targetTabId")
                .map_or(Some(active), |v| v.as_str().and_then(parse_id))
                .filter(valid);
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
            let panes = tabs.split_of(target).map_or(&[][..], |(_, _, ids)| ids);
            if side == "replace" && !panes.contains(&active) {
                return Ok(false);
            }
            let source = source.filter(|&id| {
                action == "splitTab"
                    && id != target
                    && tabs
                        .node(id)
                        .is_some_and(|n| n.section != Section::Bookmarked)
            });
            if side != "replace"
                && panes.len() >= MAX_PANES
                && source.is_none_or(|id| !panes.contains(&id))
            {
                return Ok(false);
            }
            let id = match (action, source) {
                (_, Some(id)) => id,
                ("newSplitView", _) => create(tabs, space, "", None, now)?,
                ("splitURL", _) => {
                    let Some(url) = text(payload, "url")
                        .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
                    else {
                        return Ok(false);
                    };
                    create(tabs, space, url, None, now)?
                }
                _ => return Ok(false),
            };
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
            if side == "replace" {
                tabs.replace_pane(target, id, now)?;
            } else {
                tabs.split(
                    id,
                    target,
                    matches!(side, "top" | "bottom"),
                    matches!(side, "left" | "top"),
                    tabs.fresh_id(),
                    now,
                )?;
            }
            tabs.activate(window, space, id, now)?;
            Ok(true)
        })
    }
}
