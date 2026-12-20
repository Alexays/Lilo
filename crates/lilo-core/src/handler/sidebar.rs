//! The chrome's sidebar as lilo-core writes it: a space's full state (`browserStateChanged`) and, after a change, a patch
//! (`browserStatePatch`) for each window showing a space it touched. Tabs carry their durable fields and their page's
//! runtime ones, which the chrome keeps apart; the favicons the window does not hold yet go beside them by site.

use std::collections::{HashMap, HashSet};

use lilo_store::favicons::{Favicons, List};
use lilo_store::history::site_host;
use lilo_store::tabs::{Changes, Field, Folder, Id, Kind, Node, Section, Tab, Tabs};
use stitch_sdk::json;

use super::runtime::Overlay;
use super::tabs::write_id;

fn opt_id(out: &mut Vec<u8>, id: Option<Id>) {
    match id {
        Some(id) => write_id(out, id),
        None => out.extend_from_slice(b"null"),
    }
}

pub(super) fn id_text(id: Id) -> String {
    let mut out = Vec::with_capacity(38);
    write_id(&mut out, id);
    String::from_utf8_lossy(&out[1..37]).into_owned()
}

/// A URL's parts as the app's `URLComponents` reads them; nil without a scheme and host.
struct Parts<'a> {
    scheme: &'a str,
    host: &'a str,
    port: Option<&'a str>,
    path: &'a str,
    query: Option<&'a str>,
    fragment: Option<&'a str>,
}

fn parts(url: &str) -> Option<Parts<'_>> {
    let (scheme, rest) = url.split_once("://")?;
    let (rest, fragment) = match rest.split_once('#') {
        Some((rest, fragment)) => (rest, Some(fragment)),
        None => (rest, None),
    };
    let (rest, query) = match rest.split_once('?') {
        Some((rest, query)) => (rest, Some(query)),
        None => (rest, None),
    };
    let (authority, path) = rest.find('/').map_or((rest, ""), |at| rest.split_at(at));
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let (host, port) = match host_port.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => {
            (host, Some(port))
        }
        _ => (host_port, None),
    };
    (!scheme.is_empty() && !host.is_empty()).then_some(Parts {
        scheme,
        host,
        port,
        path,
        query,
        fragment,
    })
}

/// What tells two addresses of one home apart: case, a default port and an empty path do not.
fn home_key(url: &str) -> String {
    let Some(parts) = parts(url) else {
        return url.trim().to_owned();
    };
    let scheme = parts.scheme.to_ascii_lowercase();
    let port = parts.port.map_or_else(
        || match scheme.as_str() {
            "http" => "80".to_owned(),
            "https" => "443".to_owned(),
            _ => "-1".to_owned(),
        },
        |port| port.trim_start_matches('0').to_owned(),
    );
    let path = if parts.path.is_empty() {
        "/"
    } else {
        parts.path
    };
    format!(
        "{scheme}://{}:{port}{path}?{}",
        parts.host.to_ascii_lowercase(),
        parts.query.unwrap_or_default()
    )
}

/// The title of a page that has none: its address without the scheme.
fn fallback_title(url: &str) -> String {
    if let Some(parts) = parts(url) {
        let mut title = parts.host.to_owned();
        let path = parts.path.strip_suffix('/').unwrap_or(parts.path);
        title.push_str(path);
        if let Some(query) = parts.query {
            title.push('?');
            title.push_str(query);
        }
        if let Some(fragment) = parts.fragment {
            title.push('#');
            title.push_str(fragment);
        }
        return title;
    }
    match url.trim() {
        "" => "New Tab".to_owned(),
        url => url.to_owned(),
    }
}

/// A pinned or bookmarked tab away from its home shows the home's title beside its own.
pub(super) fn home_title(tab: &Tab, section: Section) -> Option<String> {
    if section == Section::Unpinned {
        return None;
    }
    let home = tab.get(Field::HomeUrl)?;
    let url = tab.get(Field::Url)?;
    if url == home || home_key(url) == home_key(home) {
        return None;
    }
    Some(
        tab.get(Field::HomeTitle)
            .filter(|title| !title.is_empty())
            .map_or_else(|| fallback_title(home), str::to_owned),
    )
}

fn string_field(out: &mut Vec<u8>, key: &str, value: &str) {
    out.push(b',');
    json::string(out, key);
    out.push(b':');
    json::string(out, value);
}

