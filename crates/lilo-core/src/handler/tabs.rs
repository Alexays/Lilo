//! The profile's spaces, sidebar trees, activation, recently closed and archive. Ids are the app's UUIDs, a window its
//! number. A change replies `{"changed":{...}}`, with a `result` beside it when the action has one: `spaces` whose tree
//! changed, `tabs` with the new value of each field changed, `active` per window and space, `closed` when the recently
//! closed changed, `archive` by space, and `forget`, the tabs gone for good whose saved page state the app drops.
//! Each window showing a space the change touched also hears its sidebar patch through the change callback, and the app
//! hears the tabs the tree gained and lost, `{"held":{"added":[...],"removed":[...]}}`.

use std::collections::{HashMap, HashSet};
use std::io;

use lilo_store::favicons::{Favicons, List};
use lilo_store::history::site_host;
use lilo_store::settings::Settings;
use lilo_store::tabs::{
    Archived, Changes, Closed, Field, Folder, Id, ImportedSpace, Insert, Kind, Layout, NewNode,
    Node, Placed, Section, SpaceProps, Tab, Tabs,
};
use stitch_sdk::json::{self, Value};

use super::permissions;
use super::runtime::{GracePeriods, Overlay};
use super::{now_ms, number, text, time};

fn error(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn hex(byte: u8) -> Option<u128> {
    char::from(byte).to_digit(16).map(u128::from)
}

/// A UUID as Swift spells it, either case.
pub fn parse_id(text: &str) -> Option<Id> {
    let mut id: u128 = 0;
    let mut digits = 0;
    for (at, byte) in text.bytes().enumerate() {
        if matches!(at, 8 | 13 | 18 | 23) {
            if byte != b'-' {
                return None;
            }
            continue;
        }
        id = id << 4 | hex(byte)?;
        digits += 1;
    }
    (digits == 32 && text.len() == 36).then_some(id)
}

pub fn write_id(out: &mut Vec<u8>, id: Id) {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    out.push(b'"');
    for at in 0..32 {
        if matches!(at, 8 | 12 | 16 | 20) {
            out.push(b'-');
        }
        out.push(DIGITS[(id >> (124 - 4 * at) & 15) as usize]);
    }
    out.push(b'"');
}

/// Formats `id` as an uppercase UUID string matching Swift's `UUID.uuidString`.
pub fn format_id(id: Id) -> String {
    let mut buf = Vec::with_capacity(38);
    write_id(&mut buf, id);
    String::from_utf8(buf[1..buf.len() - 1].to_vec()).unwrap_or_default()
}

fn opt_id(out: &mut Vec<u8>, id: Option<Id>) {
    match id {
        Some(id) => write_id(out, id),
        None => out.extend_from_slice(b"null"),
    }
}

fn id_of(payload: &Value<'_>, key: &str) -> Option<Id> {
    text(payload, key).and_then(parse_id)
}

fn required(payload: &Value<'_>, key: &str) -> io::Result<Id> {
    id_of(payload, key).ok_or_else(|| error(&format!("missing {key}")))
}

fn window(payload: &Value<'_>) -> Option<u64> {
    number(payload.get("window")).and_then(|n| u64::try_from(n).ok())
}

fn flag(payload: &Value<'_>, key: &str) -> bool {
    payload.get(key).is_some_and(Value::truthy)
}

fn section(payload: &Value<'_>) -> Section {
    text(payload, "section")
        .and_then(Section::parse)
        .unwrap_or(Section::Unpinned)
}

/// The tab of `value`'s fields; a flag is set when true.
fn tab(value: &Value<'_>) -> Tab {
    let mut tab = Tab::default();
    for field in Field::ALL {
        if field.is_flag() {
            tab.set(field, flag(value, field.name()).then_some(""));
        } else {
            tab.set(field, text(value, field.name()));
        }
    }
    tab
}

/// The section a tab's own flags ask for.
fn tab_section(value: &Value<'_>) -> Section {
    if flag(value, "isPinned") {
        Section::Pinned
    } else if flag(value, "isBookmarked") {
        Section::Bookmarked
    } else {
        Section::Unpinned
    }
}

fn layout(value: &Value<'_>) -> Option<Layout> {
    if let Some(id) = id_of(value, "tabId") {
        return Some(Layout::Pane(id));
    }
    Some(Layout::Split {
        vertical: flag(value, "vertical"),
        ratio: value.get("ratio").and_then(Value::as_f64).unwrap_or(0.5),
        first: Box::new(layout(value.get("first")?)?),
        second: Box::new(layout(value.get("second")?)?),
    })
}

fn folder(value: &Value<'_>) -> Folder {
    Folder {
        name: text(value, "name").unwrap_or_default().into(),
        color: text(value, "color").unwrap_or("#5865f2").into(),
        collapsed: flag(value, "isCollapsed"),
        split: value.get("splitLayout").and_then(layout),
        lock: value.get("lock").and_then(|lock| match lock {
            Value::Null => None,
            lock => Some(flag(lock, "allowsBiometrics")),
        }),
        agent_owned: flag(value, "isAgentOwned"),
        ..Folder::default()
    }
}

/// A node of the app's: a folder has `children`.
fn new_node(value: &Value<'_>) -> Option<NewNode> {
    let id = id_of(value, "id")?;
    match value.get("children").and_then(Value::as_array) {
        Some(children) => Some(NewNode {
            id,
            kind: Kind::Folder(folder(value)),
            children: children.iter().filter_map(new_node).collect(),
        }),
        None => Some(NewNode {
            id,
            kind: Kind::Tab(tab(value)),
            children: Vec::new(),
        }),
    }
}

fn space_props(value: &Value<'_>) -> SpaceProps {
    let text = |key| text(value, key).unwrap_or_default().into();
    SpaceProps {
        name: text("name"),
        icon: text("icon"),
        color: text("color"),
        color_mode: text("colorMode"),
        material: text("material"),
        private: flag(value, "isPrivate"),
        sort_order: number(value.get("sortOrder")).unwrap_or(0),
        archive_after_hours: number(value.get("archiveAfterHours")).unwrap_or(12),
        created_at: number(value.get("createdAt")).unwrap_or(0),
        modified_at: number(value.get("modifiedAt")).unwrap_or(0),
    }
}

fn insert(payload: &Value<'_>) -> Insert {
    let index = |key| number(payload.get(key)).map(|n| usize::try_from(n).unwrap_or(0));
    match index("index") {
        Some(index) => Insert::Index(index),
        None => Insert::Anchored {
            fallback: index("fallbackIndex").unwrap_or(usize::MAX),
            before: id_of(payload, "insertBeforeId"),
            after: id_of(payload, "insertAfterId"),
        },
    }
}

fn ids(payload: &Value<'_>, key: &str) -> Vec<Id> {
    payload
        .get(key)
        .and_then(Value::as_array)
        .unwrap_or_default()
        .iter()
        .filter_map(Value::as_str)
        .filter_map(parse_id)
        .collect()
}

// MARK: - Writing

fn field_value(out: &mut Vec<u8>, field: Field, value: Option<&str>) {
    match (field.is_flag(), value) {
        (true, value) => out.extend_from_slice(if value.is_some() { b"true" } else { b"false" }),
        (false, Some(value)) => json::string(out, value),
        (false, None) => out.extend_from_slice(b"null"),
    }
}

/// `,"<field>":<value>` for each field the tab has, then its pin and bookmark.
fn tab_fields(out: &mut Vec<u8>, tab: &Tab, section: Section) {
    for (field, value) in tab.fields() {
        out.push(b',');
        json::string(out, field.name());
        out.push(b':');
        field_value(out, field, Some(value));
    }
    out.extend_from_slice(match section {
        Section::Pinned => b",\"isPinned\":true,\"isBookmarked\":false",
        Section::Unpinned => b",\"isPinned\":false,\"isBookmarked\":false",
        Section::Bookmarked => b",\"isPinned\":false,\"isBookmarked\":true",
    });
}

pub(super) fn write_layout(out: &mut Vec<u8>, layout: &Layout) {
    match layout {
        Layout::Pane(id) => {
            out.extend_from_slice(b"{\"tabId\":");
            write_id(out, *id);
            out.push(b'}');
        }
        Layout::Split {
            vertical,
            ratio,
            first,
            second,
        } => {
            out.extend_from_slice(if *vertical {
                b"{\"vertical\":true,\"ratio\":"
            } else {
                b"{\"vertical\":false,\"ratio\":"
            });
            json::number(out, *ratio);
            out.extend_from_slice(b",\"first\":");
            write_layout(out, first);
            out.extend_from_slice(b",\"second\":");
            write_layout(out, second);
            out.push(b'}');
        }
    }
}

fn place(out: &mut Vec<u8>, id: Id, parent: Option<Id>, section: Section, index: usize) {
    out.extend_from_slice(b"{\"id\":");
    write_id(out, id);
    out.extend_from_slice(b",\"parentFolderId\":");
    opt_id(out, parent);
    out.extend_from_slice(b",\"section\":");
    json::string(out, section.name());
    out.extend_from_slice(b",\"sortOrder\":");
    json::integer(out, index as u64);
}

/// A node of the sidebar: where it is, and its fields.
/// The names in `payload`'s `fields`.
fn field_names<'a>(payload: &'a Value<'_>) -> Vec<&'a str> {
    payload
        .get("fields")
        .and_then(Value::as_array)
        .unwrap_or_default()
        .iter()
        .filter_map(Value::as_str)
        .collect()
}

/// `{"id"}` and the `fields` asked for: a tab field's name or `spaceId`, `parentFolderId`, `section`, `sortOrder`,
/// `viewedAt`, `isPinned`, `isBookmarked`, `isHidden` (a locked folder holds it).
fn listed(out: &mut Vec<u8>, tabs: &Tabs, id: Id, node: &Node, tab: &Tab, fields: &[&str]) {
    out.extend_from_slice(b"{\"id\":");
    write_id(out, id);
    for &name in fields {
        out.push(b',');
        json::string(out, name);
        out.push(b':');
        let flag = match name {
            "spaceId" => {
                write_id(out, node.space);
                continue;
            }
            "parentFolderId" => {
                opt_id(out, node.parent);
                continue;
            }
            "section" => {
                json::string(out, node.section.name());
                continue;
            }
            "sortOrder" => {
                json::integer(out, tabs.index_of(id) as u64);
                continue;
            }
            "viewedAt" => {
                match node.viewed_at {
                    Some(viewed) => time(out, viewed),
                    None => out.extend_from_slice(b"null"),
                }
                continue;
            }
            // The layout of the split whose pane the tab is, or null.
            "split" => {
                match node
                    .parent
                    .and_then(|parent| tabs.node(parent)?.folder()?.split.as_ref())
                {
                    Some(layout) => write_layout(out, layout),
                    None => out.extend_from_slice(b"null"),
                }
                continue;
            }
            "isPinned" => node.section == Section::Pinned,
            "isBookmarked" => node.section == Section::Bookmarked,
            "isHidden" => {
                node.parent.is_some()
                    && tabs
                        .protecting_folder(id)
                        .and_then(|at| tabs.node(at)?.folder())
                        .is_some_and(|folder| folder.lock.is_some() && !folder.unlocked)
            }
            name => {
                match Field::ALL.into_iter().find(|field| field.name() == name) {
                    Some(field) => field_value(out, field, tab.get(field)),
                    None => out.extend_from_slice(b"null"),
                }
                continue;
            }
        };
        out.extend_from_slice(if flag { b"true" } else { b"false" });
    }
    out.push(b'}');
}

/// `,"name":...` and the folder's other fields.
fn folder_fields(out: &mut Vec<u8>, folder: &Folder) {
    out.extend_from_slice(b",\"name\":");
    json::string(out, &folder.name);
    out.extend_from_slice(b",\"color\":");
    json::string(out, &folder.color);
    out.extend_from_slice(if folder.collapsed {
        b",\"isCollapsed\":true"
    } else {
        b",\"isCollapsed\":false"
    });
    if let Some(layout) = &folder.split {
        out.extend_from_slice(b",\"splitLayout\":");
        write_layout(out, layout);
    }
    if let Some(biometrics) = folder.lock {
        out.extend_from_slice(if biometrics {
            b",\"lock\":{\"allowsBiometrics\":true}"
        } else {
            b",\"lock\":{\"allowsBiometrics\":false}"
        });
    }
    if folder.unlocked {
        out.extend_from_slice(b",\"isUnlocked\":true");
    }
    if folder.agent_owned {
        out.extend_from_slice(b",\"isAgentOwned\":true");
    }
}

fn placed(out: &mut Vec<u8>, placed: &Placed) {
    place(
        out,
        placed.id,
        placed.parent,
        placed.section,
        placed.index as usize,
    );
    out.extend_from_slice(b",\"spaceId\":");
    write_id(out, placed.space);
    out.extend_from_slice(b",\"tab\":{\"id\":");
    write_id(out, placed.id);
    tab_fields(out, &placed.tab, placed.section);
    out.extend_from_slice(b"}}");
}

fn closed(out: &mut Vec<u8>, closed: &Closed) {
    out.extend_from_slice(b"{\"id\":");
    json::integer(out, closed.id);
    out.extend_from_slice(b",\"closedAt\":");
    time(out, closed.at);
    out.extend_from_slice(b",\"tabs\":[");
    for (at, tab) in closed.tabs.iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        placed(out, tab);
    }
    out.push(b']');
    if let Some((space, tab)) = closed.window {
        out.extend_from_slice(b",\"window\":{\"spaceId\":");
        write_id(out, space);
        out.extend_from_slice(b",\"tabId\":");
        opt_id(out, tab);
        out.push(b'}');
    }
    out.push(b'}');
}

