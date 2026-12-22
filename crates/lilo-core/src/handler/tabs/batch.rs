use super::{
    Favicons, Field, HashSet, Id, List, PoisonError, Section, Tabs, io, json, site_host, time,
    write_id, write_ids,
};
use crate::{
    chrome,
    handler::{Core, Opening, app::HOUR, conversations, runtime::GracePeriods},
    page,
};
use lilo_store::tabs::{Closed, RECENTLY_CLOSED, Space, Tab};
use std::io::Write as _;

fn kept(url: &str) -> bool {
    page::opens(url) && url != "about:blank"
}

/// Whether closing `tab` leaves something to reopen.
fn returns(tab: &Tab) -> bool {
    matches!(tab.get(Field::Kind), Some("terminal" | "agent"))
        || tab.get(Field::Url).is_some_and(kept)
}

fn undo(tab: &Tab, count: usize, archived: &[Id]) -> Vec<u8> {
    let title = tab
        .get(Field::Title)
        .filter(|title| !title.is_empty())
        .or_else(|| tab.get(Field::Url));
    let mut out = br#"{"event":"tabClosedUndoable","title":"#.to_vec();
    json::string(&mut out, title.unwrap_or_default());
    if count > 1 {
        let _ = write!(out, ",\"count\":{count}");
    }
    if !archived.is_empty() {
        out.extend_from_slice(br#","archivedIds":"#);
        write_ids(&mut out, archived);
    }
    out.push(b'}');
    out
}

/// Tabs under the space they were in.
pub type BySpace = Vec<(Id, Vec<Id>)>;

impl Core {
    pub fn close_tabs(
        &self,
        window: u64,
        ids: impl IntoIterator<Item = Id>,
    ) -> io::Result<Option<(Id, Vec<Id>)>> {
        let mut notice = None;
        let mut count = 0;
        let result = self.edit_tabs(|tabs, now| {
            let Some(space) = tabs.shown_space(window) else {
                return Ok(None);
            };
            let mut closed = Vec::new();
            let ids: Vec<Id> = ids
                .into_iter()
                .flat_map(|id| conversations::closing(tabs, id))
                .collect();
            for id in ids {
                let Some(node) = tabs
                    .node(id)
                    .filter(|n| n.space == space && n.open_tab() && !tabs.locked(id))
                else {
                    continue;
                };
                let live = page::live(id);
                let state = live.as_ref().and_then(|p| p.view.state().ok());
                let current = live
                    .as_ref()
                    .zip(state.as_ref())
                    .and_then(|(p, s)| p.committed(s));
                let url = current
                    .map(|(url, _)| url)
                    .or_else(|| node.tab()?.get(Field::Url));
                let record = node.section == Section::Unpinned
                    && (url.is_some_and(kept) || node.tab().is_some_and(returns));
                let runtime = self.runtime();
                let branch = runtime.git_branch(id).map(str::to_owned);
                drop(runtime);
                let mut fields = Vec::new();
                if let Some((url, title)) = current {
                    fields.extend([(Field::Url, Some(url)), (Field::Title, Some(title))]);
                }
                if branch.is_some() {
                    fields.push((Field::GitBranch, branch.as_deref()));
                }
                tabs.close(id, record, &fields, now)?;
                count += usize::from(record);
                closed.push(id);
            }
            if count > 0
                && let Some(last) = tabs
                    .recently_closed()
                    .next_back()
                    .and_then(|entry| entry.tabs.last())
            {
                notice = Some(undo(&last.tab, count.min(RECENTLY_CLOSED), &[]));
            }
            Ok(Some((space, closed)))
        })?;
        if let Some(message) = notice {
            chrome::send(window, &message);
        }
        Ok(result)
    }

    pub fn archive_idle(
        &self,
        window: u64,
        preview: Option<Id>,
    ) -> io::Result<Option<(Id, Vec<Id>)>> {
        let mut notice = None;
        let result = self.edit_tabs(|tabs, now| {
            let Some(space) = tabs.shown_space(window) else {
                return Ok(None);
            };
            let excluded = tabs
                .shown()
                .filter(|&(_, s)| s == space)
                .filter_map(|(w, s)| tabs.active(w, s))
                .chain(preview)
                .collect();
            let mut ids = tabs.archive_candidates(space, None, &excluded);
            self.keep_busy(&mut ids, now);
            if ids.is_empty() {
                return Ok(None);
            }
            let archived = tabs.archive_tabs(space, &ids, true, now);
            let retained = &archived[archived
                .len()
                .saturating_sub(lilo_store::tabs::ARCHIVE_PER_SPACE)..];
            if !retained.is_empty()
                && let Some(last) = tabs.archived().last()
            {
                notice = Some(undo(&last.tab, retained.len(), retained));
            }
            Ok(Some((space, archived)))
        })?;
        if let Some(message) = notice {
            chrome::send(window, &message);
        }
        Ok(result)
    }

    /// Takes the tabs that may not go from `ids`.
    fn keep_busy(&self, ids: &mut Vec<Id>, now: i64) {
        let runtime = self.runtime();
        ids.retain(|&id| {
            !runtime.get(id).is_some_and(|r| {
                r.has_popup
                    || r.is_protected(false, None, now as f64, &GracePeriods::default(), false)
            })
        });
        drop(runtime);
        ids.retain(|&id| page::view(id).is_none_or(|v| v.state().is_ok_and(|s| !s.loading())));
    }

    /// Archives the tabs left for longer than their space keeps them, but those on screen or in `seen`, and forgets
    /// the archived ones of long ago. Returns them by space, and when the next one is due.
    pub fn archive_left(&self, seen: &[Id]) -> io::Result<(BySpace, Option<i64>)> {
        self.edit_tabs(|tabs, now| {
            tabs.expire_archive(now);
            let kept = |(id, space): (Id, &Space)| {
                let kept = space.props.archive_after_hours.saturating_mul(HOUR);
                (kept > 0 && !space.props.private).then_some((id, kept))
            };
            let spaces: Vec<(Id, i64)> = tabs.spaces().filter_map(kept).collect();
            let shown = tabs.shown().filter_map(|(w, s)| tabs.active(w, s));
            let excluded = shown.chain(seen.iter().copied()).collect();
            let (mut gone, mut next) = (Vec::new(), None);
            for (space, kept) in spaces {
                let due = |tabs: &Tabs, id| tabs.node(id)?.viewed_at.map(|at| at + kept);
                let mut ids = tabs.archive_candidates(space, Some(i64::MAX), &excluded);
                let later = ids.iter().filter_map(|&id| due(tabs, id));
                next = later.filter(|&at| at > now).chain(next).min();
                ids.retain(|&id| due(tabs, id).is_some_and(|at| at <= now));
                self.keep_busy(&mut ids, now);
                if !ids.is_empty() {
                    gone.push((space, tabs.archive_tabs(space, &ids, false, now)));
                }
            }
            Ok((gone, next))
        })
    }

    pub fn restore_archived(&self, window: u64, ids: &[Id]) -> io::Result<bool> {
        self.edit_tabs(|tabs, now| {
            let Some(space) = tabs.shown_space(window) else {
                return Ok(false);
            };
            let allowed: HashSet<_> = tabs
                .archived()
                .iter()
                .filter(|e| e.space == space)
                .map(|e| e.id)
                .collect();
            let ids: Vec<_> = ids
                .iter()
                .copied()
                .filter(|id| allowed.contains(id))
                .collect();
            let restored = tabs.restore_archived(&ids, now);
            let [tab] = restored.as_slice() else {
                return Ok(false);
            };
            tabs.activate(window, space, tab.id, now)?;
            Ok(true)
        })
    }

    pub fn clear_archive(&self, window: u64) -> io::Result<()> {
        self.edit_tabs(|tabs, _| {
            if let Some(space) = tabs.shown_space(window) {
                tabs.clear_archive(space);
            }
            Ok(())
        })
    }

    pub fn archived_tabs(&self, window: u64) -> Vec<u8> {
        self.with_tabs(|tabs| {
            let Some(space) = tabs.shown_space(window) else {
                return br#"{"event":"archivedTabs","tabs":[],"favicons":{}}"#.to_vec();
            };
            state(
                tabs,
                &mut self.favicons.lock().unwrap_or_else(PoisonError::into_inner),
                window,
                space,
            )
        })
    }

    /// What the window can reopen, the last closed first: the tabs of its space, and the other windows.
    pub fn closed_entries(&self, window: u64) -> Vec<(u64, String)> {
        self.with_tabs(|tabs| {
            reopenable(tabs, window)
                .map(|(closed, _)| {
                    let title = match (&closed.window, closed.tabs.first()) {
                        (Some((space, _)), _) => {
                            tabs.space(*space).map(|s| s.props.name.to_string())
                        }
                        (None, Some(tab)) => {
                            let url = tab.tab.get(Field::Url).filter(|url| kept(url));
                            let title = || tab.tab.get(Field::Title).map(str::to_owned);
                            url.map(short).or_else(title)
                        }
                        (None, None) => None,
                    };
                    (closed.id, title.unwrap_or_default())
                })
                .collect()
        })
    }

    /// Reopens `entry`, or what closed last: a tab of the window's space, in it, or another window, for the app to open.
    pub fn restore_closed(&self, window: u64, entry: Option<u64>) -> io::Result<Option<Reopened>> {
        self.edit_tabs(|tabs, now| {
            let found = reopenable(tabs, window)
                .find(|(closed, _)| entry.is_none_or(|entry| closed.id == entry))
                .map(|(closed, reopened)| (closed.id, reopened));
            let Some((entry, reopened)) = found else {
                return Ok(None);
            };
            conversations::make_room(tabs, entry)?;
            tabs.reopen(entry, None, Some(window), now)?;
            Ok(Some(reopened))
        })
    }
}

/// A page's address as menus show it, without its scheme or query.
fn short(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    rest.trim_end_matches('/').to_owned()
}

fn reopenable(tabs: &Tabs, window: u64) -> impl Iterator<Item = (&Closed, Reopened)> {
    let shown = tabs.shown_space(window);
    let public = |id| tabs.space(id).is_some_and(|s| !s.props.private);
    let closed = tabs.recently_closed().rev();
    closed.filter_map(move |closed| {
        if let Some((space, tab)) = closed.window {
            let opening = tab.map_or(Opening::Space(space), |tab| Opening::Tab(space, tab));
            return (public(space) && shown.is_some_and(public))
                .then_some((closed, Reopened::Window(opening)));
        }
        let [tab] = closed.tabs.as_slice() else {
            return None;
        };
        (Some(tab.space) == shown
            && tab.section == Section::Unpinned
            && returns(&tab.tab)
            && tabs.node(tab.id).is_none())
        .then_some((closed, Reopened::Tab))
    })
}

/// What came back from the recently closed.
#[derive(Clone, Copy, Debug)]
pub enum Reopened {
    Tab,
    Window(Opening),
}

pub(super) fn state(tabs: &Tabs, favicons: &mut Favicons, window: u64, space: Id) -> Vec<u8> {
    let mut out = Vec::new();
    let partition = crate::handler::sidebar::partition(tabs, space);
    snapshot(
        &mut out,
        tabs,
        favicons,
        space,
        Some(window),
        partition.as_deref(),
    );
    out
}

pub(super) fn snapshot(
    out: &mut Vec<u8>,
    tabs: &Tabs,
    favicons: &mut Favicons,
    space: Id,
    window: Option<u64>,
    partition: Option<&str>,
) {
    out.extend_from_slice(b"{\"event\":\"archivedTabs\",\"tabs\":[");
    let mut sites = Vec::new();
    for entry in tabs
        .archived()
        .iter()
        .rev()
        .filter(|entry| entry.space == space)
    {
        if !sites.is_empty() {
            out.push(b',');
        }
        let url = entry.tab.get(Field::Url).unwrap_or_default();
        out.extend_from_slice(b"{\"id\":");
        write_id(out, entry.id);
        out.extend_from_slice(b",\"url\":");
        json::string(out, url);
        out.extend_from_slice(b",\"title\":");
        json::string(out, entry.tab.get(Field::Title).unwrap_or_default());
        out.extend_from_slice(b",\"archivedAt\":");
        time(out, entry.at);
        out.push(b'}');
        sites.push(site_host(url));
    }
    out.extend_from_slice(b"],\"favicons\":");
    favicons.join(
        out,
        window,
        List::ArchivedTabs,
        partition,
        sites.iter().map(String::as_str),
    );
    out.push(b'}');
}
