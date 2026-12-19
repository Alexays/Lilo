//! Tab lifecycle candidate selection, grace-period evaluation, and sorting.
//! Shared between `Core`'s `tabs.lifecycle` query (reading directly from `Tabs`, `runtime::Overlay`,
//! and `Settings`) and the stateless `lilo_lifecycle_evaluate` FFI backing `TabLifecycleCoordinator`.

use std::collections::{HashMap, HashSet};

use lilo_store::settings::Settings;
use lilo_store::tabs::{Field, Id, Section, Tabs};
use stitch_sdk::json::{self, Value};

use super::permissions;
use super::runtime::{GracePeriods, Overlay};
use super::tabs::{parse_id, write_id};
use super::{now_ms, number, text};

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent lifecycle protection flags"
)]
#[derive(Clone, Copy)]
pub(crate) struct TabState {
    pub id: Id,
    pub is_closed: bool,
    pub is_pinned: bool,
    pub freeze_protected: bool,
    pub discard_protected: bool,
    pub idle_discard_protected: bool,
    pub allows_notifications: bool,
    /// Last active timestamp in milliseconds since 1970, or `None` when never activated.
    pub last_active_ms: Option<f64>,
}

fn f64_field(value: &Value<'_>, key: &str) -> Option<f64> {
    value.get(key)?.as_f64().filter(|n| n.is_finite())
}

fn bool_field(value: &Value<'_>, key: &str) -> bool {
    value.get(key).is_some_and(Value::truthy)
}

fn id_list(value: &Value<'_>, key: &str) -> Vec<Id> {
    value
        .get(key)
        .and_then(Value::as_array)
        .unwrap_or_default()
        .iter()
        .filter_map(|v| v.as_str().and_then(parse_id))
        .collect()
}

fn id_set(value: &Value<'_>, key: &str) -> HashSet<Id> {
    id_list(value, key).into_iter().collect()
}

fn id_time_map(value: &Value<'_>, key: &str) -> HashMap<Id, f64> {
    value
        .get(key)
        .and_then(Value::as_object)
        .map(|entries| {
            entries
                .iter()
                .filter_map(|(k, v)| Some((parse_id(k)?, v.as_f64().filter(|n| n.is_finite())?)))
                .collect()
        })
        .unwrap_or_default()
}

fn parse_grace(payload: &Value<'_>) -> GracePeriods {
    let default = GracePeriods::default();
    GracePeriods {
        audio_ms: f64_field(payload, "audioGraceMs").unwrap_or(default.audio_ms),
        capture_ms: f64_field(payload, "captureGraceMs").unwrap_or(default.capture_ms),
        restoration_ms: f64_field(payload, "restorationGraceMs").unwrap_or(default.restoration_ms),
        card_pause_ms: f64_field(payload, "cardPauseGraceMs").unwrap_or(default.card_pause_ms),
    }
}

fn parse_now(payload: &Value<'_>) -> f64 {
    f64_field(payload, "now").unwrap_or_else(|| now_ms() as f64)
}

/// Evaluates protection flags on a standalone tab payload (for `lilo_lifecycle_evaluate`).
fn eval_stateless_tab(
    tab: &Value<'_>,
    restoring: &HashMap<Id, f64>,
    now: f64,
    grace: &GracePeriods,
) -> Option<TabState> {
    let id = text(tab, "id").and_then(parse_id)?;
    let is_closed = bool_field(tab, "isClosed");
    let is_pinned = bool_field(tab, "isPinned");
    let agent = bool_field(tab, "isAgentControlled");
    let never_sleep = bool_field(tab, "neverSleep");
    let audio = bool_field(tab, "isAudioPlaying");
    let muted = bool_field(tab, "isMuted");
    let capture = bool_field(tab, "isMicrophoneActive")
        || bool_field(tab, "isCameraActive")
        || bool_field(tab, "isScreenSharing");

    let within = |at: Option<f64>, limit: f64| at.is_some_and(|t| now - t <= limit);
    let paused_card = within(f64_field(tab, "pausedFromCardAt"), grace.card_pause_ms);
    let audio_grace = within(f64_field(tab, "lastAudioStoppedAt"), grace.audio_ms);
    let capture_grace = within(f64_field(tab, "lastCaptureStoppedAt"), grace.capture_ms);
    let restoring_grace = within(restoring.get(&id).copied(), grace.restoration_ms);

    let common = agent
        || never_sleep
        || paused_card
        || audio_grace
        || capture
        || capture_grace
        || restoring_grace;
    let freeze_protected = common || (audio && !muted);
    let discard_protected = common || audio;
    let idle_discard_protected = discard_protected || is_pinned;

    Some(TabState {
        id,
        is_closed,
        is_pinned,
        freeze_protected,
        discard_protected,
        idle_discard_protected,
        allows_notifications: false,
        last_active_ms: f64_field(tab, "lastActiveAt"),
    })
}