fn archived(out: &mut Vec<u8>, archived: &Archived) {
    out.extend_from_slice(b"{\"id\":");
    write_id(out, archived.id);
    out.extend_from_slice(b",\"spaceId\":");
    write_id(out, archived.space);
    out.extend_from_slice(b",\"archivedAt\":");
    time(out, archived.at);
    if let Some(index) = archived.index {
        out.extend_from_slice(b",\"index\":");
        json::integer(out, index.into());
    }
    out.extend_from_slice(b",\"tab\":{\"id\":");
    write_id(out, archived.id);
    tab_fields(out, &archived.tab, Section::Unpinned);
    out.extend_from_slice(b"}}");
}

fn space(out: &mut Vec<u8>, id: Id, props: &SpaceProps) {
    out.extend_from_slice(b"{\"id\":");
    write_id(out, id);
    for (key, value) in [
        ("name", &props.name),
        ("icon", &props.icon),
        ("color", &props.color),
        ("colorMode", &props.color_mode),
        ("material", &props.material),
    ] {
        out.push(b',');
        json::string(out, key);
        out.push(b':');
        json::string(out, value);
    }
    out.extend_from_slice(if props.private {
        b",\"isPrivate\":true"
    } else {
        b",\"isPrivate\":false"
    });
    for (key, value) in [
        ("sortOrder", props.sort_order),
        ("archiveAfterHours", props.archive_after_hours),
        ("createdAt", props.created_at),
        ("modifiedAt", props.modified_at),
    ] {
        out.push(b',');
        json::string(out, key);
        out.push(b':');
        time(out, value);
    }
    out.push(b'}');
}

fn id_list(out: &mut Vec<u8>, key: &str, ids: &[Id]) {
    if ids.is_empty() {
        return;
    }
    if out.last() != Some(&b'{') {
        out.push(b',');
    }
    json::string(out, key);
    out.extend_from_slice(b":[");
    for (at, &id) in ids.iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        write_id(out, id);
    }
    out.push(b']');
}

/// `"changed":{...}` of what an action changed: each changed field with its value now.
fn changed(out: &mut Vec<u8>, tabs: &Tabs, changes: &Changes) {
    out.extend_from_slice(b"\"changed\":{");
    id_list(out, "spaces", &changes.spaces);
    if !changes.tabs.is_empty() {
        if out.last() != Some(&b'{') {
            out.push(b',');
        }
        out.extend_from_slice(b"\"tabs\":{");
        let mut by_tab: Vec<(Id, Vec<Field>)> = Vec::new();
        for &(id, field) in &changes.tabs {
            match by_tab.iter_mut().find(|(tab, _)| *tab == id) {
                Some((_, fields)) => fields.push(field),
                None => by_tab.push((id, vec![field])),
            }
        }
        let mut first = true;
        for (id, fields) in by_tab {
            let Some(tab) = tabs.node(id).and_then(Node::tab) else {
                continue;
            };
            if !first {
                out.push(b',');
            }
            first = false;
            write_id(out, id);
            out.push(b':');
            for (at, field) in fields.into_iter().enumerate() {
                out.push(if at == 0 { b'{' } else { b',' });
                json::string(out, field.name());
                out.push(b':');
                field_value(out, field, tab.get(field));
            }
            out.push(b'}');
        }
        out.push(b'}');
    }
    if !changes.active.is_empty() {
        if out.last() != Some(&b'{') {
            out.push(b',');
        }
        out.extend_from_slice(b"\"active\":[");
        for (at, &(window, space, tab)) in changes.active.iter().enumerate() {
            if at > 0 {
                out.push(b',');
            }
            out.extend_from_slice(b"{\"window\":");
            json::integer(out, window);
            out.extend_from_slice(b",\"space\":");
            write_id(out, space);
            out.extend_from_slice(b",\"tab\":");
            opt_id(out, tab);
            out.push(b'}');
        }
        out.push(b']');
    }
    if changes.closed {
        if out.last() != Some(&b'{') {
            out.push(b',');
        }
        out.extend_from_slice(b"\"closed\":true");
    }
    let closed_tabs = closed_tab_ids(tabs, changes);
    id_list(out, "closedTabs", &closed_tabs);
    id_list(out, "archive", &changes.archive);
    id_list(out, "forget", &changes.forget);
    out.push(b'}');
}

fn closed_tab_ids(tabs: &Tabs, changes: &Changes) -> Vec<Id> {
    let mut closed_tabs = Vec::new();
    for &(_, id, is_folder) in &changes.left {
        if !is_folder && tabs.node(id).is_none() && !closed_tabs.contains(&id) {
            closed_tabs.push(id);
        }
    }
    for &(id, field) in &changes.tabs {
        if field == Field::Closed
            && tabs.node(id).and_then(Node::tab).is_some_and(Tab::closed)
            && !closed_tabs.contains(&id)
        {
            closed_tabs.push(id);
        }
    }
    closed_tabs
}

fn imported_space(value: &Value<'_>) -> Option<ImportedSpace> {
    let id = id_of(value, "id")?;
    let state = value.get("state").unwrap_or(&Value::Null);
    let tree = state.get("tree").unwrap_or(&Value::Null);
    let viewed_at: HashMap<Id, i64> = state
        .get("viewedAt")
        .and_then(Value::as_object)
        .unwrap_or_default()
        .iter()
        .filter_map(|(id, at)| Some((parse_id(id)?, number(Some(at))?)))
        .collect();
    Some(ImportedSpace {
        id,
        props: space_props(value),
        roots: Section::ALL
            .into_iter()
            .map(|section| {
                let nodes = tree
                    .get(section.name())
                    .and_then(Value::as_array)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(new_node)
                    .collect();
                (section, nodes)
            })
            .collect(),
        active: id_of(state, "activeTabId"),
        history: ids(state, "activationHistory"),
        viewed_at,
    })
}

