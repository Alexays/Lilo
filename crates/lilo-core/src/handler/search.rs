//! Unified CommandBar & Omnibox candidate ranking in `lilo-core`: fuzzy matching (matching
//! `lilo-ui/src/lib/fuzzySearch.ts` with UTF-16 highlight indices), frecency scoring, and
//! single-pass ranking of open tabs, bookmarks, locked folders, and history.

use std::collections::{HashMap, HashSet};

use lilo_store::bookmarks::Bookmarks;
use lilo_store::history::{Entry, History, site_host};
use lilo_store::tabs::{Field, Id, Section, Tabs};
use stitch_sdk::json::{self, Value};

use super::runtime::Overlay;
use super::tabs::{parse_id, write_id};
use super::{RESULTS, number, text, time};

const WEEK_MS: f64 = 7.0 * 86_400_000.0;
/// Fuzzy points per doubling of frecency: reorders close matches without lifting poor ones far.
const FRECENCY_WEIGHT: f64 = 3.0;
const DEFAULT_TAB_LIMIT: usize = 8;
const DEFAULT_BOOKMARK_LIMIT: usize = 8;

/// A fuzzy match result whose `highlights` are UTF-16 code unit indices (matching JS `string[i]`).
#[derive(Debug, Clone, PartialEq)]
pub struct FuzzyMatch {
    pub score: f64,
    pub highlights: Vec<usize>,
}

fn is_word_separator(unit: u16) -> bool {
    u8::try_from(unit)
        .is_ok_and(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | b'-' | b'_' | b'.' | b'/'))
        || char::from_u32(u32::from(unit)).is_some_and(char::is_whitespace)
}

const fn is_subsequence(query: &[u16], target: &[u16], start: usize, end: usize) -> bool {
    let mut qi = 0;
    let mut ti = start;
    while ti < end && qi < query.len() {
        if end - ti < query.len() - qi {
            return false;
        }
        if target[ti] == query[qi] {
            qi += 1;
        }
        ti += 1;
    }
    qi >= query.len()
}

fn find_subslice(haystack: &[u16], needle: &[u16], from: usize, end: usize) -> Option<usize> {
    if needle.is_empty() {
        return Some(from);
    }
    if from + needle.len() > end {
        return None;
    }
    haystack[from..end]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|pos| from + pos)
}

fn match_range(query: &[u16], target: &[u16], start: usize, end: usize) -> Option<FuzzyMatch> {
    let n = query.len();
    if n == 0 {
        return Some(FuzzyMatch {
            score: 1.0,
            highlights: Vec::new(),
        });
    }
    let mut at: Option<usize> = None;
    let mut search_from = start;
    while let Some(i) = find_subslice(target, query, search_from, end) {
        if at.is_none() {
            at = Some(i);
        }
        if i == start || is_word_separator(target[i - 1]) {
            at = Some(i);
            break;
        }
        search_from = i + 1;
    }

    let mut highlights = Vec::with_capacity(n);
    if let Some(pos) = at {
        for qi in 0..n {
            highlights.push(pos + qi);
        }
    } else {
        let mut first = start;
        while first < end
            && (target[first] != query[0]
                || (first > start && !is_word_separator(target[first - 1])))
        {
            first += 1;
        }
        if !is_subsequence(query, target, first, end) {
            return None;
        }
        let mut qi = 0;
        let mut ti = first;
        while ti < end && qi < n {
            if target[ti] == query[qi] {
                highlights.push(ti);
                qi += 1;
            }
            ti += 1;
        }
    }

    let mut score = 0.0;
    let mut consecutive = 0usize;
    for (qi, &ti) in highlights.iter().enumerate() {
        let word_start = ti == start || is_word_separator(target[ti - 1]);
        consecutive = if qi > 0 && highlights[qi - 1] + 1 == ti {
            consecutive + 1
        } else {
            1
        };
        score += (consecutive * 2) as f64;
        if word_start {
            score += 5.0;
        } else if qi > 0 && consecutive == 1 {
            score -= 3.0;
        }
        if ti - start == qi {
            score += 3.0;
        }
    }
    let slack = (end - start).saturating_sub(n) + 1;
    score -= (slack as f64).log2() * 2.0;

    Some(FuzzyMatch { score, highlights })
}