/// Formats a URL's origin as `PermissionOriginKey` does: `scheme://host` when port is absent or the scheme's default
/// (80/http, 443/https), `scheme://host:port` otherwise; None for URLs without a host (`about:`, `data:`, ...).
fn permission_origin_key(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if scheme.is_empty() {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    let hostport = authority.rsplit_once('@').map_or(authority, |(_, hp)| hp);
    if hostport.is_empty() {
        return None;
    }
    let (host, port) = if hostport.starts_with('[') {
        let close = hostport.find(']')?;
        let host = &hostport[..=close];
        let port = hostport[close + 1..]
            .strip_prefix(':')
            .and_then(|p| p.parse::<u16>().ok());
        (host, port)
    } else if let Some((h, p)) = hostport.rsplit_once(':') {
        (h, p.parse::<u16>().ok())
    } else {
        (hostport, None)
    };
    if host.is_empty() {
        return None;
    }
    let default_port = match scheme.to_ascii_lowercase().as_str() {
        "http" => Some(80),
        "https" => Some(443),
        _ => None,
    };
    match port.filter(|&p| p != 0 && Some(p) != default_port) {
        Some(p) => Some(format!("{scheme}://{host}:{p}")),
        None => Some(format!("{scheme}://{host}")),
    }
}

/// Collects evaluated `TabState`s for a space's tabs (filtered to `only` when `Some`) in sidebar order.
#[expect(clippy::too_many_arguments, reason = "shared core lifecycle inputs")]
fn collect_space_tabs(
    tabs: &Tabs,
    runtime: &Overlay,
    permissions: &Settings,
    space: Id,
    only: Option<&HashSet<Id>>,
    restoring: &HashMap<Id, f64>,
    now: f64,
    grace: &GracePeriods,
) -> Vec<TabState> {
    let is_private = tabs.space(space).is_some_and(|s| s.props.private);
    let mut result = Vec::new();
    tabs.walk(space, |id, node, _| {
        if let Some(only) = only
            && !only.contains(&id)
        {
            return;
        }
        let Some(tab) = node.tab() else {
            return;
        };
        let is_closed = tab.closed();
        let is_pinned = node.section == Section::Pinned;
        let never_sleep = tab.get(Field::NeverSleep).is_some();
        let (freeze_protected, discard_protected, idle_discard_protected, last_active_at) = runtime
            .lifecycle_flags(
                id,
                never_sleep,
                is_pinned,
                restoring.get(&id).copied(),
                now,
                grace,
            );
        let allows_notifications = !is_private
            && tab
                .get(Field::Url)
                .and_then(permission_origin_key)
                .is_some_and(|origin| {
                    permissions::decision(permissions, &origin, "notifications") == Some(true)
                });
        result.push(TabState {
            id,
            is_closed,
            is_pinned,
            freeze_protected,
            discard_protected,
            idle_discard_protected,
            allows_notifications,
            last_active_ms: (last_active_at > 0.0).then_some(last_active_at),
        });
    });
    result
}

/// Protected engine IDs plus up to `budget` normal engines (preferred first, then most recently active,
/// tie-breaking by sidebar order). Matches `TabLifecycleCoordinator.retainedEngineIds`.
pub(crate) fn retained_engine_ids(
    tabs: &[TabState],
    available: &HashSet<Id>,
    preferred: Option<Id>,
    budget: usize,
) -> HashSet<Id> {
    let mut protected: HashSet<Id> = tabs
        .iter()
        .filter(|t| !t.is_closed && t.discard_protected)
        .map(|t| t.id)
        .collect();
    if budget == 0 {
        return protected;
    }
    let mut normal: Vec<Id> = Vec::with_capacity(budget);
    if let Some(pref) = preferred
        && available.contains(&pref)
        && !protected.contains(&pref)
        && tabs.iter().any(|t| t.id == pref && !t.is_closed)
    {
        normal.push(pref);
    }
    let mut candidates: Vec<(usize, &TabState)> = tabs
        .iter()
        .enumerate()
        .filter(|(_, t)| {
            !t.is_closed
                && available.contains(&t.id)
                && !protected.contains(&t.id)
                && Some(t.id) != preferred
        })
        .collect();
    candidates.sort_by(|(idx_a, a), (idx_b, b)| {
        let lhs = a.last_active_ms.unwrap_or(f64::NEG_INFINITY);
        let rhs = b.last_active_ms.unwrap_or(f64::NEG_INFINITY);
        rhs.total_cmp(&lhs).then_with(|| idx_a.cmp(idx_b))
    });
    let remaining = budget.saturating_sub(normal.len());
    normal.extend(candidates.into_iter().take(remaining).map(|(_, t)| t.id));
    protected.extend(normal.into_iter().take(budget));
    protected
}

/// Active-space engines to keep: discard-protected + active tab + MRU activation history + unvisited
/// open tabs up to `max_live`, then drop idle engines past `discard_threshold_ms` (unless active or
/// idle-discard-protected). Matches `TabLifecycleCoordinator.activeSpaceEnginesToKeep`.
#[expect(
    clippy::too_many_arguments,
    reason = "mirrors coordinator policy inputs"
)]
pub(crate) fn active_space_engines_to_keep(
    tabs: &[TabState],
    available: &HashSet<Id>,
    active: Option<Id>,
    history: &[Id],
    max_live: usize,
    last_active_override: &HashMap<Id, f64>,
    discard_threshold_ms: Option<f64>,
    now: f64,
) -> HashSet<Id> {
    let mut keep: HashSet<Id> = tabs
        .iter()
        .filter(|t| !t.is_closed && available.contains(&t.id) && t.discard_protected)
        .map(|t| t.id)
        .collect();
    let open_ids: HashSet<Id> = tabs.iter().filter(|t| !t.is_closed).map(|t| t.id).collect();
    if let Some(active_id) = active
        && available.contains(&active_id)
        && open_ids.contains(&active_id)
    {
        keep.insert(active_id);
    }
    let remaining = max_live.saturating_sub(keep.len());
    if remaining > 0 {
        let mru: Vec<Id> = history
            .iter()
            .copied()
            .filter(|id| available.contains(id) && open_ids.contains(id) && !keep.contains(id))
            .take(remaining)
            .collect();
        keep.extend(mru);
    }
    let unvisited_remaining = max_live.saturating_sub(keep.len());
    if unvisited_remaining > 0 {
        let visited: HashSet<Id> = history.iter().copied().collect();
        let unvisited: Vec<Id> = tabs
            .iter()
            .filter(|t| {
                !t.is_closed
                    && available.contains(&t.id)
                    && !visited.contains(&t.id)
                    && !keep.contains(&t.id)
            })
            .take(unvisited_remaining)
            .map(|t| t.id)
            .collect();
        keep.extend(unvisited);
    }
    let Some(threshold) = discard_threshold_ms else {
        return keep;
    };
    let mut mandatory: HashSet<Id> = tabs
        .iter()
        .filter(|t| !t.is_closed && available.contains(&t.id) && t.idle_discard_protected)
        .map(|t| t.id)
        .collect();
    if let Some(active_id) = active {
        mandatory.insert(active_id);
    }
    let by_tab: HashMap<Id, f64> = tabs
        .iter()
        .filter_map(|t| Some((t.id, t.last_active_ms?)))
        .collect();
    keep.retain(|id| {
        if mandatory.contains(id) {
            return true;
        }
        let Some(last) = last_active_override
            .get(id)
            .copied()
            .or_else(|| by_tab.get(id).copied())
        else {
            return true;
        };
        now - last <= threshold
    });
    keep
}

fn write_id_array(out: &mut Vec<u8>, ids: &[Id]) {
    out.push(b'[');
    for (at, &id) in ids.iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        write_id(out, id);
    }
    out.push(b']');
}