fn imported_archive(value: &Value<'_>) -> Option<Archived> {
    let mut tab = Tab::default();
    tab.set(Field::Url, Some(text(value, "url")?));
    tab.set(Field::Title, text(value, "title"));
    Some(Archived {
        id: id_of(value, "id")?,
        space: id_of(value, "spaceId")?,
        at: number(value.get("archivedAt"))?,
        index: number(value.get("index")).and_then(|n| u32::try_from(n).ok()),
        tab,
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

/// Evaluates tab freeze/discard/idle-discard protection and `lastActiveAt` directly from `lilo-core`'s durable tab
/// tree, in-memory runtime overlay, and site permissions store in a single call per profile.
pub(super) fn lifecycle(
    tabs: &Tabs,
    runtime: &Overlay,
    permissions: &Settings,
    payload: &Value<'_>,
    out: &mut Vec<u8>,
) {
    let only: HashSet<Id> = ids(payload, "tabs").into_iter().collect();
    let now = payload
        .get("now")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .unwrap_or_else(|| now_ms() as f64);
    let default_grace = GracePeriods::default();
    let grace = GracePeriods {
        audio_ms: payload
            .get("audioGraceMs")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
            .unwrap_or(default_grace.audio_ms),
        capture_ms: payload
            .get("captureGraceMs")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
            .unwrap_or(default_grace.capture_ms),
        restoration_ms: payload
            .get("restorationGraceMs")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
            .unwrap_or(default_grace.restoration_ms),
        card_pause_ms: payload
            .get("cardPauseGraceMs")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
            .unwrap_or(default_grace.card_pause_ms),
    };
    let restoring: HashMap<Id, f64> = payload
        .get("restoring")
        .and_then(Value::as_object)
        .map(|entries| {
            entries
                .iter()
                .filter_map(|(k, v)| Some((parse_id(k)?, v.as_f64().filter(|n| n.is_finite())?)))
                .collect()
        })
        .unwrap_or_default();

    out.push(b'[');
    for (at, space) in ids(payload, "spaces").into_iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        let space_info = tabs.space(space);
        let is_private = space_info.is_some_and(|s| s.props.private);
        out.extend_from_slice(b"{\"space\":");
        write_id(out, space);
        out.extend_from_slice(b",\"lastActive\":");
        opt_id(
            out,
            space_info.and_then(|item| item.history().last().copied()),
        );
        out.extend_from_slice(b",\"tabs\":[");
        let mut first = true;
        tabs.walk(space, |id, node, _| {
            let Some(tab) = node.tab().filter(|_| only.contains(&id)) else {
                return;
            };
            if !first {
                out.push(b',');
            }
            first = false;
            let is_closed = tab.closed();
            let is_pinned = node.section == Section::Pinned;
            let never_sleep = tab.get(Field::NeverSleep).is_some();
            let (freeze_protected, discard_protected, idle_discard_protected, last_active_at) =
                runtime.lifecycle_flags(
                    id,
                    never_sleep,
                    is_pinned,
                    restoring.get(&id).copied(),
                    now,
                    &grace,
                );
            let allows_notifications = !is_private
                && tab
                    .get(Field::Url)
                    .and_then(permission_origin_key)
                    .is_some_and(|origin| {
                        permissions::decision(permissions, &origin, "notifications") == Some(true)
                    });
            out.extend_from_slice(b"{\"id\":");
            write_id(out, id);
            out.extend_from_slice(if is_closed {
                b",\"isClosed\":true"
            } else {
                b",\"isClosed\":false"
            });
            out.extend_from_slice(if is_pinned {
                b",\"isPinned\":true"
            } else {
                b",\"isPinned\":false"
            });
            out.extend_from_slice(if freeze_protected {
                b",\"freezeProtected\":true"
            } else {
                b",\"freezeProtected\":false"
            });
            out.extend_from_slice(if discard_protected {
                b",\"discardProtected\":true"
            } else {
                b",\"discardProtected\":false"
            });
            out.extend_from_slice(if idle_discard_protected {
                b",\"idleDiscardProtected\":true"
            } else {
                b",\"idleDiscardProtected\":false"
            });
            out.extend_from_slice(if allows_notifications {
                b",\"allowsNotifications\":true"
            } else {
                b",\"allowsNotifications\":false"
            });
            if last_active_at > 0.0 {
                out.extend_from_slice(b",\"lastActiveAt\":");
                json::number(out, last_active_at);
            }
            out.push(b'}');
        });
        out.extend_from_slice(b"]}");
    }
    out.push(b']');
}

/// Runs a tabs action; a change ends its reply with what it changed, posts each touched window's sidebar patch to its
/// page, then adds to `held` the tabs the tree gained and lost, `{"held":{"added":[...],"removed":[...]}}`.
pub(super) fn run(
    tabs: &mut Tabs,
    favicons: &mut Favicons,
    runtime: &mut Overlay,
    message: &Value<'_>,
    out: &mut Vec<u8>,
    held: &mut Vec<Vec<u8>>,
) -> io::Result<()> {
    let now = now_ms();
    let action = text(message, "action").unwrap_or_default();
    let payload = message.get("payload").unwrap_or(&Value::Null);
    let result = if SIDEBAR_ACTIONS.contains(&action) {
        sidebar_action(tabs, action, message, payload, out, now)
    } else {
        act(tabs, favicons, runtime, action, payload, out, now)
    };
    // A failed action's partial changes are kept and logged as made.
    let changes = tabs.finish(now)?;
    for id in closed_tab_ids(tabs, &changes)
        .into_iter()
        .chain(changes.forget.iter().copied())
    {
        runtime.remove(id);
    }
    for (window, space) in tabs.shown() {
        let mut patch = Vec::new();
        super::sidebar::patch(&mut patch, tabs, favicons, runtime, &changes, window, space);
        if !patch.is_empty() {
            crate::chrome::post(window, &patch);
        }
    }
    self::held(tabs, &changes, held);
    result?;
    if matches!(
        action,
        "spaces.list"
            | "tabs.space"
            | "tabs.subtree"
            | "tabs.state"
            | "tabs.initialState"
            | "tabs.get"
            | "tabs.protectingFolder"
            | "tabs.switcher"
            | "tabs.list"
            | "tabs.children"
            | "folders.list"
            | "windows.show"
            | "windows.close"
            | "closed.list"
            | "archive.candidates"
            | "archive.list"
            | "archive.state"
    ) {
        return Ok(());
    }
    let had_result = !out.is_empty();
    let mut reply = Vec::with_capacity(64 + out.len());
    reply.push(b'{');
    changed(&mut reply, tabs, &changes);
    if had_result {
        reply.extend_from_slice(b",\"result\":");
        reply.append(out);
    }
    reply.push(b'}');
    *out = reply;
    Ok(())
}

/// Tells which tabs the tree holds now that it did not, and which it no longer holds: the app keeps from them which
/// profile holds each tab. A failed action's partial changes count too.
fn held(tabs: &Tabs, changes: &Changes, notices: &mut Vec<Vec<u8>>) {
    let mut added = Vec::new();
    for &id in &changes.entered {
        match tabs.node(id) {
            Some(node) if node.tab().is_some() => added.push(id),
            Some(_) => tabs.walk_folder(id, |id, node, _| {
                if node.tab().is_some() {
                    added.push(id);
                }
            }),
            None => {}
        }
    }
    let removed: Vec<Id> = changes
        .left
        .iter()
        .filter(|&&(_, id, is_folder)| !is_folder && tabs.node(id).is_none())
        .map(|&(_, id, _)| id)
        .collect();
    if added.is_empty() && removed.is_empty() {
        return;
    }
    let mut notice = b"{\"held\":{".to_vec();
    id_list(&mut notice, "added", &added);
    id_list(&mut notice, "removed", &removed);
    notice.extend_from_slice(b"}}");
    notices.push(notice);
}

/// The chrome's sidebar actions, its messages as posted with its `window` beside the payload.
pub(super) const SIDEBAR_ACTIONS: [&str; 5] = [
    "switchTab",
    "renameTab",
    "commitSidebarDrop",
    "updateTabFolder",
    "setTabFolderCollapsed",
];

/// Runs a sidebar action on what the space the window shows holds, by lilo-core's own record of it, anything else being
/// ignored. The reply's `result` is the tab `switchTab` activated, or the folder `setTabFolderCollapsed` collapsed.
fn sidebar_action(
    tabs: &mut Tabs,
    action: &str,
    message: &Value<'_>,
    payload: &Value<'_>,
    out: &mut Vec<u8>,
    now: i64,
) -> io::Result<()> {
    let window = window(message).unwrap_or(0);
    let Some((_, space)) = tabs.shown().find(|&(shown, _)| shown == window) else {
        return Ok(());
    };
    let here = |tabs: &Tabs, id: Id| tabs.node(id).is_some_and(|node| node.space == space);
    let tab_here = |tabs: &Tabs, id: Id| {
        here(tabs, id) && tabs.node(id).is_some_and(|node| node.tab().is_some())
    };
    let folder_here = |tabs: &Tabs, id: Id| {
        here(tabs, id) && tabs.node(id).is_some_and(|node| node.folder().is_some())
    };
    match (action, text(payload, "type")) {
        ("switchTab", _) => {
            let id = required(payload, "id")?;
            if tab_here(tabs, id) {
                tabs.activate(window, space, id, now)?;
                write_id(out, id);
            }
        }
        ("renameTab", _) => {
            let id = required(payload, "id")?;
            if tab_here(tabs, id) {
                tabs.rename(id, text(payload, "title"))?;
            }
        }
        ("updateTabFolder" | "setTabFolderCollapsed", _) => {
            let id = required(payload, "id")?;
            if !folder_here(tabs, id) {
                return Ok(());
            }
            let collapse = payload.get("collapsed").map(Value::truthy);
            tabs.edit_folder(id, |folder| {
                if let Some(name) = text(payload, "name") {
                    folder.name = name.into();
                }
                if let Some(color) = text(payload, "color") {
                    folder.color = color.into();
                }
                if let Some(collapse) = collapse {
                    folder.collapsed = collapse;
                }
            })?;
            if collapse == Some(true) {
                write_id(out, id);
            }
        }
        // `{kind, id, section, parentFolderId?, fallbackIndex, insertBeforeId?, insertAfterId?}`: the bookmarks take a
        // tab at their root only. A drop is placed by its neighbors, never by a bare index.
        ("commitSidebarDrop", Some("insert")) => {
            let id = required(payload, "id")?;
            let parent = id_of(payload, "parentFolderId");
            if !here(tabs, id)
                || parent.is_some_and(|parent| !folder_here(tabs, parent))
                || payload.get("index").is_some()
                || payload.get("fallbackIndex").is_none()
            {
                return Ok(());
            }
            if text(payload, "section") == Some("bookmarked") {
                if parent.is_none() && tab_here(tabs, id) {
                    tabs.move_to_bookmarked(id, insert(payload), now)?;
                }
            } else if matches!(text(payload, "section"), Some("pinned" | "unpinned")) {
                tabs.move_item(id, parent, section(payload), insert(payload), now)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn act(
    tabs: &mut Tabs,
    favicons: &mut Favicons,
    runtime: &Overlay,
    action: &str,
    payload: &Value<'_>,
    out: &mut Vec<u8>,
    now: i64,
) -> io::Result<()> {
    let tab_id = || required(payload, "tab");
    match action {
        // `{"window","space"}`: the window shows the space, or none when null; its sidebar hears the changes there.
        "windows.show" => tabs.show(
            window(payload).ok_or_else(|| error("missing window"))?,
            id_of(payload, "space"),
        ),
        // The window closes and its active tabs go; the recently closed keeps the space it showed and its active tab
        // unless `recent` is false.
        "windows.close" => {
            tabs.close_window(
                window(payload).ok_or_else(|| error("missing window"))?,
                payload.get("recent").is_none_or(Value::truthy),
                now,
            );
        }
        // Posts the window's chrome the space's whole sidebar as the window shows it, the `browserStateChanged` event;
        // `transitionId` and `profileId` go in as given.
        "tabs.state" => {
            let space = required(payload, "space")?;
            if tabs.space(space).is_none() {
                return Err(error(lilo_store::tabs::SPACE_NOT_FOUND));
            }
            let extra: Vec<(&str, &str)> = ["transitionId", "profileId"]
                .into_iter()
                .filter_map(|key| Some((key, text(payload, key)?)))
                .collect();
            let window = window(payload).unwrap_or(0);
            let mut state = Vec::new();
            super::sidebar::state(&mut state, tabs, favicons, runtime, window, space, &extra);
            crate::chrome::post(window, &state);
        }
        // The sidebar fields of the chrome's initial state, as `tabs.state` writes them, with no braces around; each tab
        // carries its runtime overlay fields from `lilo-core` (plus any extra `runtime` fields passed in).
        "tabs.initialState" => {
            let space = required(payload, "space")?;
            if tabs.space(space).is_none() {
                return Err(error(lilo_store::tabs::SPACE_NOT_FOUND));
            }
            super::sidebar::initial_state(
                out,
                tabs,
                favicons,
                runtime,
                window(payload).unwrap_or(0),
                space,
                payload.get("runtime"),
            );
        }
        // The folder that hides `tab` (see `Tabs::protecting_folder`): its id and fields, or null.
        "tabs.protectingFolder" => match tabs.protecting_folder(tab_id()?) {
            Some(id) => {
                out.extend_from_slice(b"{\"id\":");
                write_id(out, id);
                folder_fields(
                    out,
                    tabs.node(id)
                        .and_then(|node| node.folder())
                        .expect("a folder"),
                );
                out.push(b'}');
            }
            None => out.extend_from_slice(b"null"),
        },
        // One tab: where it is and its fields, or null; only the `fields` asked for (see `listed`) when given.
        "tabs.get" => match tabs.node(tab_id()?).filter(|node| node.tab().is_some()) {
            Some(item) if payload.get("fields").is_some() => {
                let tab = item.tab().expect("a tab");
                listed(out, tabs, tab_id()?, item, tab, &field_names(payload));
            }
            Some(item) => {
                let id = tab_id()?;
                place(out, id, item.parent, item.section, tabs.index_of(id));
                out.extend_from_slice(b",\"spaceId\":");
                write_id(out, item.space);
                tab_fields(out, item.tab().expect("a tab"), item.section);
                out.push(b'}');
            }
            None => out.extend_from_slice(b"null"),
        },
        // The tabs of `space`, or of every space by sort order, or those under `folder` of `space` at any depth, in sidebar
        // order: `id` and the `fields` asked for (see `listed`). `open` leaves the closed ones out.
        "tabs.list" => {
            let fields = field_names(payload);
            let open = flag(payload, "open");
            let folder = id_of(payload, "folder");
            let space = id_of(payload, "space");
            let in_space = |node: &Node| {
                node.folder().is_some() && space.is_none_or(|space| space == node.space)
            };
            if folder.is_some_and(|id| !tabs.node(id).is_some_and(in_space)) {
                return Err(error("folder not found"));
            }
            let spaces = if let Some(space) = space {
                vec![space]
            } else {
                let mut spaces: Vec<_> = tabs
                    .spaces()
                    .map(|(space, item)| (item.props.sort_order, space))
                    .collect();
                spaces.sort_unstable();
                spaces.into_iter().map(|(_, id)| id).collect()
            };
            out.push(b'[');
            let mut visit = |id, node: &Node, _| {
                let Some(tab) = node.tab().filter(|tab| !open || !tab.closed()) else {
                    return;
                };
                if out.len() > 1 {
                    out.push(b',');
                }
                listed(out, tabs, id, node, tab, &fields);
            };
            match folder {
                Some(folder) => tabs.walk_folder(folder, &mut visit),
                None => spaces
                    .into_iter()
                    .for_each(|space| tabs.walk(space, &mut visit)),
            }
            out.push(b']');
        }
        // The folders of `space`, or those under its `folder` at any depth, in sidebar order: their place and fields.
        "folders.list" => {
            let space = required(payload, "space")?;
            out.push(b'[');
            let mut visit = |id, node: &Node, index| {
                let Some(folder) = node.folder() else { return };
                if out.len() > 1 {
                    out.push(b',');
                }
                place(out, id, node.parent, node.section, index);
                folder_fields(out, folder);
                out.push(b'}');
            };
            match id_of(payload, "folder") {
                Some(folder) if tabs.node(folder).is_some_and(|node| node.space == space) => {
                    tabs.walk_folder(folder, &mut visit);
                }
                Some(_) => {}
                None => tabs.walk(space, &mut visit),
            }
            out.push(b']');
        }
        // The nodes right under `folder` of `space`, or the roots of `space`, in sidebar order: their place and `kind`.
        "tabs.children" => {
            let space = required(payload, "space")?;
            let parent = id_of(payload, "folder");
            out.push(b'[');
            for section in Section::ALL {
                for (index, &id) in tabs.children(space, parent, section).iter().enumerate() {
                    let Some(node) = tabs.node(id).filter(|node| node.space == space) else {
                        continue;
                    };
                    if out.len() > 1 {
                        out.push(b',');
                    }
                    place(out, id, node.parent, node.section, index);
                    out.extend_from_slice(if node.tab().is_some() {
                        b",\"kind\":\"tab\"}"
                    } else {
                        b",\"kind\":\"folder\"}"
                    });
                }
                // A folder's children are one list, whatever the section.
                if parent.is_some() {
                    break;
                }
            }
            out.push(b']');
        }
        "spaces.list" => {
            let mut spaces: Vec<_> = tabs.spaces().collect();
            spaces.sort_unstable_by_key(|(id, space)| (space.props.sort_order, *id));
            out.push(b'[');
            for (at, (id, item)) in spaces.into_iter().enumerate() {
                if at > 0 {
                    out.push(b',');
                }
                space(out, id, &item.props);
            }
            out.push(b']');
        }
        "spaces.put" => tabs.put_space_props(required(payload, "id")?, space_props(payload)),
        "spaces.remove" => tabs.delete_space(required(payload, "id")?),
        // `{"space","active","history"}`: the tab `window` shows there and the activation history, newest last.
        "tabs.space" => {
            let space = required(payload, "space")?;
            let item = tabs
                .space(space)
                .ok_or_else(|| error(lilo_store::tabs::SPACE_NOT_FOUND))?;
            out.extend_from_slice(b"{\"space\":");
            write_id(out, space);
            out.extend_from_slice(b",\"active\":");
            opt_id(
                out,
                window(payload).and_then(|window| tabs.active(window, space)),
            );
            out.extend_from_slice(b",\"history\":");
            write_ids(out, item.history());
            out.push(b'}');
        }
        // The Control-Tab switcher's rows in one call: `ids` in priority order, then (when `space` is given) that
        // space's activation history reversed and its sidebar tabs, deduplicated up to `limit`. Closed tabs, spaces
        // outside `allowedSpaces`, and tabs in locked folders are skipped; `active` in a locked folder keeps its row
        // under the folder's name with an empty URL and favicon.
        "tabs.switcher" => {
            let limit = number(payload.get("limit"))
                .map_or(usize::MAX, |n| usize::try_from(n).unwrap_or(0));
            let active = id_of(payload, "active");
            let space = id_of(payload, "space");
            let allowed: HashSet<Id> = ids(payload, "allowedSpaces").into_iter().collect();
            let mut seen = HashSet::new();
            let mut count = 0usize;
            out.push(b'[');
            let mut emit = |id: Id| -> bool {
                if count >= limit {
                    return false;
                }
                if !seen.insert(id) {
                    return true;
                }
                let Some(node) = tabs.node(id) else {
                    return true;
                };
                let Some(tab) = node.tab().filter(|tab| !tab.closed()) else {
                    return true;
                };
                if !allowed.contains(&node.space) {
                    return true;
                }
                let locked_folder = tabs
                    .protecting_folder(id)
                    .and_then(|folder_id| tabs.node(folder_id)?.folder())
                    .filter(|folder| folder.lock.is_some() && !folder.unlocked);
                if locked_folder.is_some() && Some(id) != active {
                    return true;
                }
                if count > 0 {
                    out.push(b',');
                }
                count += 1;
                out.extend_from_slice(b"{\"id\":");
                write_id(out, id);
                out.extend_from_slice(b",\"spaceId\":");
                write_id(out, node.space);
                if let Some(folder) = locked_folder {
                    out.extend_from_slice(b",\"title\":");
                    json::string(out, &folder.name);
                    out.extend_from_slice(
                        b",\"url\":\"\",\"faviconDataURL\":\"\",\"kind\":\"web\",\"cwd\":\"\",\"locked\":true}",
                    );
                    return count < limit;
                }
                let title = tab
                    .get(Field::CustomTitle)
                    .or_else(|| tab.get(Field::Title))
                    .unwrap_or("");
                let url = tab.get(Field::Url).unwrap_or("");
                let kind = tab.get(Field::Kind).unwrap_or("web");
                let cwd = tab.get(Field::Cwd).unwrap_or("");
                out.extend_from_slice(b",\"title\":");
                json::string(out, title);
                out.extend_from_slice(b",\"url\":");
                json::string(out, url);
                out.extend_from_slice(b",\"faviconDataURL\":");
                let site = site_host(url);
                let partition = tabs
                    .space(node.space)
                    .is_some_and(|space| space.props.private)
                    .then(|| super::sidebar::id_text(node.space));
                if let Some(icon) = (!site.is_empty())
                    .then(|| favicons.get(&lilo_store::favicons::key(partition.as_deref(), &site)))
                    .flatten()
                {
                    icon.write_data_url(out);
                } else {
                    out.extend_from_slice(b"\"\"");
                }
                out.extend_from_slice(b",\"kind\":");
                json::string(out, kind);
                out.extend_from_slice(b",\"cwd\":");
                json::string(out, cwd);
                out.push(b'}');
                count < limit
            };
            let mut more = limit > 0;
            for id in ids(payload, "ids") {
                if !more {
                    break;
                }
                more = emit(id);
            }
            if more && let Some(space) = space {
                if let Some(item) = tabs.space(space) {
                    for &id in item.history().iter().rev() {
                        if !more {
                            break;
                        }
                        more = emit(id);
                    }
                }
                if more {
                    tabs.walk(space, |id, _, _| {
                        let _ = emit(id);
                    });
                }
            }
            out.push(b']');
        }
        "tabs.subtree" => {
            let id = required(payload, "id")?;
            let (Some(tree), Some(node)) = (tabs.subtree(id), tabs.node(id)) else {
                out.extend_from_slice(b"null");
                return Ok(());
            };
            subtree(out, &tree);
            // The root's section, which `tabs.adopt` takes beside the node.
            out.pop();
            out.extend_from_slice(b",\"section\":");
            json::string(out, node.section.name());
            out.push(b'}');
        }
        "tabs.create" => {
            let value = payload.get("tab").unwrap_or(&Value::Null);
            let space = required(payload, "space")?;
            let id = required(value, "id")?;
            let activate = window(payload).filter(|_| flag(payload, "activate"));
            tabs.create_tab(space, id, tab(value), tab_section(value), activate, now)?;
            if payload.get("index").is_some() || payload.get("fallbackIndex").is_some() {
                let section = section(payload);
                if section == Section::Bookmarked {
                    tabs.move_to_bookmarked(id, insert(payload), now)?;
                } else {
                    tabs.move_item(
                        id,
                        id_of(payload, "parentFolderId"),
                        section,
                        insert(payload),
                        now,
                    )?;
                }
            }
        }
        "tabs.activate" => tabs.activate(
            window(payload).unwrap_or(0),
            required(payload, "space")?,
            tab_id()?,
            now,
        )?,
        "tabs.deactivate" => {
            tabs.deactivate(
                window(payload).unwrap_or(0),
                required(payload, "space")?,
                now,
            );
        }
        // `fields`, values only the app held, go into the recently closed record; gitBranch falls back to the overlay.
        "tabs.close" => {
            let id = tab_id()?;
            let fields_val = payload.get("fields").unwrap_or(&Value::Null);
            let mut fields: Vec<(Field, Option<&str>)> = Field::ALL
                .into_iter()
                .filter_map(|field| Some((field, Some(fields_val.get(field.name())?.as_str()?))))
                .collect();
            if !fields.iter().any(|(f, _)| *f == Field::GitBranch)
                && let Some(branch) = runtime.git_branch(id)
            {
                fields.push((Field::GitBranch, Some(branch)));
            }
            tabs.close(id, flag(payload, "record"), &fields, now)?;
        }
        // Sets the fields given; null clears one.
        "tabs.update" => {
            let fields: Vec<(Field, Option<&str>)> = Field::ALL
                .into_iter()
                .filter(|field| !field.is_flag())
                .filter_map(|field| match payload.get(field.name())? {
                    Value::Null => Some((field, None)),
                    value => Some((field, value.as_str())),
                })
                .collect();
            tabs.update(tab_id()?, &fields)?;
        }
        "tabs.pin" => tabs.set_pinned(tab_id()?, flag(payload, "pinned"), now)?,
        "tabs.bookmark" => tabs.set_bookmarked(tab_id()?, flag(payload, "bookmarked"), now)?,
        "tabs.setHome" => tabs.set_home(tab_id()?, text(payload, "url"))?,
        "tabs.neverSleep" => tabs.set_never_sleep(tab_id()?, flag(payload, "neverSleep"))?,
        "tabs.move" => tabs.move_item(
            required(payload, "id")?,
            id_of(payload, "parentFolderId"),
            section(payload),
            insert(payload),
            now,
        )?,
        "tabs.moveToBookmarked" => tabs.move_to_bookmarked(tab_id()?, insert(payload), now)?,
        "tabs.split" => tabs.split(
            tab_id()?,
            required(payload, "target")?,
            flag(payload, "vertical"),
            flag(payload, "before"),
            required(payload, "folderId")?,
            now,
        )?,
        "tabs.replacePane" => tabs.replace_pane(required(payload, "target")?, tab_id()?, now)?,
        "tabs.unsplit" => tabs.unsplit(tab_id()?, now)?,
        "tabs.import" => {
            let section = section(payload);
            let nodes = payload
                .get("nodes")
                .and_then(Value::as_array)
                .unwrap_or_default()
                .iter()
                .filter_map(|value| {
                    let node = new_node(value)?;
                    let section =
                        if matches!(node.kind, Kind::Tab(_)) && flag(value, "isBookmarked") {
                            Section::Bookmarked
                        } else {
                            section
                        };
                    Some((section, node))
                })
                .collect();
            tabs.import_nodes(required(payload, "space")?, nodes, now)?;
        }
        "tabs.moveToSpace" => tabs.move_to_space(
            required(payload, "id")?,
            required(payload, "space")?,
            flag(payload, "allowsPinned"),
            now,
        )?,
        // The target's half of a move from another profile: idempotent by the node's id.
        "tabs.adopt" => {
            let node = payload
                .get("node")
                .and_then(new_node)
                .ok_or_else(|| error("missing node"))?;
            tabs.adopt(
                required(payload, "space")?,
                node,
                section(payload),
                flag(payload, "allowsPinned"),
                flag(payload, "keepsBookmark"),
                now,
            )?;
        }
        // The source's half: idempotent too.
        "tabs.remove" => tabs.remove_node(required(payload, "id")?, now),
        "folders.create" => {
            let value = payload.get("folder").unwrap_or(&Value::Null);
            tabs.create_folder(
                required(payload, "space")?,
                required(value, "id")?,
                folder(value),
                section(payload),
                id_of(payload, "parentFolderId"),
            )?;
        }
        // Sets the fields given: `name`, `color`, `isCollapsed`, `lock` (null drops it), `allowsBiometrics` on a lock,
        // `isUnlocked` on a lock, which opens the folder.
        "folders.update" => {
            let id = required(payload, "folder")?;
            tabs.edit_folder(id, |folder| {
                if let Some(name) = text(payload, "name") {
                    folder.name = name.into();
                }
                if let Some(color) = text(payload, "color") {
                    folder.color = color.into();
                }
                if let Some(collapsed) = payload.get("isCollapsed") {
                    folder.collapsed = collapsed.truthy();
                }
                if let Some(lock) = payload.get("lock") {
                    folder.lock = match lock {
                        Value::Null => None,
                        lock => Some(flag(lock, "allowsBiometrics")),
                    };
                }
                if let (Some(biometrics), Some(lock)) =
                    (payload.get("allowsBiometrics"), folder.lock.as_mut())
                {
                    *lock = biometrics.truthy();
                }
                if let (Some(unlocked), true) = (payload.get("isUnlocked"), folder.lock.is_some()) {
                    folder.unlocked = unlocked.truthy();
                    if folder.unlocked {
                        folder.collapsed = false;
                    }
                }
            })?;
        }
        "folders.layout" => {
            let layout = payload
                .get("layout")
                .and_then(layout)
                .ok_or_else(|| error("missing layout"))?;
            tabs.set_layout(required(payload, "folder")?, layout, now)?;
        }
        "folders.delete" => {
            let id = required(payload, "folder")?;
            if flag(payload, "withTabs") {
                tabs.delete_folder_with_tabs(id, now)?;
            } else {
                tabs.delete_folder(id, now)?;
            }
        }
        // Newest first. With `reopenableIn`, only those a window showing that space (or none) reopens: none in another
        // private space; `limit` caps them.
        "closed.list" => {
            let here = payload
                .get("reopenableIn")
                .map(|space| space.as_str().and_then(parse_id));
            let limit = number(payload.get("limit"))
                .map_or(usize::MAX, |n| usize::try_from(n).unwrap_or(0));
            let reopenable = |entry: &&Closed| {
                here.is_none_or(|here| {
                    entry.spaces().all(|space| {
                        Some(space) == here || !tabs.space(space).is_some_and(|s| s.props.private)
                    })
                })
            };
            out.push(b'[');
            for (at, entry) in tabs
                .recently_closed()
                .rev()
                .filter(reopenable)
                .take(limit)
                .enumerate()
            {
                if at > 0 {
                    out.push(b',');
                }
                closed(out, entry);
            }
            out.push(b']');
        }
        "closed.push" => {
            let value = payload.get("tab").unwrap_or(&Value::Null);
            tabs.push_closed_page(
                required(payload, "space")?,
                required(value, "id")?,
                tab(value),
                now,
            )?;
        }
        // The `result` is the reopened entry, the newest without `entry`; a closed window's comes back unchanged.
        "closed.reopen" => {
            let entry = number(payload.get("entry")).and_then(|n| u64::try_from(n).ok());
            let Some(mut entry) = tabs
                .recently_closed()
                .rev()
                .find(|closed| entry.is_none_or(|entry| closed.id == entry))
                .cloned()
            else {
                return Err(error(lilo_store::tabs::NOT_FOUND));
            };
            entry.tabs = tabs.reopen(
                entry.id,
                id_of(payload, "fallbackSpace"),
                window(payload),
                now,
            )?;
            closed(out, &entry);
        }
        "closed.raise" => tabs.raise_closed(
            number(payload.get("entry"))
                .and_then(|n| u64::try_from(n).ok())
                .ok_or_else(|| error("missing entry"))?,
        ),
        "closed.removePages" => {
            let spaces = ids(payload, "spaces");
            let all = flag(payload, "allSpaces");
            tabs.remove_closed_pages(number(payload.get("since")).unwrap_or(i64::MIN), |space| {
                all || spaces.contains(&space)
            });
        }
        // Top-level unpinned open web tabs of `space` that may be archived, skipping `exclude` and never-sleep tabs.
        // With `before` (ms), also requires `viewedAt < before` and skips the space's last active tab.
        "archive.candidates" => {
            let space = required(payload, "space")?;
            let before = number(payload.get("before"));
            let excluded: HashSet<Id> = ids(payload, "exclude").into_iter().collect();
            let fields = ["spaceId", "url", "title"];
            out.push(b'[');
            let mut first = true;
            for id in tabs.archive_candidates(space, before, &excluded) {
                let Some(node) = tabs.node(id) else {
                    continue;
                };
                let Some(tab) = node.tab() else {
                    continue;
                };
                if !first {
                    out.push(b',');
                }
                first = false;
                listed(out, tabs, id, node, tab, &fields);
            }
            out.push(b']');
        }
        // The `result` is the ids archived.
        "archive.add" => {
            let archived = tabs.archive_tabs(
                required(payload, "space")?,
                &ids(payload, "tabs"),
                flag(payload, "keepIndex"),
                now,
            );
            write_ids(out, &archived);
        }
        // Newest first.
        "archive.list" => {
            let space = id_of(payload, "space");
            out.push(b'[');
            let mut first = true;
            for entry in tabs.archived().iter().rev() {
                if space.is_some_and(|space| space != entry.space) {
                    continue;
                }
                if !first {
                    out.push(b',');
                }
                first = false;
                archived(out, entry);
            }
            out.push(b']');
        }
        // `space`'s archive as `window` lists it, newest first: `{"event":"archivedTabs","tabs":[{id,url,title,archivedAt}],
        // "favicons":{site:dataURL}}`, with the icons of the sites the window does not hold yet. `partition` names a private
        // space.
        "archive.state" => {
            let space = required(payload, "space")?;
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
                window(payload),
                List::ArchivedTabs,
                text(payload, "partition"),
                sites.iter().map(String::as_str),
            );
            out.push(b'}');
        }
        // The `result` is the tabs restored, in the order they went back.
        "archive.restore" => {
            let restored = tabs.restore_archived(&ids(payload, "ids"), now);
            out.push(b'[');
            for (at, entry) in restored.iter().enumerate() {
                if at > 0 {
                    out.push(b',');
                }
                archived(out, entry);
            }
            out.push(b']');
        }
        "archive.clear" => tabs.clear_archive(required(payload, "space")?),
        "archive.expire" => tabs.expire_archive(now),
        // An older store's spaces, `[{...space, state:{activeTabId, activationHistory, viewedAt, tree}}]`, and archive,
        // `[{id, spaceId, url, title, archivedAt, index}]`: filled once, into a store never written.
        "tabs.importLegacy" => {
            let spaces = payload
                .get("spaces")
                .and_then(Value::as_array)
                .unwrap_or_default()
                .iter()
                .filter_map(imported_space)
                .collect();
            let archive = payload
                .get("archive")
                .and_then(Value::as_array)
                .unwrap_or_default()
                .iter()
                .filter_map(imported_archive)
                .collect();
            tabs.import(spaces, archive, now)?;
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("unknown action {action}"),
            ));
        }
    }
    Ok(())
}

fn write_ids(out: &mut Vec<u8>, ids: &[Id]) {
    out.push(b'[');
    for (at, &id) in ids.iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        write_id(out, id);
    }
    out.push(b']');
}

fn subtree(out: &mut Vec<u8>, tree: &NewNode) {
    match &tree.kind {
        Kind::Tab(tab) => {
            out.extend_from_slice(b"{\"id\":");
            write_id(out, tree.id);
            for (field, value) in tab.fields() {
                out.push(b',');
                json::string(out, field.name());
                out.push(b':');
                field_value(out, field, Some(value));
            }
            out.push(b'}');
        }
        Kind::Folder(folder) => {
            out.extend_from_slice(b"{\"id\":");
            write_id(out, tree.id);
            folder_fields(out, folder);
            out.extend_from_slice(b",\"children\":[");
            for (at, child) in tree.children.iter().enumerate() {
                if at > 0 {
                    out.push(b',');
                }
                subtree(out, child);
            }
            out.extend_from_slice(b"]}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Core;
    use super::*;

    const SPACE: &str = "0A1B2C3D-0000-4000-8000-000000000001";
    const FIRST: &str = "0A1B2C3D-0000-4000-8000-0000000000A1";
    const SECOND: &str = "0A1B2C3D-0000-4000-8000-0000000000A2";

    fn call(core: &Core, action: &str, payload: &str) -> String {
        let message = format!(r#"{{"action":"{action}","payload":{payload}}}"#);
        String::from_utf8(core.handle(message.as_bytes())).unwrap()
    }

    #[test]
    fn ids_round_trip_in_swifts_spelling() {
        let id = parse_id("0a1b2c3d-0000-4000-8000-0000000000ff").unwrap();
        let mut out = Vec::new();
        write_id(&mut out, id);
        assert_eq!(out, br#""0A1B2C3D-0000-4000-8000-0000000000FF""#);
        assert!(parse_id("0A1B2C3D00004000800000000000000000FF").is_none());
        assert!(parse_id("0A1B2C3D-0000-4000-8000-0000000000F").is_none());
    }

    #[test]
    fn actions_reply_with_what_they_changed() {
        let dir = std::env::temp_dir().join(format!("lilo-core-tabs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let core = Core::open(&dir, |_| {}).unwrap();

        call(
            &core,
            "spaces.put",
            &format!(r#"{{"id":"{SPACE}","name":"Work","sortOrder":0}}"#),
        );
        for id in [FIRST, SECOND] {
            let reply = call(
                &core,
                "tabs.create",
                &format!(
                    r#"{{"space":"{SPACE}","window":7,"activate":true,"tab":{{"id":"{id}","url":"https://example.com/","title":"Example"}}}}"#
                ),
            );
            assert_eq!(
                reply,
                format!(
                    r#"{{"changed":{{"spaces":["{SPACE}"],"active":[{{"window":7,"space":"{SPACE}","tab":"{id}"}}]}}}}"#
                )
            );
        }
        assert_eq!(
            call(
                &core,
                "tabs.update",
                &format!(r#"{{"tab":"{FIRST}","title":"Renamed","url":"https://example.com/"}}"#)
            ),
            format!(r#"{{"changed":{{"tabs":{{"{FIRST}":{{"title":"Renamed"}}}}}}}}"#)
        );
        assert_eq!(
            call(
                &core,
                "tabs.close",
                &format!(r#"{{"tab":"{SECOND}","record":true}}"#)
            ),
            format!(
                r#"{{"changed":{{"spaces":["{SPACE}"],"active":[{{"window":7,"space":"{SPACE}","tab":"{FIRST}"}}],"closed":true,"closedTabs":["{SECOND}"]}}}}"#
            )
        );
        assert_eq!(
            call(
                &core,
                "tabs.space",
                &format!(r#"{{"space":"{SPACE}","window":7}}"#),
            ),
            format!(r#"{{"space":"{SPACE}","active":"{FIRST}","history":["{FIRST}"]}}"#)
        );
        let closed = call(&core, "closed.list", "{}");
        let parsed = json::parse(&closed).unwrap();
        let entry = parsed.as_array().unwrap()[0]
            .get("id")
            .and_then(Value::as_i64)
            .unwrap();
        let reopened = call(
            &core,
            "closed.reopen",
            &format!(r#"{{"entry":{entry},"window":7}}"#),
        );
        assert!(reopened.contains(r#""closed":true"#), "{reopened}");
        assert!(
            reopened.contains(&format!(r#""result":{{"id":{entry},"#)),
            "{reopened}"
        );
        assert_eq!(call(&core, "closed.list", "{}"), "[]");
        assert_eq!(
            call(
                &core,
                "tabs.activate",
                &format!(r#"{{"space":"{SPACE}","tab":"{FIRST}"}}"#)
            ),
            format!(
                r#"{{"changed":{{"active":[{{"window":0,"space":"{SPACE}","tab":"{FIRST}"}}]}}}}"#
            )
        );
        assert_eq!(
            call(
                &core,
                "tabs.close",
                r#"{"tab":"0A1B2C3D-0000-4000-8000-0000000000FF"}"#
            ),
            r#"{"error":"no such tab or folder"}"#
        );
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_closed_window_reopens_and_the_archive_lists_with_its_icons() {
        let dir = std::env::temp_dir().join(format!("lilo-core-window-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let core = Core::open(&dir, |_| {}).unwrap();
        call(
            &core,
            "spaces.put",
            &format!(r#"{{"id":"{SPACE}","name":"Work"}}"#),
        );
        for id in [FIRST, SECOND] {
            call(
                &core,
                "tabs.create",
                &format!(
                    r#"{{"space":"{SPACE}","window":7,"activate":true,"tab":{{"id":"{id}","url":"https://www.example.com/{id}","title":"T"}}}}"#
                ),
            );
        }
        call(
            &core,
            "windows.show",
            &format!(r#"{{"window":7,"space":"{SPACE}"}}"#),
        );
        assert_eq!(call(&core, "windows.close", r#"{"window":7}"#), "");
        let reopened = call(&core, "closed.reopen", "{}");
        assert!(
            reopened.contains(&format!(
                r#""tabs":[],"window":{{"spaceId":"{SPACE}","tabId":"{SECOND}"}}}}"#
            )),
            "{reopened}"
        );
        call(
            &core,
            "spaces.put",
            &format!(r#"{{"id":"{OTHER}","name":"P","isPrivate":true}}"#),
        );
        call(
            &core,
            "closed.push",
            &format!(
                r#"{{"space":"{OTHER}","tab":{{"id":"{}","url":"https://p.example/"}}}}"#,
                tab_id(9)
            ),
        );
        call(
            &core,
            "closed.push",
            &format!(
                r#"{{"space":"{SPACE}","tab":{{"id":"{}","url":"https://a.example/"}}}}"#,
                tab_id(8)
            ),
        );
        let listed = |payload: &str| {
            let list = call(&core, "closed.list", payload);
            ["a.example", "p.example"]
                .into_iter()
                .filter(|host| list.contains(host))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            listed(&format!(r#"{{"reopenableIn":"{SPACE}"}}"#)),
            ["a.example"],
            "another private space stays hidden"
        );
        assert_eq!(listed(r#"{"reopenableIn":null}"#), ["a.example"]);
        assert_eq!(listed("{}"), ["a.example", "p.example"]);
        assert_eq!(
            listed(&format!(r#"{{"reopenableIn":"{OTHER}"}}"#)),
            ["a.example", "p.example"]
        );
        assert_eq!(
            listed(&format!(r#"{{"reopenableIn":"{OTHER}","limit":1}}"#)),
            ["a.example"]
        );

        call(
            &core,
            "favicons.put",
            r#"{"url":"https://example.com/","dataURL":"data:image/png;base64,AAAA"}"#,
        );
        call(
            &core,
            "archive.add",
            &format!(r#"{{"space":"{SPACE}","tabs":["{FIRST}"]}}"#),
        );
        let state = call(
            &core,
            "archive.state",
            &format!(r#"{{"space":"{SPACE}","window":7}}"#),
        );
        assert!(
            state.starts_with(&format!(
                r#"{{"event":"archivedTabs","tabs":[{{"id":"{FIRST}","url":"https://www.example.com/{FIRST}","title":"T","archivedAt":"#
            )),
            "{state}"
        );
        assert!(
            state.ends_with(r#"],"favicons":{"example.com":"data:image/png;base64,AAAA"}}"#),
            "{state}"
        );
        let again = call(
            &core,
            "archive.state",
            &format!(r#"{{"space":"{SPACE}","window":7}}"#),
        );
        assert!(
            again.ends_with(r#""favicons":{}}"#),
            "an icon goes once per window: {again}"
        );
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_legacy_store_imports_once() {
        let dir =
            std::env::temp_dir().join(format!("lilo-core-tabs-legacy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let core = Core::open(&dir, |_| {}).unwrap();
        let legacy = format!(
            r#"{{"spaces":[{{"id":"{SPACE}","name":"Work","sortOrder":3,"state":{{"activeTabId":"{FIRST}","activationHistory":["{FIRST}"],"viewedAt":{{"{FIRST}":5}},"tree":{{"pinned":[],"unpinned":[{{"id":"{FIRST}","url":"https://example.com/","title":"Example"}}],"bookmarked":[]}}}}}}],"archive":[{{"id":"{SECOND}","spaceId":"{SPACE}","url":"https://example.com/old","title":"Old","archivedAt":4}}]}}"#
        );
        call(&core, "tabs.importLegacy", &legacy);
        call(&core, "tabs.importLegacy", &legacy);
        assert_eq!(
            call(
                &core,
                "tabs.list",
                &format!(r#"{{"space":"{SPACE}","fields":["viewedAt"]}}"#),
            ),
            format!(r#"[{{"id":"{FIRST}","viewedAt":5}}]"#)
        );
        let space = call(
            &core,
            "tabs.space",
            &format!(r#"{{"space":"{SPACE}","window":1}}"#),
        );
        assert!(space.contains(&format!(r#""active":"{FIRST}""#)), "{space}");
        assert_eq!(
            call(&core, "archive.list", "{}")
                .matches(r#""archivedAt":4"#)
                .count(),
            1
        );
        assert!(call(&core, "spaces.list", "{}").contains(r#""sortOrder":3"#));
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    const OTHER: &str = "0A1B2C3D-0000-4000-8000-000000000002";
    const FOLDER_A: &str = "0A1B2C3D-0000-4000-8000-0000000000F1";
    const FOLDER_B: &str = "0A1B2C3D-0000-4000-8000-0000000000F2";

    fn tab_id(n: u32) -> String {
        format!("0A1B2C3D-0000-4000-8000-{n:012X}")
    }

    /// A space of two folders holding three tabs each, window 7 on it and window 8 on another space; each test reads
    /// what the change callback heard.
    fn sidebar_core(
        name: &str,
    ) -> (
        Core,
        std::path::PathBuf,
        std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    ) {
        let dir =
            std::env::temp_dir().join(format!("lilo-core-sidebar-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = std::sync::Arc::clone(&heard);
        // The save report comes from the process's one log writer, so the other tests' stores raise it too.
        let core = Core::open(&dir, move |change| {
            if !change.starts_with(br#"{"saved""#) {
                sink.lock()
                    .unwrap()
                    .push(String::from_utf8(change.to_vec()).unwrap());
            }
        })
        .unwrap();
        for space in [SPACE, OTHER] {
            call(
                &core,
                "spaces.put",
                &format!(r#"{{"id":"{space}","name":"Work"}}"#),
            );
        }
        for (folder, first) in [(FOLDER_A, 1), (FOLDER_B, 4)] {
            call(
                &core,
                "folders.create",
                &format!(r#"{{"space":"{SPACE}","folder":{{"id":"{folder}","name":"F"}}}}"#),
            );
            for n in first..first + 3 {
                let id = tab_id(n);
                call(
                    &core,
                    "tabs.create",
                    &format!(
                        r#"{{"space":"{SPACE}","tab":{{"id":"{id}","url":"https://site{n}.example.com/","title":"Page {n}"}}}}"#
                    ),
                );
                call(
                    &core,
                    "tabs.move",
                    &format!(
                        r#"{{"id":"{id}","parentFolderId":"{folder}","section":"unpinned","index":9}}"#
                    ),
                );
            }
        }
        call(
            &core,
            "windows.show",
            &format!(r#"{{"window":7,"space":"{SPACE}"}}"#),
        );
        call(
            &core,
            "windows.show",
            &format!(r#"{{"window":8,"space":"{OTHER}"}}"#),
        );
        for window in [7, 8] {
            crate::chrome::lilo_chrome_attach(window, window);
        }
        heard.lock().unwrap().clear();
        (core, dir, heard)
    }

    /// The sidebar patches posted since, with their page (its window's number), after dropping what was heard.
    fn take(heard: &std::sync::Mutex<Vec<String>>) -> Vec<(u64, String)> {
        heard.lock().unwrap().clear();
        crate::chrome::take_posted()
    }

    /// The tabs held notices heard, in order.
    fn take_held(heard: &std::sync::Mutex<Vec<String>>) -> Vec<String> {
        let heard = std::mem::take(&mut *heard.lock().unwrap());
        heard
            .into_iter()
            .filter(|change| change.starts_with(r#"{"held""#))
            .collect()
    }

    #[test]
    fn each_action_tells_the_tabs_the_tree_gained_and_lost() {
        let (core, dir, heard) = sidebar_core("held");
        take(&heard);
        let new = tab_id(40);
        call(
            &core,
            "tabs.create",
            &format!(
                r#"{{"space":"{SPACE}","tab":{{"id":"{new}","url":"https://new.example.com/"}}}}"#
            ),
        );
        assert_eq!(
            take_held(&heard),
            [format!(r#"{{"held":{{"added":["{new}"]}}}}"#)]
        );

        // A folder moved to another space keeps its tabs in the tree: nothing to tell.
        call(
            &core,
            "tabs.moveToSpace",
            &format!(r#"{{"id":"{FOLDER_A}","space":"{OTHER}"}}"#),
        );
        let moved = take_held(&heard);
        assert!(
            moved.iter().all(|notice| !notice.contains("removed")),
            "{moved:?}"
        );

        call(&core, "tabs.remove", &format!(r#"{{"id":"{FOLDER_B}"}}"#));
        let (four, five, six) = (tab_id(4), tab_id(5), tab_id(6));
        assert_eq!(
            take_held(&heard),
            [format!(
                r#"{{"held":{{"removed":["{six}","{five}","{four}"]}}}}"#
            )]
        );

        let adopted = tab_id(41);
        call(
            &core,
            "tabs.adopt",
            &format!(
                r#"{{"space":"{SPACE}","node":{{"id":"{adopted}","url":"https://adopted.example.com/"}}}}"#
            ),
        );
        assert_eq!(
            take_held(&heard),
            [format!(r#"{{"held":{{"added":["{adopted}"]}}}}"#)]
        );

        // Reads tell nothing.
        call(&core, "tabs.get", &format!(r#"{{"tab":"{adopted}"}}"#));
        assert!(take_held(&heard).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_sidebar_action_runs_as_the_chrome_posted_it_on_the_windows_space_only() {
        let (core, dir, heard) = sidebar_core("actions");
        let post = |window: u64, action: &str, payload: &str| {
            let message =
                format!(r#"{{"window":{window},"action":"{action}","payload":{payload}}}"#);
            String::from_utf8(core.handle(message.as_bytes())).unwrap()
        };
        let (one, two, three, five) = (tab_id(1), tab_id(2), tab_id(3), tab_id(5));
        call(
            &core,
            "tabs.pin",
            &format!(r#"{{"tab":"{three}","pinned":true}}"#),
        );
        assert_eq!(
            post(7, "switchTab", &format!(r#"{{"id":"{two}"}}"#)),
            format!(
                r#"{{"changed":{{"active":[{{"window":7,"space":"{SPACE}","tab":"{two}"}}]}},"result":"{two}"}}"#
            )
        );
        assert_eq!(
            post(8, "switchTab", &format!(r#"{{"id":"{one}"}}"#)),
            r#"{"changed":{}}"#,
            "a window showing no space"
        );
        assert_eq!(
            post(
                7,
                "renameTab",
                &format!(r#"{{"id":"{three}","title":"Mine"}}"#)
            ),
            format!(r#"{{"changed":{{"tabs":{{"{three}":{{"customTitle":"Mine"}}}}}}}}"#)
        );
        assert_eq!(
            post(
                7,
                "setTabFolderCollapsed",
                &format!(r#"{{"id":"{FOLDER_A}","collapsed":true}}"#)
            ),
            format!(r#"{{"changed":{{"spaces":["{SPACE}"]}},"result":"{FOLDER_A}"}}"#)
        );
        let insert = format!(
            r#"{{"type":"insert","kind":"tab","id":"{one}","section":"unpinned","parentFolderId":"{FOLDER_B}","fallbackIndex":0,"insertAfterId":"{five}"}}"#
        );
        take(&heard);
        assert_eq!(
            post(7, "commitSidebarDrop", &insert),
            format!(r#"{{"changed":{{"spaces":["{SPACE}"]}}}}"#)
        );
        let patches = take(&heard);
        assert_eq!(
            patches.len(),
            1,
            "the window showing the space: {patches:?}"
        );
        assert_eq!(patches[0].0, 7);
        assert!(patches[0].1.starts_with(r#"{"event":"browserStatePatch""#));
        let folders = call(&core, "folders.list", &format!(r#"{{"space":"{SPACE}"}}"#));
        assert!(
            folders.starts_with(&format!(
                r#"[{{"id":"{FOLDER_A}","parentFolderId":null,"section":"unpinned","sortOrder":0,"name":"F","color""#
            )),
            "{folders}"
        );
        assert_eq!(
            call(
                &core,
                "tabs.get",
                &format!(r#"{{"tab":"{one}","fields":["parentFolderId","split"]}}"#)
            ),
            format!(r#"{{"id":"{one}","parentFolderId":"{FOLDER_B}","split":null}}"#)
        );
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_full_state_holds_the_sidebar_and_the_icons_the_window_lacks() {
        let (core, dir, heard) = sidebar_core("state");
        let icon = r#"{"url":"https://site1.example.com/","dataURL":"data:image/png;base64,QQ"}"#;
        call(&core, "favicons.put", icon);
        call(
            &core,
            "tabs.activate",
            &format!(r#"{{"window":7,"space":"{SPACE}","tab":"{}"}}"#, tab_id(2)),
        );
        take(&heard);
        call(
            &core,
            "tabs.state",
            &format!(r#"{{"window":7,"space":"{SPACE}","transitionId":"t1"}}"#),
        );
        let state = take(&heard).pop().unwrap().1;
        let parsed = json::parse(&state).unwrap();
        assert_eq!(
            parsed.get("event").and_then(Value::as_str),
            Some("browserStateChanged")
        );
        assert_eq!(
            parsed.get("transitionId").and_then(Value::as_str),
            Some("t1")
        );
        let space = &parsed.get("states").and_then(Value::as_array).unwrap()[0];
        assert_eq!(
            space.get("activeTabId").and_then(Value::as_str),
            Some(tab_id(2).as_str())
        );
        assert_eq!(
            space.get("tabs").and_then(Value::as_array).unwrap().len(),
            6
        );
        assert_eq!(
            space
                .get("folders")
                .and_then(Value::as_array)
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            space
                .get("treeItems")
                .and_then(Value::as_array)
                .unwrap()
                .len(),
            8
        );
        assert!(
            state.contains(&format!(
                r#"{{"id":"{}","url":"https://site2.example.com/","title":"Page 2","spaceId":"{SPACE}","groupId":"{FOLDER_A}","faviconDominantColor":"","kind":"web"}}"#,
                tab_id(2)
            )),
            "{state}"
        );
        assert!(
            state.contains(
                r#""favicons":{"site1.example.com":"data:image/png;base64,QQ=="},"stateSeq""#
            ),
            "{state}"
        );
        call(
            &core,
            "tabs.state",
            &format!(r#"{{"window":7,"space":"{SPACE}"}}"#),
        );
        let again = take(&heard).pop().unwrap().1;
        assert!(
            !again.contains("favicons"),
            "an icon crosses once per window: {again}"
        );
        let initial = call(
            &core,
            "tabs.initialState",
            &format!(r#"{{"window":8,"space":"{SPACE}"}}"#),
        );
        let inner = &state[state.find(r#""activeTabId""#).unwrap()..state.rfind("}]").unwrap()];
        assert_eq!(
            initial,
            format!(r#"{inner},"favicons":{{"site1.example.com":"data:image/png;base64,QQ=="}}"#),
            "the same fields, with the icons window 8 lacks"
        );
        let other = "00000000-0000-0000-0000-0000000000EE";
        let initial = call(
            &core,
            "tabs.initialState",
            &format!(
                r#"{{"window":9,"space":"{SPACE}","runtime":{{"{}":{{"isLoading":true,"estimatedProgress":0.5}},"{other}":{{"isLoading":true}}}}}}"#,
                tab_id(2)
            ),
        );
        assert!(
            initial.contains(&format!(
                r#""groupId":"{FOLDER_A}","faviconDominantColor":"","kind":"web","isLoading":true,"estimatedProgress":0.5}}"#
            )),
            "a tab carries its runtime fields: {initial}"
        );
        assert!(!initial.contains(other), "{initial}");
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_changed_icon_joins_the_sidebars_that_held_the_old_one() {
        let (core, dir, heard) = sidebar_core("icon");
        let archived = tab_id(50);
        call(
            &core,
            "tabs.create",
            &format!(
                r#"{{"space":"{SPACE}","tab":{{"id":"{archived}","url":"https://site1.example.com/old","title":"Old"}}}}"#
            ),
        );
        call(
            &core,
            "archive.add",
            &format!(r#"{{"space":"{SPACE}","tabs":["{archived}"]}}"#),
        );
        call(
            &core,
            "favicons.put",
            r#"{"url":"https://site1.example.com/","dataURL":"data:image/png;base64,QQ"}"#,
        );
        call(
            &core,
            "tabs.state",
            &format!(r#"{{"window":7,"space":"{SPACE}"}}"#),
        );
        take(&heard);
        call(
            &core,
            "favicons.push",
            &format!(r#"{{"space":"{SPACE}","url":"https://site1.example.com/a"}}"#),
        );
        assert!(take(&heard).is_empty(), "window 7 holds it");
        call(
            &core,
            "favicons.put",
            r#"{"url":"https://site1.example.com/","dataURL":"data:image/png;base64,Qg"}"#,
        );
        call(
            &core,
            "favicons.push",
            &format!(r#"{{"space":"{SPACE}","url":"https://site1.example.com/a"}}"#),
        );
        let posted = take(&heard);
        assert_eq!(posted.len(), 1);
        assert_eq!(posted[0].0, 7);
        assert!(
            posted[0]
                .1
                .contains(r#""site1.example.com":"data:image/png;base64,Qg==""#),
            "{posted:?}"
        );
        call(
            &core,
            "favicons.push",
            &format!(r#"{{"space":"{SPACE}","url":"https://site1.example.com/a"}}"#),
        );
        assert!(take(&heard).is_empty(), "pushed once per window");
        let archive = call(
            &core,
            "archive.state",
            &format!(r#"{{"space":"{SPACE}","window":7}}"#),
        );
        assert!(
            archive.contains(r#""site1.example.com":"data:image/png;base64,Qg==""#),
            "each list holds its own: {archive}"
        );
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_switch_tells_only_the_window_that_switched() {
        let (core, dir, heard) = sidebar_core("switch");
        call(
            &core,
            "windows.show",
            &format!(r#"{{"window":9,"space":"{SPACE}"}}"#),
        );
        call(
            &core,
            "tabs.activate",
            &format!(r#"{{"window":7,"space":"{SPACE}","tab":"{}"}}"#, tab_id(3)),
        );
        assert_eq!(
            take(&heard),
            [(
                7,
                format!(
                    r#"{{"event":"browserStatePatch","changedSpaceId":"{SPACE}","operations":[{{"kind":"sidebarChanged","spaceId":"{SPACE}","activeTabId":"{}"}}],"stateSeq":1}}"#,
                    tab_id(3)
                )
            )]
        );
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_title_change_sends_the_field_with_its_url() {
        let (core, dir, heard) = sidebar_core("title");
        call(
            &core,
            "tabs.update",
            &format!(r#"{{"tab":"{}","title":"Renamed"}}"#, tab_id(1)),
        );
        assert_eq!(
            take(&heard),
            [(
                7,
                format!(
                    r#"{{"event":"browserStatePatch","changedSpaceId":"{SPACE}","operations":[{{"kind":"tabUpdated","spaceId":"{SPACE}","tab":{{"id":"{}","title":"Renamed","url":"https://site1.example.com/"}}}}],"stateSeq":1}}"#,
                    tab_id(1)
                )
            )]
        );
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_move_sends_the_moved_tab_and_only_the_items_whose_place_changed() {
        let (core, dir, heard) = sidebar_core("move");
        // The last tab of folder A to the end of folder B: nothing else moves.
        call(
            &core,
            "tabs.move",
            &format!(
                r#"{{"id":"{}","parentFolderId":"{FOLDER_B}","section":"unpinned","index":9}}"#,
                tab_id(3)
            ),
        );
        let heard = take(&heard);
        assert_eq!(heard.len(), 1, "{heard:?}");
        let patch = json::parse(&heard[0].1).unwrap();
        let operation = &patch.get("operations").and_then(Value::as_array).unwrap()[0];
        let upserts = operation
            .get("upsertTabs")
            .and_then(Value::as_array)
            .unwrap();
        assert_eq!(upserts.len(), 1);
        assert_eq!(
            upserts[0].get("groupId").and_then(Value::as_str),
            Some(FOLDER_B)
        );
        let items = operation
            .get("upsertTreeItems")
            .and_then(Value::as_array)
            .unwrap();
        assert_eq!(items.len(), 1, "{}", heard[0].1);
        assert_eq!(items[0].get("sortOrder").and_then(Value::as_i64), Some(3));
        assert!(operation.get("removedTreeItemIds").is_none());
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_move_to_another_space_leaves_one_window_and_enters_the_other() {
        let (core, dir, heard) = sidebar_core("space");
        call(
            &core,
            "tabs.moveToSpace",
            &format!(r#"{{"id":"{FOLDER_A}","space":"{OTHER}"}}"#),
        );
        let mut heard = take(&heard);
        heard.sort();
        assert_eq!(heard.len(), 2, "{heard:?}");
        let left = json::parse(&heard[0].1).unwrap();
        let left = &left.get("operations").and_then(Value::as_array).unwrap()[0];
        assert_eq!(
            left.get("removedTabIds")
                .and_then(Value::as_array)
                .unwrap()
                .len(),
            3
        );
        assert_eq!(
            left.get("removedFolderIds")
                .and_then(Value::as_array)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            left.get("removedTreeItemIds")
                .and_then(Value::as_array)
                .unwrap()
                .len(),
            4
        );
        assert_eq!(heard[1].0, 8);
        let entered = json::parse(&heard[1].1).unwrap();
        let entered = &entered.get("operations").and_then(Value::as_array).unwrap()[0];
        assert_eq!(
            entered
                .get("upsertTabs")
                .and_then(Value::as_array)
                .unwrap()
                .len(),
            3
        );
        assert_eq!(
            entered
                .get("upsertFolders")
                .and_then(Value::as_array)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            entered
                .get("upsertTreeItems")
                .and_then(Value::as_array)
                .unwrap()
                .len(),
            4
        );
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_close_removes_the_tab_and_moves_the_window_on() {
        let (core, dir, heard) = sidebar_core("close");
        call(
            &core,
            "tabs.activate",
            &format!(r#"{{"window":7,"space":"{SPACE}","tab":"{}"}}"#, tab_id(5)),
        );
        take(&heard);
        call(
            &core,
            "tabs.close",
            &format!(r#"{{"tab":"{}","record":true}}"#, tab_id(5)),
        );
        let heard = take(&heard);
        assert_eq!(heard.len(), 1, "{heard:?}");
        let patch = json::parse(&heard[0].1).unwrap();
        let operation = &patch.get("operations").and_then(Value::as_array).unwrap()[0];
        assert_eq!(
            operation
                .get("removedTabIds")
                .and_then(Value::as_array)
                .unwrap()[0]
                .as_str(),
            Some(tab_id(5).as_str())
        );
        assert_ne!(
            operation.get("activeTabId").and_then(Value::as_str),
            Some(tab_id(5).as_str())
        );
        let items = operation
            .get("upsertTreeItems")
            .and_then(Value::as_array)
            .unwrap();
        assert_eq!(items.len(), 1, "{}", heard[0].1);
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn queries_reply_with_one_tab_or_the_fields_asked_for() {
        let (core, dir, heard) = sidebar_core("queries");
        let one = call(&core, "tabs.get", &format!(r#"{{"tab":"{}"}}"#, tab_id(4)));
        assert!(
            one.starts_with(&format!(
                r#"{{"id":"{}","parentFolderId":"{FOLDER_B}","section":"unpinned","sortOrder":0,"spaceId":"{SPACE}","url":"#,
                tab_id(4)
            )),
            "{one}"
        );
        assert_eq!(
            call(&core, "tabs.get", &format!(r#"{{"tab":"{FOLDER_A}"}}"#)),
            "null"
        );
        let list = call(&core, "tabs.list", r#"{"fields":["url","isPinned"]}"#);
        assert_eq!(list.matches(r#""isPinned":false"#).count(), 6, "{list}");
        assert!(
            list.starts_with(&format!(
                r#"[{{"id":"{}","url":"https://site1.example.com/","isPinned":false}},"#,
                tab_id(1)
            )),
            "{list}"
        );
        let lifecycle = call(
            &core,
            "tabs.lifecycle",
            &format!(
                r#"{{"spaces":["{SPACE}"],"tabs":["{}","{}"],"now":1700000000000}}"#,
                tab_id(4),
                tab_id(1)
            ),
        );
        assert_eq!(
            lifecycle,
            format!(
                r#"[{{"space":"{SPACE}","lastActive":null,"tabs":[{{"id":"{}","isClosed":false,"isPinned":false,"freezeProtected":false,"discardProtected":false,"idleDiscardProtected":false,"allowsNotifications":false}},{{"id":"{}","isClosed":false,"isPinned":false,"freezeProtected":false,"discardProtected":false,"idleDiscardProtected":false,"allowsNotifications":false}}]}}]"#,
                tab_id(1),
                tab_id(4)
            ),
            "the tabs asked for, in sidebar order"
        );
        assert_eq!(
            call(
                &core,
                "tabs.list",
                &format!(r#"{{"folder":"{FOLDER_B}","fields":["sortOrder"]}}"#)
            ),
            format!(
                r#"[{{"id":"{}","sortOrder":0}},{{"id":"{}","sortOrder":1}},{{"id":"{}","sortOrder":2}}]"#,
                tab_id(4),
                tab_id(5),
                tab_id(6)
            ),
            "the tabs under a folder"
        );
        assert_eq!(
            call(
                &core,
                "tabs.list",
                &format!(r#"{{"folder":"{}"}}"#, tab_id(4))
            ),
            r#"{"error":"folder not found"}"#
        );
        assert_eq!(
            call(
                &core,
                "tabs.list",
                &format!(r#"{{"space":"{OTHER}","folder":"{FOLDER_B}"}}"#)
            ),
            r#"{"error":"folder not found"}"#,
            "a folder of another space"
        );
        assert_eq!(
            call(
                &core,
                "tabs.children",
                &format!(r#"{{"space":"{OTHER}","folder":"{FOLDER_A}"}}"#)
            ),
            "[]"
        );
        assert_eq!(
            call(&core, "tabs.children", &format!(r#"{{"space":"{SPACE}"}}"#)),
            format!(
                r#"[{{"id":"{FOLDER_A}","parentFolderId":null,"section":"unpinned","sortOrder":0,"kind":"folder"}},{{"id":"{FOLDER_B}","parentFolderId":null,"section":"unpinned","sortOrder":1,"kind":"folder"}}]"#
            )
        );
        assert!(call(
            &core,
            "tabs.children",
            &format!(r#"{{"space":"{SPACE}","folder":"{FOLDER_A}"}}"#)
        )
        .starts_with(&format!(
            r#"[{{"id":"{}","parentFolderId":"{FOLDER_A}","section":"unpinned","sortOrder":0,"kind":"tab"}},"#,
            tab_id(1)
        )));
        assert_eq!(
            call(
                &core,
                "folders.list",
                &format!(r#"{{"space":"{SPACE}","folder":"{FOLDER_A}"}}"#)
            ),
            "[]"
        );
        assert!(
            call(&core, "tabs.subtree", &format!(r#"{{"id":"{FOLDER_A}"}}"#))
                .ends_with(r#"}],"section":"unpinned"}"#)
        );
        assert!(take(&heard).is_empty(), "a query changes nothing");
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_tab_names_the_locked_folder_that_hides_it() {
        let (core, dir, _heard) = sidebar_core("protecting");
        let protecting = |n| {
            call(
                &core,
                "tabs.protectingFolder",
                &format!(r#"{{"tab":"{}"}}"#, tab_id(n)),
            )
        };
        assert_eq!(protecting(4), "null");
        call(
            &core,
            "folders.update",
            &format!(r#"{{"folder":"{FOLDER_B}","lock":{{"allowsBiometrics":false}}}}"#),
        );
        let folder = protecting(4);
        assert!(
            folder.starts_with(&format!(r#"{{"id":"{FOLDER_B}","name":"#)),
            "{folder}"
        );
        assert!(
            folder.contains(r#""lock":{"allowsBiometrics":false}"#),
            "{folder}"
        );
        assert_eq!(protecting(1), "null", "a tab outside the folder");
        let hidden = |n| {
            call(
                &core,
                "tabs.get",
                &format!(
                    r#"{{"tab":"{}","fields":["isHidden","isPinned"]}}"#,
                    tab_id(n)
                ),
            )
        };
        assert_eq!(
            hidden(4),
            format!(
                r#"{{"id":"{}","isHidden":true,"isPinned":false}}"#,
                tab_id(4)
            )
        );
        assert_eq!(
            hidden(1),
            format!(
                r#"{{"id":"{}","isHidden":false,"isPinned":false}}"#,
                tab_id(1)
            )
        );
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_pinned_tab_away_from_home_shows_the_homes_title() {
        let mut tab = Tab::default();
        tab.set(Field::HomeUrl, Some("https://Example.com:443"));
        tab.set(Field::HomeTitle, Some(""));
        tab.set(Field::Url, Some("https://example.com/"));
        assert_eq!(
            super::super::sidebar::home_title(&tab, Section::Pinned),
            None
        );
        tab.set(Field::Url, Some("https://example.com/inbox?id=3"));
        assert_eq!(
            super::super::sidebar::home_title(&tab, Section::Pinned).as_deref(),
            Some("Example.com")
        );
        assert_eq!(
            super::super::sidebar::home_title(&tab, Section::Unpinned),
            None
        );
    }

    #[test]
    fn archive_candidates_picks_only_idle_top_level_unpinned_web_tabs() {
        let (core, dir, _) = sidebar_core("archive-candidates");
        let space = SPACE;
        let idle = tab_id(20);
        let pinned = tab_id(21);
        let bookmarked = tab_id(22);
        let never_sleep = tab_id(23);
        let terminal = tab_id(24);
        let blank = tab_id(25);
        let excluded = tab_id(26);
        let active = tab_id(27);
        for (id, fields) in [
            (&idle, r#""url":"https://idle.example/","title":"Idle""#),
            (
                &pinned,
                r#""url":"https://pinned.example/","title":"Pinned","isPinned":true"#,
            ),
            (
                &bookmarked,
                r#""url":"https://saved.example/","title":"Saved","isBookmarked":true"#,
            ),
            (
                &never_sleep,
                r#""url":"https://awake.example/","title":"Awake","neverSleep":true"#,
            ),
            (&terminal, r#""title":"Shell","kind":"terminal""#),
            (&blank, r#""title":"New Tab""#),
            (
                &excluded,
                r#""url":"https://shown.example/","title":"Shown""#,
            ),
            (
                &active,
                r#""url":"https://active.example/","title":"Active""#,
            ),
        ] {
            call(
                &core,
                "tabs.create",
                &format!(
                    r#"{{"space":"{space}","window":7,"activate":{},"tab":{{"id":"{id}",{fields}}}}}"#,
                    id == &active
                ),
            );
        }
        // A future cutoff sees every tab created above as older than `before`.
        let future = now_ms() + 60_000;
        let reply = call(
            &core,
            "archive.candidates",
            &format!(r#"{{"space":"{space}","before":{future},"exclude":["{excluded}"]}}"#),
        );
        let parsed = json::parse(&reply).unwrap();
        let found: Vec<&str> = parsed
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|row| row.get("id").and_then(Value::as_str))
            .collect();
        // Foldered tabs (1..=6 in `sidebar_core`), pinned, bookmarked, neverSleep, terminal, blank, excluded, and active are all skipped.
        assert_eq!(found, [idle.as_str()]);
        // A cutoff in the past finds nothing.
        assert_eq!(
            call(
                &core,
                "archive.candidates",
                &format!(r#"{{"space":"{space}","before":0,"exclude":[]}}"#)
            ),
            "[]"
        );
        // Without `before` (Clear Unpinned Tabs), every non-excluded archivable unpinned web tab is returned, including
        // the space's last active tab unless explicitly excluded.
        let clear_reply = call(
            &core,
            "archive.candidates",
            &format!(r#"{{"space":"{space}","exclude":["{excluded}"]}}"#),
        );
        let clear_parsed = json::parse(&clear_reply).unwrap();
        let clear_found: Vec<&str> = clear_parsed
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|row| row.get("id").and_then(Value::as_str))
            .collect();
        assert_eq!(clear_found, [idle.as_str(), active.as_str()]);
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn closed_tabs_reports_removed_closed_and_archived_tabs_only() {
        let (core, dir, _) = sidebar_core("closed-tabs");
        let unpinned = tab_id(30);
        let pinned = tab_id(31);
        let archived = tab_id(32);
        let moved = tab_id(33);
        for (id, fields) in [
            (&unpinned, r#""url":"https://u.example/","title":"U""#),
            (
                &pinned,
                r#""url":"https://p.example/","title":"P","isPinned":true"#,
            ),
            (&archived, r#""url":"https://a.example/","title":"A""#),
            (&moved, r#""url":"https://m.example/","title":"M""#),
        ] {
            call(
                &core,
                "tabs.create",
                &format!(r#"{{"space":"{SPACE}","tab":{{"id":"{id}",{fields}}}}}"#),
            );
        }
        let closed_of = |reply: &str| -> Vec<String> {
            json::parse(reply)
                .unwrap()
                .get("changed")
                .and_then(|changed| changed.get("closedTabs"))
                .and_then(Value::as_array)
                .unwrap_or_default()
                .iter()
                .filter_map(|id| id.as_str().map(str::to_owned))
                .collect()
        };

        // Moving across spaces keeps the tab open: nothing in closedTabs.
        let move_reply = call(
            &core,
            "tabs.moveToSpace",
            &format!(r#"{{"id":"{moved}","space":"{OTHER}"}}"#),
        );
        assert!(closed_of(&move_reply).is_empty(), "{move_reply}");

        // Closing an unpinned tab reports it.
        let close_unpinned = call(&core, "tabs.close", &format!(r#"{{"tab":"{unpinned}"}}"#));
        assert_eq!(closed_of(&close_unpinned), [unpinned]);

        // Closing a pinned tab in place reports it (it stays in the tree with isClosed=true).
        let close_pinned = call(&core, "tabs.close", &format!(r#"{{"tab":"{pinned}"}}"#));
        assert_eq!(closed_of(&close_pinned), [pinned]);

        // Archiving a tab reports it.
        let archive_reply = call(
            &core,
            "archive.add",
            &format!(r#"{{"space":"{SPACE}","tabs":["{archived}"]}}"#),
        );
        assert_eq!(closed_of(&archive_reply), [archived]);

        // Deleting a folder with its tabs reports every tab inside.
        let folder_reply = call(
            &core,
            "folders.delete",
            &format!(r#"{{"folder":"{FOLDER_B}","withTabs":true}}"#),
        );
        let mut deleted = closed_of(&folder_reply);
        deleted.sort();
        assert_eq!(deleted, [tab_id(4), tab_id(5), tab_id(6)]);

        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn favicons_push_posts_once_per_window_showing_the_space() {
        let (core, dir, heard) = sidebar_core("favicons-push");
        call(
            &core,
            "windows.show",
            &format!(r#"{{"window":9,"space":"{SPACE}"}}"#),
        );
        crate::chrome::lilo_chrome_attach(9, 9);
        take(&heard);

        call(
            &core,
            "favicons.put",
            r#"{"url":"https://www.example.com/page","dataURL":"data:image/png;base64,AAAA"}"#,
        );
        call(
            &core,
            "favicons.push",
            &format!(r#"{{"space":"{SPACE}","url":"https://www.example.com/page"}}"#),
        );
        let mut posted = take(&heard);
        posted.sort_by_key(|(window, _)| *window);
        let expected = format!(
            r#"{{"event":"browserStatePatch","changedSpaceId":"{SPACE}","operations":[],"favicons":{{"example.com":"data:image/png;base64,AAAA"}},"stateSeq":1}}"#
        );
        assert_eq!(posted, [(7, expected.clone()), (9, expected)]);

        // Pushing the same site again posts nothing because both windows already hold it.
        call(
            &core,
            "favicons.push",
            &format!(r#"{{"space":"{SPACE}","url":"https://www.example.com/other"}}"#),
        );
        assert!(take(&heard).is_empty());

        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn tabs_switcher_batches_recent_history_sidebar_favicons_and_locked_folders() {
        let dir = std::env::temp_dir().join(format!("lilo-tabs-switcher-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let core = Core::open(&dir, |_| {}).unwrap();
        let other = "00000000-0000-0000-0000-000000000002";
        let private = "00000000-0000-0000-0000-000000000003";
        call(
            &core,
            "spaces.put",
            &format!(r#"{{"id":"{SPACE}","name":"Work"}}"#),
        );
        call(
            &core,
            "spaces.put",
            &format!(r#"{{"id":"{other}","name":"Play"}}"#),
        );
        call(
            &core,
            "spaces.put",
            &format!(r#"{{"id":"{private}","name":"Private","isPrivate":true}}"#),
        );

        let create = |space: &str, id: &str, title: &str, url: &str, custom: Option<&str>| {
            let custom_field = custom.map_or(String::new(), |c| format!(r#","customTitle":"{c}""#));
            call(
                &core,
                "tabs.create",
                &format!(
                    r#"{{"space":"{space}","tab":{{"id":"{id}","title":"{title}","url":"{url}"{custom_field}}}}}"#
                ),
            );
        };
        let a = tab_id(1);
        let b = tab_id(2);
        let c = tab_id(3);
        let locked_tab = tab_id(4);
        let closed_tab = tab_id(5);
        let private_tab = tab_id(6);
        create(SPACE, &a, "A", "https://a.example/", Some("Pinned A"));
        create(SPACE, &b, "B", "https://b.example/", None);
        create(other, &c, "C", "https://c.example/", None);
        create(
            SPACE,
            &locked_tab,
            "Secret",
            "https://secret.example/",
            None,
        );
        create(SPACE, &closed_tab, "Gone", "https://gone.example/", None);
        create(private, &private_tab, "Priv", "https://p.example/", None);

        // Lock `locked_tab` inside a folder, close `closed_tab`, activate `b` so it is in SPACE's history.
        call(
            &core,
            "folders.create",
            &format!(
                r#"{{"space":"{SPACE}","section":"unpinned","folder":{{"id":"{FOLDER_A}","name":"Vault","lock":{{"allowsBiometrics":false}}}}}}"#
            ),
        );
        call(
            &core,
            "tabs.move",
            &format!(
                r#"{{"id":"{locked_tab}","section":"unpinned","parentFolderId":"{FOLDER_A}","index":0}}"#
            ),
        );
        call(
            &core,
            "tabs.close",
            &format!(r#"{{"tab":"{closed_tab}","record":false}}"#),
        );
        call(
            &core,
            "tabs.activate",
            &format!(r#"{{"window":1,"space":"{SPACE}","tab":"{b}"}}"#),
        );
        call(
            &core,
            "favicons.put",
            r#"{"url":"https://c.example/","dataURL":"data:image/png;base64,CCCC"}"#,
        );

        let reply = call(
            &core,
            "tabs.switcher",
            &format!(
                r#"{{"ids":["{c}","{locked_tab}","{closed_tab}","{private_tab}"],"space":"{SPACE}","active":"{c}","allowedSpaces":["{SPACE}","{other}"],"limit":10}}"#
            ),
        );
        let rows = json::parse(&reply).unwrap();
        let list = rows.as_array().unwrap();
        let got_ids: Vec<&str> = list
            .iter()
            .filter_map(|row| row.get("id")?.as_str())
            .collect();
        assert_eq!(got_ids, vec![c.as_str(), b.as_str(), a.as_str()]);
        assert_eq!(
            list[0].get("faviconDataURL").and_then(Value::as_str),
            Some("data:image/png;base64,CCCC")
        );
        assert_eq!(
            list[2].get("title").and_then(Value::as_str),
            Some("Pinned A")
        );

        // When the active tab itself is in a locked folder, it keeps the first row under the folder's name.
        let masked_reply = call(
            &core,
            "tabs.switcher",
            &format!(
                r#"{{"ids":["{locked_tab}","{c}"],"space":"{SPACE}","active":"{locked_tab}","allowedSpaces":["{SPACE}","{other}"],"limit":2}}"#
            ),
        );
        let masked_val = json::parse(&masked_reply).unwrap();
        let masked = masked_val.as_array().unwrap();
        assert_eq!(masked.len(), 2);
        assert_eq!(
            masked[0].get("id").and_then(Value::as_str),
            Some(locked_tab.as_str())
        );
        assert_eq!(
            masked[0].get("title").and_then(Value::as_str),
            Some("Vault")
        );
        assert_eq!(masked[0].get("url").and_then(Value::as_str), Some(""));
        assert_eq!(
            masked[0].get("faviconDataURL").and_then(Value::as_str),
            Some("")
        );
        assert!(masked[0].get("locked").is_some_and(Value::truthy));

        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