/// In-order match of `query` in `target` (lowercased internally). With `split = Some(idx)` (UTF-16
/// offset of the `' '` separator), fields before and after score apart and the better score wins.
pub fn fuzzy_match(query: &str, target: &str, split: Option<usize>) -> Option<FuzzyMatch> {
    if query.is_empty() {
        return Some(FuzzyMatch {
            score: 1.0,
            highlights: Vec::new(),
        });
    }
    let lower_q = query.to_lowercase();
    let lower_t = target.to_lowercase();
    let q_units: Vec<u16> = lower_q.encode_utf16().collect();
    let t_units: Vec<u16> = lower_t.encode_utf16().collect();
    if !is_subsequence(&q_units, &t_units, 0, t_units.len()) {
        return None;
    }
    let Some(split) = split.filter(|&s| s < t_units.len()) else {
        return match_range(&q_units, &t_units, 0, t_units.len());
    };
    let first = match_range(&q_units, &t_units, 0, split);
    let second = match_range(&q_units, &t_units, split + 1, t_units.len());
    match (first, second) {
        (Some(f), Some(s)) => Some(if f.score >= s.score { f } else { s }),
        (Some(f), None) => Some(f),
        (None, Some(s)) => Some(s),
        (None, None) => {
            for word in lower_q.split_whitespace() {
                let w_units: Vec<u16> = word.encode_utf16().collect();
                let in_first = match_range(&w_units, &t_units, 0, split)
                    .map_or(f64::NEG_INFINITY, |m| m.score);
                let in_second = match_range(&w_units, &t_units, split + 1, t_units.len())
                    .map_or(f64::NEG_INFINITY, |m| m.score);
                if in_first.max(in_second) < 0.0 {
                    return None;
                }
            }
            match_range(&q_units, &t_units, 0, t_units.len())
        }
    }
}

/// Visits divided by one plus weeks since the last visit (matches `commandBarSearch.svelte.ts`).
pub fn frecency_boost(visits: f64, last_at_ms: f64, now_ms: f64) -> f64 {
    let age_weeks = (now_ms - last_at_ms).max(0.0) / WEEK_MS;
    FRECENCY_WEIGHT * (1.0 + visits / (1.0 + age_weeks)).log2()
}

fn split_highlights(highlights: &[usize], title_utf16_len: usize) -> (Vec<usize>, Vec<usize>) {
    let title = highlights
        .iter()
        .copied()
        .filter(|&i| i < title_utf16_len)
        .collect();
    let subtitle = highlights
        .iter()
        .copied()
        .filter(|&i| i > title_utf16_len)
        .map(|i| i - title_utf16_len - 1)
        .collect();
    (title, subtitle)
}

/// Ranks history entries by best fuzzy field (title or URL) plus frecency; FTS hits that miss the
/// in-order match rank after real matches, ordered by frecency.
pub fn rank_history(entries: Vec<Entry>, query: &str, now_ms: i64) -> Vec<Entry> {
    if query.trim().is_empty() {
        return entries;
    }
    let now = now_ms as f64;
    let mut scored: Vec<(f64, usize, Entry)> = entries
        .into_iter()
        .enumerate()
        .map(|(idx, entry)| {
            let title_match = fuzzy_match(query, &entry.title, None);
            let url_match = fuzzy_match(query, &entry.url, None);
            let base = match (title_match, url_match) {
                (Some(t), Some(u)) => t.score.max(u.score),
                (Some(t), None) => t.score,
                (None, Some(u)) => u.score,
                (None, None) => -1e6,
            };
            let boost = frecency_boost(
                f64::from(entry.visit_count),
                entry.last_visited_ms as f64,
                now,
            );
            (base + boost, idx, entry)
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, entry)| entry).collect()
}