/// The fields of a tab the chrome shows, at their default left out but for the url, title, icon color and kind.
fn tab_snapshot(out: &mut Vec<u8>, id: Id, node: &Node, tab: &Tab, runtime: &Overlay) {
    out.extend_from_slice(b"{\"id\":");
    write_id(out, id);
    string_field(out, "url", tab.get(Field::Url).unwrap_or_default());
    string_field(out, "title", tab.get(Field::Title).unwrap_or_default());
    for field in [
        Field::CustomTitle,
        Field::PageColor,
        Field::Cwd,
        Field::AgentId,
    ] {
        if let Some(value) = tab.get(field).filter(|value| !value.is_empty()) {
            string_field(out, field.name(), value);
        }
    }
    if let Some(title) = home_title(tab, node.section) {
        string_field(out, "homeTitle", &title);
    }
    match node.section {
        Section::Pinned => out.extend_from_slice(b",\"isPinned\":true"),
        Section::Bookmarked => out.extend_from_slice(b",\"isBookmarked\":true"),
        Section::Unpinned => {}
    }
    if tab.closed() {
        out.extend_from_slice(b",\"isClosed\":true");
    }
    if tab.get(Field::NeverSleep).is_some() {
        out.extend_from_slice(b",\"neverSleep\":true");
    }
    out.extend_from_slice(b",\"spaceId\":");
    write_id(out, node.space);
    if let Some(parent) = node.parent {
        out.extend_from_slice(b",\"groupId\":");
        write_id(out, parent);
    }
    string_field(
        out,
        "faviconDominantColor",
        tab.get(Field::FaviconColor).unwrap_or_default(),
    );
    string_field(out, "kind", tab.get(Field::Kind).unwrap_or("web"));
    runtime.write_snapshot(out, id);
    crate::page::write_runtime(out, id, tab.get(Field::Url).unwrap_or_default());
    out.push(b'}');
}

/// The fields of `fields` the chrome shows, with their value now: a cleared one goes as empty, never left out.
fn tab_patch(
    out: &mut Vec<u8>,
    space: Id,
    id: Id,
    node: &Node,
    tab: &Tab,
    fields: &[Field],
) -> bool {
    let shown = |field: &Field| {
        matches!(
            field,
            Field::Url
                | Field::Title
                | Field::CustomTitle
                | Field::PageColor
                | Field::Cwd
                | Field::AgentId
                | Field::FaviconColor
                | Field::Kind
                | Field::Closed
                | Field::NeverSleep
        )
    };
    let home = node.section != Section::Unpinned
        && fields.iter().any(|field| {
            matches!(
                field,
                Field::Url | Field::Title | Field::HomeUrl | Field::HomeTitle
            )
        });
    if !home && !fields.iter().any(shown) {
        return false;
    }
    out.extend_from_slice(b"{\"kind\":\"tabUpdated\",\"spaceId\":");
    write_id(out, space);
    out.extend_from_slice(b",\"tab\":{\"id\":");
    write_id(out, id);
    // The chrome falls back to the url for a blank title.
    let with_url = fields.contains(&Field::Title) && !fields.contains(&Field::Url);
    for &field in fields
        .iter()
        .filter(|field| shown(field))
        .chain(with_url.then_some(&Field::Url))
    {
        match field {
            Field::Closed => out.extend_from_slice(if tab.closed() {
                b",\"isClosed\":true"
            } else {
                b",\"isClosed\":false"
            }),
            Field::NeverSleep => out.extend_from_slice(if tab.get(field).is_some() {
                b",\"neverSleep\":true"
            } else {
                b",\"neverSleep\":false"
            }),
            Field::Kind => string_field(out, "kind", tab.get(field).unwrap_or("web")),
            field => string_field(out, field.name(), tab.get(field).unwrap_or_default()),
        }
    }
    if home {
        string_field(
            out,
            "homeTitle",
            &home_title(tab, node.section).unwrap_or_default(),
        );
    }
    out.extend_from_slice(b"}}");
    true
}