fn write_space_tab_array(out: &mut Vec<u8>, items: &[(Id, Id)]) {
    out.push(b'[');
    for (at, &(space, tab)) in items.iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        out.extend_from_slice(br#"{"space":"#);
        write_id(out, space);
        out.extend_from_slice(br#","tab":"#);
        write_id(out, tab);
        out.push(b'}');
    }
    out.push(b']');
}

/// Runs `tabs.lifecycle` on `Core`: supports default per-tab inspection (backwards-compatible) plus
/// pre-sorted action plans (`"freeze"`, `"footprint"`, `"activeTrim"`, `"folderDiscard"`, `"inactiveTrim"`).
pub(super) fn run_core(
    tabs: &Tabs,
    runtime: &Overlay,
    permissions: &Settings,
    payload: &Value<'_>,
    out: &mut Vec<u8>,
) {
    let now = parse_now(payload);
    let grace = parse_grace(payload);
    let restoring = id_time_map(payload, "restoring");
    match text(payload, "mode") {
        Some("freeze") => run_freeze(
            tabs,
            runtime,
            permissions,
            payload,
            &restoring,
            now,
            &grace,
            out,
        ),
        Some("footprint") => run_footprint(
            tabs,
            runtime,
            permissions,
            payload,
            &restoring,
            now,
            &grace,
            out,
        ),
        Some("activeTrim") => run_active_trim(
            tabs,
            runtime,
            permissions,
            payload,
            &restoring,
            now,
            &grace,
            out,
        ),
        Some("folderDiscard") => run_folder_discard(
            tabs,
            runtime,
            permissions,
            payload,
            &restoring,
            now,
            &grace,
            out,
        ),
        Some("inactiveTrim") => run_inactive_trim(
            tabs,
            runtime,
            permissions,
            payload,
            &restoring,
            now,
            &grace,
            out,
        ),
        _ => run_inspect(
            tabs,
            runtime,
            permissions,
            payload,
            &restoring,
            now,
            &grace,
            out,
        ),
    }
}

/// Default `tabs.lifecycle` inspection returning per-space evaluated protection flags and `lastActiveAt`.
#[expect(clippy::too_many_arguments, reason = "shared core lifecycle inputs")]
fn run_inspect(
    tabs: &Tabs,
    runtime: &Overlay,
    permissions: &Settings,
    payload: &Value<'_>,
    restoring: &HashMap<Id, f64>,
    now: f64,
    grace: &GracePeriods,
    out: &mut Vec<u8>,
) {
    let only = id_set(payload, "tabs");
    out.push(b'[');
    for (at, space) in id_list(payload, "spaces").into_iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        let space_info = tabs.space(space);
        out.extend_from_slice(b"{\"space\":");
        write_id(out, space);
        out.extend_from_slice(b",\"lastActive\":");
        match space_info.and_then(|item| item.history().last().copied()) {
            Some(id) => write_id(out, id),
            None => out.extend_from_slice(b"null"),
        }
        out.extend_from_slice(b",\"tabs\":[");
        let list = collect_space_tabs(
            tabs,
            runtime,
            permissions,
            space,
            Some(&only),
            restoring,
            now,
            grace,
        );
        for (idx, t) in list.iter().enumerate() {
            if idx > 0 {
                out.push(b',');
            }
            out.extend_from_slice(b"{\"id\":");
            write_id(out, t.id);
            for (name, flag) in [
                ("isClosed", t.is_closed),
                ("isPinned", t.is_pinned),
                ("freezeProtected", t.freeze_protected),
                ("discardProtected", t.discard_protected),
                ("idleDiscardProtected", t.idle_discard_protected),
                ("allowsNotifications", t.allows_notifications),
            ] {
                out.push(b',');
                json::string(out, name);
                out.extend_from_slice(if flag { b":true" } else { b":false" });
            }
            if let Some(last) = t.last_active_ms {
                out.extend_from_slice(b",\"lastActiveAt\":");
                json::number(out, last);
            }
            out.push(b'}');
        }
        out.extend_from_slice(b"]}");
    }
    out.push(b']');
}