struct RankedTab {
    id: Id,
    title: String,
    url: String,
    is_pinned: bool,
    is_closed: bool,
    kind: String,
    score: f64,
    order: usize,
    title_highlights: Vec<usize>,
    subtitle_highlights: Vec<usize>,
}

struct RankedHistory {
    entry: Entry,
    score: f64,
    order: usize,
    title_highlights: Vec<usize>,
    subtitle_highlights: Vec<usize>,
}

struct RankedBookmarkNode {
    id: u64,
    title: String,
    url: String,
    score: f64,
    order: usize,
    title_highlights: Vec<usize>,
    subtitle_highlights: Vec<usize>,
}

fn write_usize_array(out: &mut Vec<u8>, values: &[usize]) {
    out.push(b'[');
    for (at, &v) in values.iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        json::integer(out, v as u64);
    }
    out.push(b']');
}

/// Computes unified CommandBar candidates (open tabs, bookmarked tabs / Chrome bookmarks, locked folders,
/// and history) in one Rust pass, writing `{"event":"searchCandidates",...}` without the closing `}` so
/// the caller can append per-window favicons. Returns the site hosts whose favicons are needed.
#[expect(clippy::too_many_arguments, reason = "core stores and query inputs")]
pub(super) fn write_candidates_head(
    tabs: &Tabs,
    runtime: &Overlay,
    bookmarks: &Bookmarks,
    history: &mut History,
    window: Option<u64>,
    payload: &Value<'_>,
    now_ms: i64,
    out: &mut Vec<u8>,
) -> Vec<String> {
    let query = text(payload, "query").unwrap_or_default();
    let trimmed = query.trim();
    let now = now_ms as f64;
    let tab_limit = number(payload.get("tabLimit"))
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(DEFAULT_TAB_LIMIT);
    let bookmark_limit = number(payload.get("bookmarkLimit"))
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(DEFAULT_BOOKMARK_LIMIT);
    let history_limit = number(payload.get("historyLimit"))
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(RESULTS);
    let min_score = payload
        .get("minScore")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .unwrap_or(0.0);

    let space = text(payload, "space")
        .and_then(parse_id)
        .or_else(|| window.and_then(|w| tabs.shown().find(|&(win, _)| win == w).map(|(_, s)| s)));
    let active_tab = text(payload, "activeTab")
        .and_then(parse_id)
        .or_else(|| space.and_then(|s| window.and_then(|w| tabs.active(w, s))));

    // 1. Fetch & rank history entries.
    let raw_history = if trimmed.is_empty() {
        history.recent_entries(history_limit)
    } else {
        history.search(trimmed, history_limit, now_ms)
    };
    let mut visits_by_url: HashMap<String, (f64, f64)> = HashMap::with_capacity(raw_history.len());
    for entry in &raw_history {
        visits_by_url.insert(
            entry.url.clone(),
            (f64::from(entry.visit_count), entry.last_visited_ms as f64),
        );
    }
    let mut ranked_history: Vec<RankedHistory> = raw_history
        .into_iter()
        .enumerate()
        .map(|(order, entry)| {
            if trimmed.is_empty() {
                return RankedHistory {
                    entry,
                    score: 0.0,
                    order,
                    title_highlights: Vec::new(),
                    subtitle_highlights: Vec::new(),
                };
            }
            let title_m = fuzzy_match(trimmed, &entry.title, None);
            let url_m = fuzzy_match(trimmed, &entry.url, None);
            let base = match (&title_m, &url_m) {
                (Some(t), Some(u)) => t.score.max(u.score),
                (Some(t), None) => t.score,
                (None, Some(u)) => u.score,
                (None, None) => -1e6,
            };
            let boost = frecency_boost(
                f64::from(entry.visit_count),
                entry.last_visited_ms as f64,
                now,
            );
            RankedHistory {
                entry,
                score: base + boost,
                order,
                title_highlights: title_m.map_or_else(Vec::new, |m| m.highlights),
                subtitle_highlights: url_m.map_or_else(Vec::new, |m| m.highlights),
            }
        })
        .collect();
    if !trimmed.is_empty() {
        ranked_history.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.order.cmp(&b.order))
        });
    }

    // 2. Walk the space's sidebar tree in one pass: open inactive tabs, bookmarked tabs, and locked folders.
    let mut open_tabs: Vec<RankedTab> = Vec::new();
    let mut bookmarked_tabs: Vec<RankedTab> = Vec::new();
    let mut seen_bookmark_urls: HashSet<String> = HashSet::new();
    let mut locked_roots: HashMap<Id, Id> = HashMap::new();
    let mut matched_locked: Vec<Id> = Vec::new();
    let mut matched_locked_set: HashSet<Id> = HashSet::new();

    if let Some(space_id) = space {
        let mut order = 0usize;
        tabs.walk(space_id, |id, node, _| {
            if let Some(folder) = node.folder() {
                if folder.lock.is_some() && !folder.unlocked {
                    locked_roots.insert(id, id);
                } else if let Some(parent) = node.parent
                    && let Some(&root) = locked_roots.get(&parent)
                {
                    locked_roots.insert(id, root);
                }
                return;
            }
            let Some(tab) = node.tab() else {
                return;
            };
            let idx = order;
            order += 1;
            let title = tab
                .get(Field::CustomTitle)
                .filter(|s| !s.is_empty())
                .or_else(|| tab.get(Field::Title))
                .unwrap_or_default()
                .to_owned();
            let url = tab.get(Field::Url).unwrap_or_default().to_owned();
            let is_pinned = node.section == Section::Pinned;
            let is_bookmarked = node.section == Section::Bookmarked;
            let is_closed = tab.closed();
            let kind = tab.get(Field::Kind).unwrap_or("web").to_owned();
            let locked_root = node.parent.and_then(|p| locked_roots.get(&p).copied());

            let haystack = format!("{title} {url}");
            let title_utf16 = title.encode_utf16().count();

            // Locked folder check (never expose individual locked tabs).
            if let Some(root_id) = locked_root {
                if !is_closed
                    && !trimmed.is_empty()
                    && !matched_locked_set.contains(&root_id)
                    && fuzzy_match(trimmed, &haystack, Some(title_utf16))
                        .is_some_and(|m| m.score >= 0.0)
                {
                    matched_locked_set.insert(root_id);
                    matched_locked.push(root_id);
                }
                return;
            }

            let last_active = runtime.last_active_at(id);
            let boost = if last_active > 0.0 {
                frecency_boost(1.0, last_active, now)
            } else if let Some(&(visits, at)) = visits_by_url.get(&url) {
                frecency_boost(visits, at, now)
            } else {
                0.0
            };

            let make_ranked = |m: Option<FuzzyMatch>| -> Option<RankedTab> {
                if trimmed.is_empty() {
                    return Some(RankedTab {
                        id,
                        title: title.clone(),
                        url: url.clone(),
                        is_pinned,
                        is_closed,
                        kind: kind.clone(),
                        score: last_active,
                        order: idx,
                        title_highlights: Vec::new(),
                        subtitle_highlights: Vec::new(),
                    });
                }
                let m = m?;
                if m.score < min_score {
                    return None;
                }
                let (th, sh) = split_highlights(&m.highlights, title_utf16);
                Some(RankedTab {
                    id,
                    title: title.clone(),
                    url: url.clone(),
                    is_pinned,
                    is_closed,
                    kind: kind.clone(),
                    score: m.score + boost,
                    order: idx,
                    title_highlights: th,
                    subtitle_highlights: sh,
                })
            };

            let matched = if trimmed.is_empty() {
                None
            } else {
                fuzzy_match(trimmed, &haystack, Some(title_utf16))
            };

            if !is_closed
                && Some(id) != active_tab
                && let Some(ranked) = make_ranked(matched.clone())
            {
                open_tabs.push(ranked);
            }
            if is_bookmarked {
                if !url.is_empty() {
                    seen_bookmark_urls.insert(url.clone());
                }
                if let Some(ranked) = make_ranked(matched) {
                    bookmarked_tabs.push(ranked);
                }
            }
        });
    }

    // 3. Also include matching Chrome bookmarks not already represented as sidebar bookmarked tabs.
    let mut chrome_bookmarks: Vec<RankedBookmarkNode> = Vec::new();
    if !trimmed.is_empty() {
        let mut order = 0usize;
        bookmarks.walk(|node, _| {
            let Some(url) = node.url.as_deref() else {
                return;
            };
            if seen_bookmark_urls.contains(url) {
                return;
            }
            let idx = order;
            order += 1;
            let haystack = format!("{} {url}", node.title);
            let title_utf16 = node.title.encode_utf16().count();
            if let Some(m) = fuzzy_match(trimmed, &haystack, Some(title_utf16))
                && m.score >= min_score
            {
                let boost = visits_by_url
                    .get(url)
                    .map_or(0.0, |&(visits, at)| frecency_boost(visits, at, now));
                let (th, sh) = split_highlights(&m.highlights, title_utf16);
                chrome_bookmarks.push(RankedBookmarkNode {
                    id: node.id,
                    title: node.title.clone(),
                    url: url.to_owned(),
                    score: m.score + boost,
                    order: idx,
                    title_highlights: th,
                    subtitle_highlights: sh,
                });
            }
        });
        chrome_bookmarks.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.order.cmp(&b.order))
        });
    }

    let sort_tabs = |list: &mut Vec<RankedTab>, limit: usize| {
        list.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| b.is_pinned.cmp(&a.is_pinned))
                .then_with(|| a.is_closed.cmp(&b.is_closed))
                .then_with(|| a.order.cmp(&b.order))
        });
        list.truncate(limit);
    };
    sort_tabs(&mut open_tabs, tab_limit);
    sort_tabs(&mut bookmarked_tabs, bookmark_limit);
    let remaining_bm = bookmark_limit.saturating_sub(bookmarked_tabs.len());
    chrome_bookmarks.truncate(remaining_bm);

    // 4. Collect sites for per-window favicon lookup and serialize JSON.
    let mut sites: Vec<String> = Vec::with_capacity(
        open_tabs.len() + bookmarked_tabs.len() + chrome_bookmarks.len() + ranked_history.len(),
    );
    for t in &open_tabs {
        sites.push(site_host(&t.url));
    }
    for b in &bookmarked_tabs {
        sites.push(site_host(&b.url));
    }
    for b in &chrome_bookmarks {
        sites.push(site_host(&b.url));
    }
    for h in &ranked_history {
        sites.push(site_host(&h.entry.url));
    }

    out.extend_from_slice(br#"{"event":"searchCandidates","query":"#);
    json::string(out, query);
    out.extend_from_slice(br#","tabs":["#);
    for (at, tab) in open_tabs.iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        out.extend_from_slice(br#"{"id":"#);
        write_id(out, tab.id);
        out.extend_from_slice(br#","title":"#);
        json::string(out, &tab.title);
        out.extend_from_slice(br#","url":"#);
        json::string(out, &tab.url);
        out.extend_from_slice(br#","kind":"#);
        json::string(out, &tab.kind);
        out.extend_from_slice(br#","score":"#);
        json::number(out, tab.score);
        out.extend_from_slice(br#","titleHighlights":"#);
        write_usize_array(out, &tab.title_highlights);
        out.extend_from_slice(br#","subtitleHighlights":"#);
        write_usize_array(out, &tab.subtitle_highlights);
        out.push(b'}');
    }
    out.extend_from_slice(br#"],"bookmarks":["#);
    let mut bm_count = 0usize;
    for bm in &bookmarked_tabs {
        if bm_count > 0 {
            out.push(b',');
        }
        bm_count += 1;
        out.extend_from_slice(br#"{"tabId":"#);
        write_id(out, bm.id);
        out.extend_from_slice(br#","title":"#);
        json::string(out, &bm.title);
        out.extend_from_slice(br#","url":"#);
        json::string(out, &bm.url);
        out.extend_from_slice(br#","score":"#);
        json::number(out, bm.score);
        out.extend_from_slice(br#","titleHighlights":"#);
        write_usize_array(out, &bm.title_highlights);
        out.extend_from_slice(br#","subtitleHighlights":"#);
        write_usize_array(out, &bm.subtitle_highlights);
        out.push(b'}');
    }
    for bm in &chrome_bookmarks {
        if bm_count > 0 {
            out.push(b',');
        }
        bm_count += 1;
        out.extend_from_slice(br#"{"bookmarkId":""#);
        json::integer(out, bm.id);
        out.extend_from_slice(br#"","title":"#);
        json::string(out, &bm.title);
        out.extend_from_slice(br#","url":"#);
        json::string(out, &bm.url);
        out.extend_from_slice(br#","score":"#);
        json::number(out, bm.score);
        out.extend_from_slice(br#","titleHighlights":"#);
        write_usize_array(out, &bm.title_highlights);
        out.extend_from_slice(br#","subtitleHighlights":"#);
        write_usize_array(out, &bm.subtitle_highlights);
        out.push(b'}');
    }
    out.extend_from_slice(br#"],"history":["#);
    for (at, row) in ranked_history.iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        out.extend_from_slice(br#"{"id":""#);
        json::integer(out, row.entry.id);
        out.extend_from_slice(br#"","url":"#);
        json::string(out, &row.entry.url);
        out.extend_from_slice(br#","title":"#);
        json::string(out, &row.entry.title);
        out.extend_from_slice(br#","visitCount":"#);
        json::integer(out, row.entry.visit_count.into());
        out.extend_from_slice(br#","lastVisitedAt":"#);
        time(out, row.entry.last_visited_ms);
        if let Some(opened_from) = &row.entry.opened_from {
            out.extend_from_slice(br#","openedFrom":"#);
            json::string(out, opened_from);
        }
        out.extend_from_slice(br#","score":"#);
        json::number(out, row.score);
        out.extend_from_slice(br#","titleHighlights":"#);
        write_usize_array(out, &row.title_highlights);
        out.extend_from_slice(br#","subtitleHighlights":"#);
        write_usize_array(out, &row.subtitle_highlights);
        out.push(b'}');
    }
    out.extend_from_slice(br#"],"lockedFolders":["#);
    for (at, &folder_id) in matched_locked.iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        write_id(out, folder_id);
    }
    out.push(b']');
    sites
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handler::Core;

    fn call(core: &Core, action: &str, payload: &str) -> String {
        let message = format!(r#"{{"action":"{action}","payload":{payload}}}"#);
        String::from_utf8(core.handle(message.as_bytes())).unwrap()
    }

    #[test]
    fn fuzzy_match_handles_word_starts_splits_and_utf16_highlights() {
        let m = fuzzy_match("rust", "The Rust Book", None).unwrap();
        assert_eq!(m.highlights, vec![4, 5, 6, 7]);
        assert!(m.score > 0.0);

        // Scattered match must begin at a word start ("maps" must not match ".com/aps").
        assert!(fuzzy_match("maps", "example.com/aps", None).is_none());

        // UTF-16 highlight indices match JS string indexing past a 2-unit emoji.
        let emoji_title = "🚀 Rocket";
        let em = fuzzy_match("rock", emoji_title, None).unwrap();
        assert_eq!(em.highlights, vec![3, 4, 5, 6]);

        // Split fields: spanning query requires each word to score >= 0 in one field.
        let target = "Alexays/Lilo: A Mac browser https://github.com/Alexays/Lilo";
        assert!(fuzzy_match("moulure porte", target, Some(27)).is_none());
    }

    #[test]
    fn search_candidates_ranks_tabs_bookmarks_history_and_masks_locked_folders_in_one_pass() {
        let dir = std::env::temp_dir().join(format!("lilo-search-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let core = Core::open(&dir, |_| {}).unwrap();

        let space = "66666666-6666-6666-6666-666666666601";
        let active_tab = "66666666-6666-6666-6666-666666666610";
        let open_tab = "66666666-6666-6666-6666-666666666611";
        let bm_tab = "66666666-6666-6666-6666-666666666612";
        let locked_folder = "66666666-6666-6666-6666-666666666620";
        let secret_tab = "66666666-6666-6666-6666-666666666613";

        call(&core, "spaces.put", &format!(r#"{{"id":"{space}"}}"#));
        call(
            &core,
            "windows.show",
            &format!(r#"{{"window":51,"space":"{space}"}}"#),
        );
        call(
            &core,
            "tabs.create",
            &format!(
                r#"{{"space":"{space}","window":51,"activate":true,"tab":{{"id":"{active_tab}","url":"https://rust.example/active","title":"Rust Active"}}}}"#
            ),
        );
        call(
            &core,
            "tabs.create",
            &format!(
                r#"{{"space":"{space}","tab":{{"id":"{open_tab}","url":"https://rust.example/guide","title":"Rust Guide"}}}}"#
            ),
        );
        call(
            &core,
            "tabs.create",
            &format!(
                r#"{{"space":"{space}","tab":{{"id":"{bm_tab}","url":"https://docs.rust.example/","title":"Rust Docs","isBookmarked":true}}}}"#
            ),
        );
        call(
            &core,
            "folders.create",
            &format!(
                r##"{{"space":"{space}","section":"unpinned","folder":{{"id":"{locked_folder}","name":"Private","color":"#112233","lock":{{"allowsBiometrics":false}}}}}}"##
            ),
        );
        call(
            &core,
            "tabs.create",
            &format!(
                r#"{{"space":"{space}","parentFolderId":"{locked_folder}","section":"unpinned","index":0,"tab":{{"id":"{secret_tab}","url":"https://rust.example/secret","title":"Rust Secret"}}}}"#
            ),
        );
        call(
            &core,
            "visit",
            r#"{"url":"https://rust-lang.example/","title":"Rust Programming Language"}"#,
        );
        call(
            &core,
            "favicons.put",
            r##"{"url":"https://rust.example/","dataURL":"data:image/png;base64,QQ","color":"#112233"}"##,
        );

        let reply = String::from_utf8(
            core.handle(br#"{"window":51,"action":"searchCandidates","payload":{"query":"rust"}}"#),
        )
        .unwrap();
        let parsed = json::parse(&reply).unwrap();
        assert_eq!(text(&parsed, "event"), Some("searchCandidates"));

        // Active tab and secret locked tab are excluded from open tabs; open_tab and bm_tab are ranked.
        let tab_ids: Vec<&str> = parsed
            .get("tabs")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .filter_map(|t| text(t, "id"))
            .collect();
        assert!(tab_ids.contains(&open_tab), "tabs: {reply}");
        assert!(
            !tab_ids.contains(&active_tab),
            "active tab excluded: {reply}"
        );
        assert!(!tab_ids.contains(&secret_tab), "locked tab hidden: {reply}");

        // Locked folder ID is reported without revealing secret_tab.
        let locked_ids: Vec<&str> = parsed
            .get("lockedFolders")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(locked_ids, vec![locked_folder]);

        // Bookmarked tab and history entry both ranked, with favicons attached.
        assert!(
            reply.contains(bm_tab) && reply.contains("rust-lang.example"),
            "{reply}"
        );
        assert!(
            reply.contains(r#""rust.example":"data:image/png;base64,QQ==""#),
            "{reply}"
        );

        drop(core);
        let _ = std::fs::remove_dir_all(dir);
    }
}