fn folder_snapshot(out: &mut Vec<u8>, id: Id, space: Id, folder: &Folder) {
    let locked = folder.lock.is_some() && !folder.unlocked;
    out.extend_from_slice(b"{\"id\":");
    write_id(out, id);
    out.extend_from_slice(b",\"spaceId\":");
    write_id(out, space);
    string_field(out, "name", &folder.name);
    string_field(out, "color", &folder.color);
    // A locked folder renders closed: the sidebar's collapse path already hides its tabs.
    out.extend_from_slice(if folder.collapsed || locked {
        b",\"isCollapsed\":true"
    } else {
        b",\"isCollapsed\":false"
    });
    out.extend_from_slice(if folder.split.is_some() {
        b",\"isSplit\":true"
    } else {
        b",\"isSplit\":false"
    });
    out.extend_from_slice(if locked {
        b",\"isLocked\":true"
    } else {
        b",\"isLocked\":false"
    });
    out.extend_from_slice(match folder.lock {
        None => b",\"lock\":null",
        Some(true) => b",\"lock\":{\"allowsBiometrics\":true}",
        Some(false) => b",\"lock\":{\"allowsBiometrics\":false}",
    });
    if let Some(layout) = &folder.split {
        out.extend_from_slice(b",\"splitLayout\":");
        super::tabs::write_layout(out, layout);
    }
    out.push(b'}');
}

fn tree_item(out: &mut Vec<u8>, id: Id, node: &Node, index: usize) {
    out.extend_from_slice(match node.kind {
        Kind::Tab(_) => b"{\"kind\":\"tab\",\"itemId\":",
        Kind::Folder(_) => b"{\"kind\":\"folder\",\"itemId\":",
    });
    write_id(out, id);
    out.extend_from_slice(b",\"parentFolderId\":");
    opt_id(out, node.parent);
    out.extend_from_slice(b",\"section\":");
    json::string(out, node.section.name());
    out.extend_from_slice(b",\"sortOrder\":");
    json::integer(out, index as u64);
    out.push(b'}');
}

/// `,"<key>":[...]` of what `write` writes for each item; nothing for none.
fn list<T>(out: &mut Vec<u8>, key: &str, items: &[T], mut write: impl FnMut(&mut Vec<u8>, &T)) {
    if items.is_empty() {
        return;
    }
    out.push(b',');
    json::string(out, key);
    out.extend_from_slice(b":[");
    for (at, item) in items.iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        write(out, item);
    }
    out.push(b']');
}

fn site_of(tab: &Tab) -> String {
    tab.get(Field::Url).map(site_host).unwrap_or_default()
}

fn partition(tabs: &Tabs, space: Id) -> Option<String> {
    tabs.space(space)
        .is_some_and(|space| space.props.private)
        .then(|| id_text(space))
}

/// `,"favicons":{...}` of the sites' icons `window`'s sidebar lacks; nothing when it lacks none.
fn favicons_of(
    out: &mut Vec<u8>,
    favicons: &mut Favicons,
    window: u64,
    partition: Option<&str>,
    sites: &[String],
) {
    let mark = out.len();
    out.extend_from_slice(b",\"favicons\":");
    let start = out.len();
    favicons.join(
        out,
        Some(window),
        List::Sidebar,
        partition,
        sites.iter().map(String::as_str),
    );
    if out.len() == start + 2 {
        out.truncate(mark);
    }
}

/// `space`'s whole sidebar as `window` shows it: `{"event":"browserStateChanged",...}`. `extra` goes in as is, after
/// `changedSpaceId`: the app's `"transitionId"` and `"profileId"`, say.
pub(super) fn state(
    out: &mut Vec<u8>,
    tabs: &Tabs,
    favicons: &mut Favicons,
    runtime: &Overlay,
    window: u64,
    space: Id,
    extra: &[(&str, &str)],
) {
    out.extend_from_slice(b"{\"event\":\"browserStateChanged\",\"changedSpaceId\":");
    write_id(out, space);
    for (key, value) in extra {
        string_field(out, key, value);
    }
    out.extend_from_slice(b",\"states\":[{\"spaceId\":");
    write_id(out, space);
    out.push(b',');
    let sites = fields(out, tabs, runtime, window, space, None);
    out.extend_from_slice(b"}]");
    favicons_of(
        out,
        favicons,
        window,
        partition(tabs, space).as_deref(),
        &sites,
    );
    out.push(b'}');
}