/// `"mode": "freeze"` — returns `{"freeze":[{"space","tab"}]}` sorted oldest-active first.
#[expect(clippy::too_many_arguments, reason = "shared core lifecycle inputs")]
fn run_freeze(
    tabs: &Tabs,
    runtime: &Overlay,
    permissions: &Settings,
    payload: &Value<'_>,
    restoring: &HashMap<Id, f64>,
    now: f64,
    grace: &GracePeriods,
    out: &mut Vec<u8>,
) {
    let Some(threshold_ms) = f64_field(payload, "freezeThresholdMs") else {
        out.extend_from_slice(br#"{"freeze":[]}"#);
        return;
    };
    let excluded = id_set(payload, "excluded");
    let created_at = id_time_map(payload, "createdAt");
    let mut candidates: Vec<(Id, Id, f64)> = Vec::new();
    for entry in payload
        .get("spaces")
        .and_then(Value::as_array)
        .unwrap_or_default()
    {
        let Some(space) = text(entry, "space").and_then(parse_id) else {
            continue;
        };
        let live = id_list(entry, "live");
        if live.is_empty() {
            continue;
        }
        let live_set: HashSet<Id> = live.iter().copied().collect();
        let states = collect_space_tabs(
            tabs,
            runtime,
            permissions,
            space,
            Some(&live_set),
            restoring,
            now,
            grace,
        );
        let by_id: HashMap<Id, TabState> = states.into_iter().map(|t| (t.id, t)).collect();
        for tab_id in live {
            if excluded.contains(&tab_id) {
                continue;
            }
            if let Some(state) = by_id.get(&tab_id)
                && !state.is_closed
                && (state.freeze_protected || state.allows_notifications)
            {
                continue;
            }
            let last = by_id
                .get(&tab_id)
                .and_then(|s| s.last_active_ms)
                .or_else(|| created_at.get(&tab_id).copied())
                .unwrap_or(now);
            if now - last > threshold_ms {
                candidates.push((space, tab_id, last));
            }
        }
    }
    candidates.sort_by(|a, b| a.2.total_cmp(&b.2));
    let freeze: Vec<(Id, Id)> = candidates.into_iter().map(|(s, t, _)| (s, t)).collect();
    out.extend_from_slice(br#"{"freeze":"#);
    write_space_tab_array(out, &freeze);
    out.push(b'}');
}

/// `"mode": "footprint"` — returns `{"discard":[{"space","tab","lastActiveAt"}]}` sorted oldest-active first.
#[expect(clippy::too_many_arguments, reason = "shared core lifecycle inputs")]
fn run_footprint(
    tabs: &Tabs,
    runtime: &Overlay,
    permissions: &Settings,
    payload: &Value<'_>,
    restoring: &HashMap<Id, f64>,
    now: f64,
    grace: &GracePeriods,
    out: &mut Vec<u8>,
) {
    let excluded = id_set(payload, "excluded");
    let created_at = id_time_map(payload, "createdAt");
    let mut candidates: Vec<(Id, Id, f64)> = Vec::new();
    for entry in payload
        .get("spaces")
        .and_then(Value::as_array)
        .unwrap_or_default()
    {
        let Some(space) = text(entry, "space").and_then(parse_id) else {
            continue;
        };
        let live = id_list(entry, "live");
        if live.is_empty() {
            continue;
        }
        let live_set: HashSet<Id> = live.iter().copied().collect();
        let states = collect_space_tabs(
            tabs,
            runtime,
            permissions,
            space,
            Some(&live_set),
            restoring,
            now,
            grace,
        );
        let by_id: HashMap<Id, TabState> = states.into_iter().map(|t| (t.id, t)).collect();
        for tab_id in live {
            if excluded.contains(&tab_id) {
                continue;
            }
            if let Some(state) = by_id.get(&tab_id)
                && !state.is_closed
                && state.idle_discard_protected
            {
                continue;
            }
            let last = by_id
                .get(&tab_id)
                .and_then(|s| s.last_active_ms)
                .or_else(|| created_at.get(&tab_id).copied())
                .unwrap_or(now);
            candidates.push((space, tab_id, last));
        }
    }
    candidates.sort_by(|a, b| a.2.total_cmp(&b.2));
    out.extend_from_slice(br#"{"discard":["#);
    for (at, (space, tab, last)) in candidates.iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        out.extend_from_slice(br#"{"space":"#);
        write_id(out, *space);
        out.extend_from_slice(br#","tab":"#);
        write_id(out, *tab);
        out.extend_from_slice(br#","lastActiveAt":"#);
        json::number(out, *last);
        out.push(b'}');
    }
    out.extend_from_slice(b"]}");
}

/// `"mode": "activeTrim"` — computes active-space `{freeze, discard}` directly in Rust.
#[expect(clippy::too_many_arguments, reason = "shared core lifecycle inputs")]
fn run_active_trim(
    tabs: &Tabs,
    runtime: &Overlay,
    permissions: &Settings,
    payload: &Value<'_>,
    restoring: &HashMap<Id, f64>,
    now: f64,
    grace: &GracePeriods,
    out: &mut Vec<u8>,
) {
    let Some(space) = text(payload, "space").and_then(parse_id) else {
        out.extend_from_slice(br#"{"freeze":[],"discard":[]}"#);
        return;
    };
    let live = id_set(payload, "live");
    if live.is_empty() {
        out.extend_from_slice(br#"{"freeze":[],"discard":[]}"#);
        return;
    }
    let frozen = id_set(payload, "frozen");
    let excluded = id_set(payload, "excluded");
    let active = text(payload, "activeTab").and_then(parse_id);
    let created_at = id_time_map(payload, "createdAt");
    let max_live =
        number(payload.get("maxLiveEngines")).map_or(0, |n| usize::try_from(n).unwrap_or(0));
    let max_frozen =
        number(payload.get("maxFrozenEngines")).map_or(12, |n| usize::try_from(n).unwrap_or(0));
    let freezes_excess = bool_field(payload, "freezesExcess");
    let discard_threshold_ms = f64_field(payload, "discardThresholdMs");

    let mut query_ids = live.clone();
    query_ids.extend(frozen.iter().copied());
    let states = collect_space_tabs(
        tabs,
        runtime,
        permissions,
        space,
        Some(&query_ids),
        restoring,
        now,
        grace,
    );
    let mut history: Vec<Id> = tabs
        .space(space)
        .map(|s| s.history().iter().rev().copied().collect())
        .unwrap_or_default();
    if let Some(explicit) = payload.get("activationHistory").and_then(Value::as_array) {
        history = explicit
            .iter()
            .filter_map(|v| v.as_str().and_then(parse_id))
            .collect();
    }
    let by_id: HashMap<Id, TabState> = states.iter().map(|t| (t.id, *t)).collect();
    let effective_last = |id: Id| -> f64 {
        by_id
            .get(&id)
            .and_then(|s| s.last_active_ms)
            .or_else(|| created_at.get(&id).copied())
            .unwrap_or(f64::NEG_INFINITY)
    };
    let last_override: HashMap<Id, f64> = query_ids
        .iter()
        .filter_map(|&id| {
            let t = by_id
                .get(&id)
                .and_then(|s| s.last_active_ms)
                .or_else(|| created_at.get(&id).copied())?;
            Some((id, t))
        })
        .collect();

    let keep = active_space_engines_to_keep(
        &states,
        &live,
        active,
        &history,
        max_live,
        &last_override,
        discard_threshold_ms,
        now,
    );
    let mut to_reclaim: Vec<Id> = live
        .iter()
        .copied()
        .filter(|id| !keep.contains(id) && !excluded.contains(id))
        .collect();
    if to_reclaim.is_empty() {
        out.extend_from_slice(br#"{"freeze":[],"discard":[]}"#);
        return;
    }
    to_reclaim.sort_by(|a, b| effective_last(*a).total_cmp(&effective_last(*b)));

    if !freezes_excess {
        out.extend_from_slice(br#"{"freeze":[],"discard":"#);
        write_id_array(out, &to_reclaim);
        out.push(b'}');
        return;
    }

    let mut discard: Vec<Id> = Vec::new();
    let overflow = (frozen.len() + to_reclaim.len()).saturating_sub(max_frozen);
    if overflow > 0 {
        let mut candidates: Vec<Id> = frozen
            .iter()
            .copied()
            .filter(|id| {
                !excluded.contains(id)
                    && Some(*id) != active
                    && !by_id
                        .get(id)
                        .is_some_and(|s| !s.is_closed && s.discard_protected)
            })
            .collect();
        candidates.extend(to_reclaim.iter().copied());
        candidates.sort_by(|a, b| effective_last(*a).total_cmp(&effective_last(*b)));
        discard.extend(candidates.into_iter().take(overflow));
    }
    let discarded_set: HashSet<Id> = discard.iter().copied().collect();
    let freeze: Vec<Id> = to_reclaim
        .into_iter()
        .filter(|id| !discarded_set.contains(id))
        .collect();

    out.extend_from_slice(br#"{"freeze":"#);
    write_id_array(out, &freeze);
    out.extend_from_slice(br#","discard":"#);
    write_id_array(out, &discard);
    out.push(b'}');
}

/// `"mode": "folderDiscard"` — returns `{"discard":[...]}` for non-active, non-idle-protected live tabs in `folder`.
#[expect(clippy::too_many_arguments, reason = "shared core lifecycle inputs")]
fn run_folder_discard(
    tabs: &Tabs,
    runtime: &Overlay,
    permissions: &Settings,
    payload: &Value<'_>,
    restoring: &HashMap<Id, f64>,
    now: f64,
    grace: &GracePeriods,
    out: &mut Vec<u8>,
) {
    let (Some(space), Some(folder)) = (
        text(payload, "space").and_then(parse_id),
        text(payload, "folder").and_then(parse_id),
    ) else {
        out.extend_from_slice(br#"{"discard":[]}"#);
        return;
    };
    let live = id_set(payload, "live");
    let active = text(payload, "activeTab").and_then(parse_id);
    if live.is_empty() || tabs.node(folder).is_none_or(|n| n.space != space) {
        out.extend_from_slice(br#"{"discard":[]}"#);
        return;
    }
    let mut in_folder = HashSet::new();
    tabs.walk_folder(folder, |id, node, _| {
        if node.tab().is_some() && live.contains(&id) && Some(id) != active {
            in_folder.insert(id);
        }
    });
    if in_folder.is_empty() {
        out.extend_from_slice(br#"{"discard":[]}"#);
        return;
    }
    let states = collect_space_tabs(
        tabs,
        runtime,
        permissions,
        space,
        Some(&in_folder),
        restoring,
        now,
        grace,
    );
    let discard: Vec<Id> = states
        .into_iter()
        .filter(|t| !t.is_closed && !t.idle_discard_protected)
        .map(|t| t.id)
        .collect();
    out.extend_from_slice(br#"{"discard":"#);
    write_id_array(out, &discard);
    out.push(b'}');
}

struct SpaceEval {
    space: Id,
    last_accessed: f64,
    has_evictable: bool,
    evictable: Vec<Id>,
    over_budget: Vec<Id>,
    idle_discard: Vec<Id>,
    /// Already-frozen unprotected engines with `lastActiveAt` (oldest first).
    frozen_candidates: Vec<(Id, f64)>,
    /// Total already-frozen engines in this space (including protected).
    already_frozen_count: usize,
    /// Per-tab effective `lastActiveAt` for overflow sorting.
    last_active_by_tab: HashMap<Id, f64>,
}

/// `"mode": "inactiveTrim"` — computes hidden-space eviction, per-space budget retention, `maxFrozenEngines`
/// cap overflow, and idle-discard pass directly in Rust.
#[expect(clippy::too_many_arguments, reason = "shared core lifecycle inputs")]
fn run_inactive_trim(
    tabs: &Tabs,
    runtime: &Overlay,
    permissions: &Settings,
    payload: &Value<'_>,
    restoring: &HashMap<Id, f64>,
    now: f64,
    grace: &GracePeriods,
    out: &mut Vec<u8>,
) {
    let foreground = text(payload, "policy") != Some("background");
    let max_per_space = if foreground {
        number(payload.get("maxRetainedPerSpace")).map_or(0, |n| usize::try_from(n).unwrap_or(0))
    } else {
        0
    };
    let max_hidden_spaces = if foreground {
        number(payload.get("maxHiddenSpaces")).map_or(0, |n| usize::try_from(n).unwrap_or(0))
    } else {
        0
    };
    let max_frozen =
        number(payload.get("maxFrozenEngines")).map_or(12, |n| usize::try_from(n).unwrap_or(0));
    let freezes_excess = bool_field(payload, "freezesExcess");
    let protected_space = text(payload, "protectedSpace").and_then(parse_id);
    let discard_threshold_ms = f64_field(payload, "discardThresholdMs");
    let apply_global_caps = payload.get("applyGlobalCaps").is_none_or(Value::truthy);
    let created_at = id_time_map(payload, "createdAt");

    let mut evals: Vec<SpaceEval> = Vec::new();
    for entry in payload
        .get("spaces")
        .and_then(Value::as_array)
        .unwrap_or_default()
    {
        let Some(space) = text(entry, "space").and_then(parse_id) else {
            continue;
        };
        let last_accessed = f64_field(entry, "lastAccessedAt").unwrap_or(0.0);
        let live = id_set(entry, "live");
        let frozen = id_set(entry, "frozen");
        let loading = id_set(entry, "loading");
        let inspected = id_set(entry, "inspected");

        // Under freeze mode the budgets count only live (non-frozen) engines; otherwise all engines.
        let budgeted: HashSet<Id> = if freezes_excess {
            live.clone()
        } else {
            live.union(&frozen).copied().collect()
        };
        let all_engines: HashSet<Id> = live.union(&frozen).copied().collect();
        let states = collect_space_tabs(
            tabs,
            runtime,
            permissions,
            space,
            Some(&all_engines),
            restoring,
            now,
            grace,
        );
        let by_id: HashMap<Id, TabState> = states.iter().map(|t| (t.id, *t)).collect();
        let last_active_by_tab: HashMap<Id, f64> = all_engines
            .iter()
            .map(|&id| {
                let ts = by_id
                    .get(&id)
                    .and_then(|s| s.last_active_ms)
                    .or_else(|| created_at.get(&id).copied())
                    .unwrap_or(now);
                (id, ts)
            })
            .collect();

        let has_evictable = Some(space) != protected_space
            && !budgeted.is_empty()
            && budgeted
                .iter()
                .any(|id| !by_id.get(id).is_some_and(|s| s.discard_protected));

        let mut evictable: Vec<Id> = budgeted
            .iter()
            .copied()
            .filter(|id| {
                !inspected.contains(id)
                    && !by_id
                        .get(id)
                        .is_some_and(|s| !s.is_closed && s.discard_protected)
            })
            .collect();
        evictable.sort_by(|a, b| last_active_by_tab[a].total_cmp(&last_active_by_tab[b]));

        let preferred = tabs
            .space(space)
            .and_then(|s| s.history().last().copied())
            .or_else(|| states.iter().find(|t| !t.is_closed).map(|t| t.id));
        let mut retained = retained_engine_ids(&states, &budgeted, preferred, max_per_space);
        retained.extend(inspected.iter().copied());
        let mut over_budget: Vec<Id> = budgeted
            .iter()
            .copied()
            .filter(|id| !retained.contains(id))
            .collect();
        over_budget.sort_by(|a, b| last_active_by_tab[a].total_cmp(&last_active_by_tab[b]));

        let mut idle_discard = Vec::new();
        if let Some(threshold) = discard_threshold_ms {
            for &id in &all_engines {
                if inspected.contains(&id) || loading.contains(&id) {
                    continue;
                }
                if by_id
                    .get(&id)
                    .is_some_and(|s| !s.is_closed && s.idle_discard_protected)
                {
                    continue;
                }
                if now - last_active_by_tab[&id] > threshold {
                    idle_discard.push(id);
                }
            }
            idle_discard.sort_by(|a, b| last_active_by_tab[a].total_cmp(&last_active_by_tab[b]));
        }

        let mut frozen_candidates: Vec<(Id, f64)> = frozen
            .iter()
            .copied()
            .filter(|id| {
                !inspected.contains(id)
                    && !by_id
                        .get(id)
                        .is_some_and(|s| !s.is_closed && s.discard_protected)
            })
            .map(|id| (id, last_active_by_tab[&id]))
            .collect();
        frozen_candidates.sort_by(|a, b| a.1.total_cmp(&b.1));

        evals.push(SpaceEval {
            space,
            last_accessed,
            has_evictable,
            evictable,
            over_budget,
            idle_discard,
            frozen_candidates,
            already_frozen_count: frozen.len(),
            last_active_by_tab,
        });
    }

    if !apply_global_caps {
        // Multi-profile mode: return pre-filtered, pre-sorted per-space candidates so Swift only applies cross-profile caps.
        out.extend_from_slice(br#"{"spaces":["#);
        for (at, ev) in evals.iter().enumerate() {
            if at > 0 {
                out.push(b',');
            }
            out.extend_from_slice(br#"{"space":"#);
            write_id(out, ev.space);
            out.extend_from_slice(br#","lastAccessedAt":"#);
            json::number(out, ev.last_accessed);
            out.extend_from_slice(if ev.has_evictable {
                br#","hasEvictable":true"#
            } else {
                br#","hasEvictable":false"#
            });
            out.extend_from_slice(br#","alreadyFrozenCount":"#);
            json::integer(out, ev.already_frozen_count as u64);
            out.extend_from_slice(br#","evictable":"#);
            write_id_array(out, &ev.evictable);
            out.extend_from_slice(br#","overBudget":"#);
            write_id_array(out, &ev.over_budget);
            out.extend_from_slice(br#","idleDiscard":"#);
            write_id_array(out, &ev.idle_discard);
            out.extend_from_slice(br#","frozenCandidates":["#);
            for (idx, (id, ts)) in ev.frozen_candidates.iter().enumerate() {
                if idx > 0 {
                    out.push(b',');
                }
                out.extend_from_slice(br#"{"tab":"#);
                write_id(out, *id);
                out.extend_from_slice(br#","lastActiveAt":"#);
                json::number(out, *ts);
                out.push(b'}');
            }
            out.extend_from_slice(br#"],"lastActiveByTab":{"#);
            for (idx, (id, ts)) in ev.last_active_by_tab.iter().enumerate() {
                if idx > 0 {
                    out.push(b',');
                }
                write_id(out, *id);
                out.push(b':');
                json::number(out, *ts);
            }
            out.extend_from_slice(b"}}");
        }
        out.extend_from_slice(b"]}");
        return;
    }

    // Single-profile mode: apply space eviction, per-space budgets, maxFrozenEngines cap, and idle-discard in one Rust pass.
    let mut eviction_order: Vec<(usize, f64)> = evals
        .iter()
        .enumerate()
        .filter(|(_, ev)| ev.has_evictable)
        .map(|(idx, ev)| (idx, ev.last_accessed))
        .collect();
    eviction_order.sort_by(|a, b| a.1.total_cmp(&b.1));
    let evict_count = eviction_order.len().saturating_sub(max_hidden_spaces);
    let evicted_indices: HashSet<usize> = eviction_order
        .into_iter()
        .take(evict_count)
        .map(|(idx, _)| idx)
        .collect();

    let mut evicted_spaces: Vec<Id> = Vec::with_capacity(evicted_indices.len());
    let mut to_freeze: Vec<(Id, Id)> = Vec::new();
    let mut to_discard: Vec<(Id, Id)> = Vec::new();
    let mut discarded_set: HashSet<Id> = HashSet::new();

    for (idx, ev) in evals.iter().enumerate() {
        let list = if evicted_indices.contains(&idx) {
            evicted_spaces.push(ev.space);
            &ev.evictable
        } else {
            &ev.over_budget
        };
        for &tab in list {
            if freezes_excess {
                to_freeze.push((ev.space, tab));
            } else if discarded_set.insert(tab) {
                to_discard.push((ev.space, tab));
            }
        }
    }

    if !to_freeze.is_empty() {
        let pending_count = to_freeze.len();
        let suspended_count: usize = evals
            .iter()
            .map(|ev| ev.already_frozen_count)
            .sum::<usize>()
            + pending_count;
        let overflow = suspended_count.saturating_sub(max_frozen);
        if overflow > 0 {
            let mut candidates: Vec<(Id, Id, f64)> = Vec::new();
            for ev in &evals {
                for &(tab, ts) in &ev.frozen_candidates {
                    candidates.push((ev.space, tab, ts));
                }
            }
            for &(space, tab) in &to_freeze {
                let ts = evals
                    .iter()
                    .find(|ev| ev.space == space)
                    .and_then(|ev| ev.last_active_by_tab.get(&tab).copied())
                    .unwrap_or(now);
                candidates.push((space, tab, ts));
            }
            candidates.sort_by(|a, b| a.2.total_cmp(&b.2));
            for (space, tab, _) in candidates.into_iter().take(overflow) {
                if discarded_set.insert(tab) {
                    to_discard.push((space, tab));
                }
            }
            to_freeze.retain(|(_, tab)| !discarded_set.contains(tab));
        }
    }

    // Idle-eviction pass on survivor spaces.
    for (idx, ev) in evals.iter().enumerate() {
        if evicted_indices.contains(&idx) {
            continue;
        }
        for &tab in &ev.idle_discard {
            if discarded_set.insert(tab) {
                to_discard.push((ev.space, tab));
            }
        }
    }
    to_freeze.retain(|(_, tab)| !discarded_set.contains(tab));

    out.extend_from_slice(br#"{"freeze":"#);
    write_space_tab_array(out, &to_freeze);
    out.extend_from_slice(br#","discard":"#);
    write_space_tab_array(out, &to_discard);
    out.extend_from_slice(br#","evictedSpaces":"#);
    write_id_array(out, &evicted_spaces);
    out.push(b'}');
}

/// Stateless evaluator backing `TabLifecycleCoordinator.swift` via `lilo_lifecycle_evaluate`.
pub fn evaluate_stateless(message: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let Ok(msg) = json::parse(message) else {
        out.extend_from_slice(b"[]");
        return out;
    };
    let action = text(&msg, "action").unwrap_or_default();
    let payload = msg.get("payload").unwrap_or(&Value::Null);
    let now = parse_now(payload);
    let grace = parse_grace(payload);
    let restoring = id_time_map(payload, "restoring");
    let foreground = text(payload, "policy") != Some("background");

    let parse_tabs = |val: &Value<'_>| -> Vec<TabState> {
        val.get("tabs")
            .and_then(Value::as_array)
            .unwrap_or_default()
            .iter()
            .filter_map(|t| eval_stateless_tab(t, &restoring, now, &grace))
            .collect()
    };

    match action {
        "retainedEngineIds" => {
            let tabs = parse_tabs(payload);
            let available = id_set(payload, "available");
            let preferred = text(payload, "preferred").and_then(parse_id);
            let budget = if foreground {
                number(payload.get("maxNormalRetainedPerSpace"))
                    .map_or(1, |n| usize::try_from(n).unwrap_or(0))
            } else {
                0
            };
            let ids: Vec<Id> = retained_engine_ids(&tabs, &available, preferred, budget)
                .into_iter()
                .collect();
            write_id_array(&mut out, &ids);
        }
        "hiddenSpacesToEvict" => {
            let protected_space = text(payload, "protectedSpace").and_then(parse_id);
            let max_spaces = if foreground {
                number(payload.get("maxHiddenSpaces"))
                    .map_or(2, |n| usize::try_from(n).unwrap_or(0))
            } else {
                0
            };
            let mut candidates: Vec<(Id, f64)> = Vec::new();
            for space in payload
                .get("spaces")
                .and_then(Value::as_array)
                .unwrap_or_default()
            {
                let Some(space_id) = text(space, "id").and_then(parse_id) else {
                    continue;
                };
                if Some(space_id) == protected_space {
                    continue;
                }
                let retained = id_set(space, "retained");
                if retained.is_empty() {
                    continue;
                }
                let space_restoring = id_time_map(space, "restoring");
                let space_tabs: HashMap<Id, TabState> = space
                    .get("tabs")
                    .and_then(Value::as_array)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|t| eval_stateless_tab(t, &space_restoring, now, &grace))
                    .map(|t| (t.id, t))
                    .collect();
                let has_unprotected = retained
                    .iter()
                    .any(|id| !space_tabs.get(id).is_some_and(|t| t.discard_protected));
                if has_unprotected {
                    let last_accessed = f64_field(space, "lastAccessedAt").unwrap_or(0.0);
                    candidates.push((space_id, last_accessed));
                }
            }
            candidates.sort_by(|a, b| a.1.total_cmp(&b.1));
            let evict_count = candidates.len().saturating_sub(max_spaces);
            let evicted: Vec<Id> = candidates
                .into_iter()
                .take(evict_count)
                .map(|(id, _)| id)
                .collect();
            write_id_array(&mut out, &evicted);
        }
        "protectedEngineIds" | "discardProtectedEngineIds" | "idleDiscardProtectedEngineIds" => {
            let tabs = parse_tabs(payload);
            let available = id_set(payload, "available");
            let ids: Vec<Id> = tabs
                .into_iter()
                .filter(|t| {
                    !t.is_closed
                        && available.contains(&t.id)
                        && match action {
                            "protectedEngineIds" => t.freeze_protected,
                            "discardProtectedEngineIds" => t.discard_protected,
                            _ => t.idle_discard_protected,
                        }
                })
                .map(|t| t.id)
                .collect();
            write_id_array(&mut out, &ids);
        }
        "activeSpaceEnginesToKeep" => {
            let tabs = parse_tabs(payload);
            let available = id_set(payload, "available");
            let active = text(payload, "active").and_then(parse_id);
            let history = id_list(payload, "history");
            let max_live = number(payload.get("maxLiveEngines"))
                .map_or(0, |n| usize::try_from(n).unwrap_or(0));
            let last_override = id_time_map(payload, "lastActiveAt");
            let discard_threshold_ms = f64_field(payload, "discardThresholdMs");
            let ids: Vec<Id> = active_space_engines_to_keep(
                &tabs,
                &available,
                active,
                &history,
                max_live,
                &last_override,
                discard_threshold_ms,
                now,
            )
            .into_iter()
            .collect();
            write_id_array(&mut out, &ids);
        }
        _ => out.extend_from_slice(b"[]"),
    }
    out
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
    fn tabs_lifecycle_plans_freeze_inactive_trim_active_trim_footprint_and_folder_discard() {
        let dir = std::env::temp_dir().join(format!("lilo-lifecycle-plan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let core = Core::open(&dir, |_| {}).unwrap();

        let s1 = "11111111-1111-1111-1111-111111111101";
        let s2 = "11111111-1111-1111-1111-111111111102";
        let t1 = "22222222-2222-2222-2222-222222222201";
        let t2 = "22222222-2222-2222-2222-222222222202";
        let t3 = "22222222-2222-2222-2222-222222222203";
        let t4 = "22222222-2222-2222-2222-222222222204";
        let folder = "33333333-3333-3333-3333-333333333301";
        call(&core, "spaces.put", &format!(r#"{{"id":"{s1}"}}"#));
        call(&core, "spaces.put", &format!(r#"{{"id":"{s2}"}}"#));
        call(
            &core,
            "tabs.create",
            &format!(
                r#"{{"space":"{s1}","tab":{{"id":"{t1}","url":"https://a.example/","title":"A"}}}}"#
            ),
        );
        call(
            &core,
            "tabs.create",
            &format!(
                r#"{{"space":"{s1}","tab":{{"id":"{t2}","url":"https://b.example/","title":"B","isPinned":true}}}}"#
            ),
        );
        call(
            &core,
            "tabs.create",
            &format!(
                r#"{{"space":"{s2}","tab":{{"id":"{t3}","url":"https://c.example/","title":"C"}}}}"#
            ),
        );
        call(
            &core,
            "folders.create",
            &format!(
                r##"{{"space":"{s1}","section":"unpinned","folder":{{"id":"{folder}","name":"F","color":"#112233"}}}}"##
            ),
        );
        call(
            &core,
            "tabs.create",
            &format!(
                r#"{{"space":"{s1}","parentFolderId":"{folder}","section":"unpinned","index":0,"tab":{{"id":"{t4}","url":"https://d.example/","title":"D"}}}}"#
            ),
        );

        let now = 1_000_000.0;
        // t1 idle 400s, t2 idle 500s (pinned + notifications allowed), t3 idle 200s, t4 idle 600s.
        call(
            &core,
            "permissions.set",
            r#"{"origin":"https://b.example","type":"notifications","allow":true}"#,
        );
        call(
            &core,
            "tabs.runtime",
            &format!(r#"{{"tab":"{t1}","lastActiveAt":{}}}"#, now - 400_000.0),
        );
        call(
            &core,
            "tabs.runtime",
            &format!(r#"{{"tab":"{t2}","lastActiveAt":{}}}"#, now - 500_000.0),
        );
        call(
            &core,
            "tabs.runtime",
            &format!(r#"{{"tab":"{t3}","lastActiveAt":{}}}"#, now - 200_000.0),
        );
        call(
            &core,
            "tabs.runtime",
            &format!(r#"{{"tab":"{t4}","lastActiveAt":{}}}"#, now - 600_000.0),
        );

        // 1. Freeze plan: threshold 300s -> t4 (oldest) then t1; t2 spared by notifications; t3 under threshold.
        let freeze_reply = call(
            &core,
            "tabs.lifecycle",
            &format!(
                r#"{{"mode":"freeze","now":{now},"freezeThresholdMs":300000,"spaces":[{{"space":"{s1}","live":["{t1}","{t2}","{t4}"]}},{{"space":"{s2}","live":["{t3}"]}}]}}"#
            ),
        );
        let freeze_val = json::parse(&freeze_reply).unwrap();
        let freeze_ids: Vec<&str> = freeze_val
            .get("freeze")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .filter_map(|e| text(e, "tab"))
            .collect();
        assert_eq!(freeze_ids, vec![t4, t1], "freeze order: {freeze_reply}");

        // 2. Footprint plan: t2 spared (pinned = idleDiscardProtected); returns oldest-first [t4, t1, t3].
        let foot_reply = call(
            &core,
            "tabs.lifecycle",
            &format!(
                r#"{{"mode":"footprint","now":{now},"spaces":[{{"space":"{s1}","live":["{t1}","{t2}","{t4}"]}},{{"space":"{s2}","live":["{t3}"]}}]}}"#
            ),
        );
        let foot_val = json::parse(&foot_reply).unwrap();
        let foot_ids: Vec<&str> = foot_val
            .get("discard")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .filter_map(|e| text(e, "tab"))
            .collect();
        assert_eq!(foot_ids, vec![t4, t1, t3], "footprint order: {foot_reply}");

        // 3. Inactive trim: maxHiddenSpaces=1 -> evicts s1 (older lastAccessedAt); freezesExcess=false -> discards t1, t2, t4.
        let trim_reply = call(
            &core,
            "tabs.lifecycle",
            &format!(
                r#"{{"mode":"inactiveTrim","now":{now},"policy":"foreground","maxHiddenSpaces":1,"maxRetainedPerSpace":1,"freezesExcess":false,"spaces":[{{"space":"{s1}","lastAccessedAt":100,"live":["{t1}","{t2}","{t4}"]}},{{"space":"{s2}","lastAccessedAt":200,"live":["{t3}"]}}]}}"#
            ),
        );
        let trim_val = json::parse(&trim_reply).unwrap();
        let evicted: Vec<&str> = trim_val
            .get("evictedSpaces")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(evicted, vec![s1]);
        let discarded: Vec<&str> = trim_val
            .get("discard")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .filter_map(|e| text(e, "tab"))
            .collect();
        assert_eq!(
            discarded,
            vec![t4, t2, t1],
            "oldest-first discard: {trim_reply}"
        );

        // 4. Active trim with freezesExcess=true and maxFrozenEngines=1: budget=1 keeps active t1, freezes t2, overflows t4 to discard.
        let active_reply = call(
            &core,
            "tabs.lifecycle",
            &format!(
                r#"{{"mode":"activeTrim","now":{now},"space":"{s1}","activeTab":"{t1}","live":["{t1}","{t2}","{t4}"],"maxLiveEngines":1,"maxFrozenEngines":1,"freezesExcess":true}}"#
            ),
        );
        let active_val = json::parse(&active_reply).unwrap();
        let active_discard: Vec<&str> = active_val
            .get("discard")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let active_freeze: Vec<&str> = active_val
            .get("freeze")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(
            active_discard,
            vec![t4],
            "oldest overflows maxFrozen: {active_reply}"
        );
        assert_eq!(
            active_freeze,
            vec![t2],
            "newer freezes within cap: {active_reply}"
        );

        // 5. Folder discard: returns [t4].
        let folder_reply = call(
            &core,
            "tabs.lifecycle",
            &format!(
                r#"{{"mode":"folderDiscard","now":{now},"space":"{s1}","folder":"{folder}","live":["{t1}","{t4}"],"activeTab":"{t1}"}}"#
            ),
        );
        assert!(
            folder_reply.contains(t4) && !folder_reply.contains(t1),
            "{folder_reply}"
        );

        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn stateless_evaluator_matches_coordinator_rules() {
        let a = "44444444-4444-4444-4444-444444444401";
        let b = "44444444-4444-4444-4444-444444444402";
        let reply = evaluate_stateless(
            format!(
                r#"{{"action":"retainedEngineIds","payload":{{"policy":"foreground","maxNormalRetainedPerSpace":1,"now":100000,"captureGraceMs":30000,"available":["{a}","{b}"],"tabs":[{{"id":"{a}","lastCaptureStoppedAt":90000}},{{"id":"{b}"}}]}}}}"#
            )
            .as_bytes(),
        );
        let text = String::from_utf8(reply).unwrap();
        assert!(text.contains(a) && text.contains(b), "{text}");
    }
}