/// `space`'s sidebar as the chrome's initial state holds it, its fields with no braces around: `"activeTabId",
/// "tabs", "folders", "treeItems"` and the `"favicons"` `window` lacks. `extra_runtime`, when provided, holds
/// additional host fields by tab id; a tab of another space is left out.
pub(super) fn initial_state(
    out: &mut Vec<u8>,
    tabs: &Tabs,
    favicons: &mut Favicons,
    runtime: &Overlay,
    window: u64,
    space: Id,
    extra_runtime: Option<&json::Value<'_>>,
) {
    let sites = fields(out, tabs, runtime, window, space, extra_runtime);
    favicons_of(
        out,
        favicons,
        window,
        partition(tabs, space).as_deref(),
        &sites,
    );
}

/// `"activeTabId", "tabs", "folders", "treeItems"` of `space` as `window` shows it, each tab with its runtime fields;
/// returns the sites of its tabs.
fn fields(
    out: &mut Vec<u8>,
    tabs: &Tabs,
    overlay: &Overlay,
    window: u64,
    space: Id,
    extra_runtime: Option<&json::Value<'_>>,
) -> Vec<String> {
    let extra_runtime: HashMap<Id, &json::Value<'_>> = extra_runtime
        .and_then(json::Value::as_object)
        .unwrap_or_default()
        .iter()
        .filter_map(|(id, fields)| Some((super::tabs::parse_id(id)?, fields)))
        .collect();
    let mut tab_list = Vec::new();
    let mut folders = Vec::new();
    let mut items = Vec::new();
    let mut sites = Vec::new();
    tabs.walk(space, |id, node, index| {
        items.push((id, index));
        match &node.kind {
            Kind::Tab(tab) => {
                tab_list.push(id);
                sites.push(site_of(tab));
            }
            Kind::Folder(_) => folders.push(id),
        }
    });
    out.extend_from_slice(b"\"activeTabId\":");
    match tabs.active(window, space) {
        Some(id) => write_id(out, id),
        None => out.extend_from_slice(b"\"\""),
    }
    out.extend_from_slice(b",\"tabs\":[");
    for (at, &id) in tab_list.iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        let node = tabs.node(id).expect("walked");
        tab_snapshot(out, id, node, node.tab().expect("a tab"), overlay);
        if let Some(fields) = extra_runtime.get(&id).and_then(|fields| fields.as_object()) {
            out.pop();
            for (name, value) in fields {
                out.push(b',');
                json::string(out, name);
                out.push(b':');
                out.extend_from_slice(value.to_string().as_bytes());
            }
            out.push(b'}');
        }
    }
    out.extend_from_slice(b"],\"folders\":[");
    for (at, &id) in folders.iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        folder_snapshot(
            out,
            id,
            space,
            tabs.node(id).and_then(Node::folder).expect("a folder"),
        );
    }
    out.extend_from_slice(b"],\"treeItems\":[");
    for (at, &(id, index)) in items.iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        tree_item(out, id, tabs.node(id).expect("walked"), index);
    }
    out.push(b']');
    sites
}

/// What `changes` did to `space` as `window` sees it: `{"event":"browserStatePatch",...}`, or nothing when it did
/// nothing there.
pub(super) fn patch(
    out: &mut Vec<u8>,
    tabs: &Tabs,
    favicons: &mut Favicons,
    runtime: &Overlay,
    changes: &Changes,
    window: u64,
    space: Id,
) {
    let in_space = |id: Id| tabs.node(id).is_some_and(|node| node.space == space);
    let mut items: Vec<Id> = Vec::new();
    let mut seen = HashSet::new();
    let mut upsert_tabs: Vec<Id> = Vec::new();
    let mut upsert_folders: Vec<Id> = Vec::new();
    let whole =
        |id: Id, node: &Node, tabs_out: &mut Vec<Id>, folders_out: &mut Vec<Id>| match node.kind {
            Kind::Tab(_) => tabs_out.push(id),
            Kind::Folder(_) => folders_out.push(id),
        };
    for &id in &changes.entered {
        let mut stack = vec![id];
        while let Some(at) = stack.pop() {
            let Some(node) = tabs.node(at).filter(|node| node.space == space) else {
                continue;
            };
            if seen.insert(at) {
                items.push(at);
                whole(at, node, &mut upsert_tabs, &mut upsert_folders);
            }
            if let Some(folder) = node.folder() {
                stack.extend(folder.children.iter().rev());
            }
        }
    }
    for (siblings, before) in changes
        .lists
        .iter()
        .filter(|(siblings, _)| siblings.space == space)
    {
        if siblings.parent.is_some_and(|parent| !in_space(parent)) {
            continue;
        }
        let now = tabs.children(space, siblings.parent, siblings.section);
        for (index, &child) in now.iter().enumerate() {
            if before.get(index) != Some(&child) && seen.insert(child) {
                items.push(child);
            }
        }
    }
    let mut upserted = HashSet::new();
    for &id in upsert_tabs.iter().chain(&upsert_folders) {
        upserted.insert(id);
    }
    for &id in &changes.upserted {
        if let Some(node) = tabs.node(id).filter(|node| node.space == space)
            && upserted.insert(id)
        {
            whole(id, node, &mut upsert_tabs, &mut upsert_folders);
        }
    }
    let mut removed_tabs = Vec::new();
    let mut removed_folders = Vec::new();
    for &(left, id, is_folder) in &changes.left {
        if left == space && !in_space(id) {
            if is_folder {
                removed_folders.push(id);
            } else {
                removed_tabs.push(id);
            }
        }
    }
    let active = changes
        .active
        .iter()
        .any(|&(at, changed, _)| at == window && changed == space);
    let mut fields: Vec<(Id, Vec<Field>)> = Vec::new();
    for &(id, field) in &changes.tabs {
        if !in_space(id) || upserted.contains(&id) {
            continue;
        }
        match fields.iter_mut().find(|(tab, _)| *tab == id) {
            Some((_, list)) => list.push(field),
            None => fields.push((id, vec![field])),
        }
    }
    let structural = !items.is_empty()
        || !upsert_tabs.is_empty()
        || !upsert_folders.is_empty()
        || !removed_tabs.is_empty()
        || !removed_folders.is_empty();
    let start = out.len();
    out.extend_from_slice(b"{\"event\":\"browserStatePatch\",\"changedSpaceId\":");
    write_id(out, space);
    out.extend_from_slice(b",\"operations\":[");
    let mut any = false;
    if structural || active {
        any = true;
        out.extend_from_slice(b"{\"kind\":\"sidebarChanged\",\"spaceId\":");
        write_id(out, space);
        out.extend_from_slice(b",\"activeTabId\":");
        match tabs.active(window, space) {
            Some(id) => write_id(out, id),
            None => out.extend_from_slice(b"\"\""),
        }
        list(out, "upsertTabs", &upsert_tabs, |out, &id| {
            let node = tabs.node(id).expect("in the space");
            tab_snapshot(out, id, node, node.tab().expect("a tab"), runtime);
        });
        list(out, "removedTabIds", &removed_tabs, |out, &id| {
            write_id(out, id);
        });
        list(out, "upsertFolders", &upsert_folders, |out, &id| {
            folder_snapshot(
                out,
                id,
                space,
                tabs.node(id).and_then(Node::folder).expect("a folder"),
            );
        });
        list(out, "removedFolderIds", &removed_folders, |out, &id| {
            write_id(out, id);
        });
        list(out, "upsertTreeItems", &items, |out, &id| {
            tree_item(
                out,
                id,
                tabs.node(id).expect("in the space"),
                tabs.index_of(id),
            );
        });
        let removed_items: Vec<Id> = removed_tabs
            .iter()
            .chain(&removed_folders)
            .copied()
            .collect();
        list(out, "removedTreeItemIds", &removed_items, |out, &id| {
            write_id(out, id);
        });
        out.push(b'}');
    }
    let mut sites: Vec<String> = upsert_tabs
        .iter()
        .filter_map(|&id| tabs.node(id).and_then(Node::tab).map(site_of))
        .collect();
    for (id, list) in &fields {
        let node = tabs.node(*id).expect("in the space");
        let tab = node.tab().expect("a tab");
        let mark = out.len();
        if any {
            out.push(b',');
        }
        if tab_patch(out, space, *id, node, tab, list) {
            any = true;
            if list.contains(&Field::Url) {
                sites.push(site_of(tab));
            }
        } else {
            out.truncate(mark);
        }
    }
    if !any {
        out.truncate(start);
        return;
    }
    out.push(b']');
    favicons_of(
        out,
        favicons,
        window,
        partition(tabs, space).as_deref(),
        &sites,
    );
    out.push(b'}');
}
