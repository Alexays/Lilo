//! Turns the made-up folder into one of Lilo 0.21.0: the same data in the databases that version made, whose schema the
//! `.sql` files hold as it wrote them.
use super::fixture::NOTES;
use crate::Result;
use lilo_core::handler::tabs::format_id;
use lilo_store::{
    app::App,
    bookmarks::{BAR, Bookmarks, OTHER},
    downloads::Downloads,
    favicons::{self, Favicons},
    history::History,
    plist::{Plist, REFERENCE_DATE},
    settings::Settings,
    sqlite::Db,
    tabs::{Field, Id, Kind, Layout, Section, Tabs},
    zoom::Zoom,
};
use std::{fmt::Write as _, fs, path::Path};
use stitch_sdk::json::{self, Value};

/// A row of `INSERT`, its values SQL.
fn insert(sql: &mut String, table: &str, row: &[(&str, String)]) {
    let names: Vec<_> = row.iter().map(|(name, _)| *name).collect();
    let values: Vec<_> = row.iter().map(|(_, value)| value.as_str()).collect();
    let (names, values) = (names.join(", "), values.join(", "));
    let _ = writeln!(sql, "INSERT INTO {table} ({names}) VALUES ({values});");
}

fn text(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn maybe(value: Option<&str>) -> String {
    value.map_or_else(|| "NULL".into(), text)
}

/// A date as GRDB writes it.
fn date(ms: impl std::fmt::Display) -> String {
    format!("strftime('%Y-%m-%d %H:%M:%f', {ms} / 1000.0, 'unixepoch')")
}

fn blob(bytes: &[u8]) -> String {
    let hex = bytes.iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    });
    format!("X'{hex}'")
}

#[expect(clippy::cast_precision_loss, reason = "a date in ms")]
fn since_2001(ms: i64) -> f64 {
    ms as f64 / 1000. - REFERENCE_DATE
}

/// `value` as a binary property list, and its number among `objects`.
fn encode(value: &Plist, objects: &mut Vec<Vec<u8>>) -> u16 {
    let at = objects.len();
    objects.push(Vec::new());
    let mut out = Vec::new();
    let sized = |out: &mut Vec<u8>, kind: u8, length: usize| {
        if let Ok(length @ ..15) = u8::try_from(length) {
            out.push(kind | length);
        } else {
            out.extend([kind | 0xF, 0x11]);
            out.extend(u16::try_from(length).unwrap().to_be_bytes());
        }
    };
    let mut double = |mark: u8, value: f64| {
        out.push(mark);
        out.extend(value.to_be_bytes());
    };
    match value {
        Plist::Bool(flag) => out.push(8 + u8::from(*flag)),
        Plist::Int(value) => {
            out.push(0x13);
            out.extend(value.to_be_bytes());
        }
        Plist::Real(value) => double(0x23, *value),
        Plist::Date(value) => double(0x33, *value),
        Plist::String(value) if value.is_ascii() => {
            sized(&mut out, 0x50, value.len());
            out.extend(value.bytes());
        }
        Plist::String(value) => {
            sized(&mut out, 0x60, value.encode_utf16().count());
            out.extend(value.encode_utf16().flat_map(u16::to_be_bytes));
        }
        Plist::Array(items) => {
            sized(&mut out, 0xA0, items.len());
            for item in items {
                out.extend(encode(item, objects).to_be_bytes());
            }
        }
        Plist::Dict(fields) => {
            sized(&mut out, 0xD0, fields.len());
            for (name, _) in fields {
                let name = encode(&Plist::String(name.clone()), objects);
                out.extend(name.to_be_bytes());
            }
            for (_, value) in fields {
                out.extend(encode(value, objects).to_be_bytes());
            }
        }
        Plist::Data(value) => {
            sized(&mut out, 0x40, value.len());
            out.extend(value);
        }
        Plist::Null => unreachable!("no list made here holds one"),
    }
    objects[at] = out;
    u16::try_from(at).unwrap()
}

fn bplist(value: &Plist) -> Vec<u8> {
    let mut objects = Vec::new();
    encode(value, &mut objects);
    let mut out = b"bplist00".to_vec();
    let mut table = Vec::new();
    for object in &objects {
        table.extend(u32::try_from(out.len()).unwrap().to_be_bytes());
        out.extend(object);
    }
    let start = out.len() as u64;
    out.extend(table);
    out.extend([0, 0, 0, 0, 0, 0, 4, 2]);
    out.extend((objects.len() as u64).to_be_bytes());
    out.extend(0_u64.to_be_bytes());
    out.extend(start.to_be_bytes());
    out
}

fn dict<const N: usize>(fields: [(&str, Plist); N]) -> Plist {
    Plist::Dict(fields.map(|(name, value)| (name.into(), value)).into())
}

/// The history WebKit saves for `pages`, an address and a title each, standing on `at`.
pub fn webkit_history(at: i64, pages: &[[String; 2]]) -> Vec<u8> {
    let entries = pages.iter().map(|[url, title]| {
        dict([
            ("SessionHistoryEntryURL", string(url)),
            ("SessionHistoryEntryTitle", string(title)),
        ])
    });
    let history = dict([
        ("SessionHistoryCurrentIndex", Plist::Int(at)),
        ("SessionHistoryEntries", Plist::Array(entries.collect())),
        ("SessionHistoryVersion", Plist::Int(1)),
    ]);
    let mut state = vec![0, 0, 0, 2];
    state.extend(bplist(&dict([("SessionHistory", history)])));
    let objects = vec![string("$null"), Plist::Data(state)];
    bplist(&dict([("$objects", Plist::Array(objects))]))
}

fn string(value: &str) -> Plist {
    Plist::String(value.into())
}

fn ids(ids: impl IntoIterator<Item = Id>) -> Plist {
    Plist::Array(
        ids.into_iter()
            .map(|id| Plist::String(format_id(id)))
            .collect(),
    )
}

fn layout(layout: &Layout) -> Plist {
    match layout {
        Layout::Pane(id) => dict([("pane", dict([("tabId", string(&format_id(*id)))]))]),
        Layout::Split {
            vertical,
            ratio,
            first,
            second,
        } => dict([(
            "split",
            dict([
                ("vertical", Plist::Bool(*vertical)),
                ("ratio", Plist::Real(*ratio)),
                ("first", self::layout(first)),
                ("second", self::layout(second)),
            ]),
        )]),
    }
}

/// A list of the sidebar as Lilo 0.21 encodes its enum of tabs and folders.
fn nodes(tabs: &Tabs, space: Id, parent: Option<Id>, section: Section) -> Plist {
    let list = tabs.children(space, parent, section).iter().map(|&id| {
        let node = tabs.node(id).expect("a child is a node");
        let mut fields = vec![("id".to_owned(), string(&format_id(id)))];
        let mut put = |name: &str, value| fields.push((name.into(), value));
        let kind = match &node.kind {
            Kind::Tab(tab) => {
                put("isPinned", Plist::Bool(section == Section::Pinned));
                put("isBookmarked", Plist::Bool(section == Section::Bookmarked));
                put("isClosed", Plist::Bool(false));
                for (field, value) in tab.fields().filter(|(field, _)| !field.is_flag()) {
                    put(field.name(), string(value));
                }
                "tab"
            }
            Kind::Folder(folder) => {
                put("name", string(&folder.name));
                put("color", string(&folder.color));
                put("isCollapsed", Plist::Bool(folder.collapsed));
                put("children", nodes(tabs, space, Some(id), section));
                if let Some(split) = &folder.split {
                    put("splitLayout", layout(split));
                }
                if let Some(lock) = folder.lock {
                    put("lock", dict([("allowsBiometrics", Plist::Bool(lock))]));
                }
                "folder"
            }
        };
        dict([(kind, dict([("_0", Plist::Dict(fields))]))])
    });
    Plist::Array(list.collect())
}

fn sidebar(tabs: &Tabs, space: Id) -> Vec<u8> {
    let mut viewed = Vec::new();
    tabs.walk(space, |id, node, _| {
        if let Some(at) = node.viewed_at {
            viewed.extend([string(&format_id(id)), Plist::Date(since_2001(at))]);
        }
    });
    let list = |section| nodes(tabs, space, None, section);
    let state = tabs.space(space).expect("a space of the profile");
    let mut fields = vec![
        ("version".into(), Plist::Int(1)),
        ("activationHistory".into(), ids(state.history().copied())),
        ("viewedAt".into(), Plist::Array(viewed)),
        (
            "tree".into(),
            dict([
                ("pinned", list(Section::Pinned)),
                ("unpinned", list(Section::Unpinned)),
                ("bookmarked", list(Section::Bookmarked)),
            ]),
        ),
    ];
    if let Some(active) = tabs.active(1, space) {
        fields.push(("activeTabId".into(), string(&format_id(active))));
    }
    bplist(&Plist::Dict(fields))
}

/// Moves the profile kept in `dir` to its `lilo.db`, and its archived tabs to `archive`.
fn profile(
    state: &Settings,
    id: &str,
    dir: &Path,
    now: i64,
    archive: &mut Vec<String>,
) -> Result<()> {
    let mut sql = include_str!("released-profile.sql").to_owned();
    state.each(|key, value| {
        if let Some(key) = key.strip_prefix(id).and_then(|key| key.strip_prefix(' '))
            && !key.contains(' ')
        {
            let value = value.trim_matches('"');
            insert(
                &mut sql,
                "appState",
                &[("key", text(key)), ("value", text(value))],
            );
        }
    });
    let tabs = Tabs::open(dir, now)?;
    for (space, _) in tabs.spaces() {
        let space = format_id(space);
        let state = sidebar(&tabs, lilo_core::handler::tabs::parse_id(&space).unwrap());
        insert(
            &mut sql,
            "spaceTabStates",
            &[
                ("spaceId", text(&space)),
                ("version", "1".into()),
                ("codec", "'bplist'".into()),
                ("state", blob(&state)),
                ("updatedAt", date(now)),
            ],
        );
        for file in fs::read_dir(dir.join("states").join(&space))
            .into_iter()
            .flatten()
        {
            let file = file?;
            insert(
                &mut sql,
                "tabInteractionStates",
                &[
                    ("tabId", text(&file.file_name().to_string_lossy())),
                    ("spaceId", text(&space)),
                    ("state", blob(&fs::read(file.path())?)),
                    ("updatedAt", date(now)),
                ],
            );
        }
    }
    for entry in tabs.archived() {
        let quoted = |text: &str| Value::String(text.to_owned().into()).to_string();
        let field = |field| quoted(entry.tab.get(field).unwrap_or_default());
        let index = entry
            .index
            .map_or_else(String::new, |at| format!(r#","index":{at}"#));
        archive.push(format!(
            r#"{{"id":"{}","spaceId":"{}","url":{},"title":{},"archivedAt":{}{index}}}"#,
            format_id(entry.id),
            format_id(entry.space),
            field(Field::Url),
            field(Field::Title),
            since_2001(entry.at),
        ));
    }

    let mut history = History::open(dir)?;
    for page in history.recent_entries(usize::MAX) {
        let key = blob(&page.id.to_be_bytes());
        let from = maybe(page.opened_from.as_deref());
        insert(
            &mut sql,
            "history",
            &[
                ("id", key.clone()),
                ("url", text(&page.url)),
                ("title", text(&page.title)),
                ("host", text(&page.host)),
                ("visitCount", page.visit_count.to_string()),
                ("lastVisitedAt", date(page.last_visited_ms)),
                ("openedFrom", from.clone()),
            ],
        );
        for at in history.visits(&page.url) {
            let row = [
                ("pageId", key.clone()),
                ("visitedAt", date(at)),
                ("openedFrom", from.clone()),
            ];
            insert(&mut sql, "historyVisit", &row);
        }
    }
    let bookmarks = Bookmarks::open(dir, now)?;
    let named = |id| match id {
        BAR => "1".to_owned(),
        OTHER => "2".to_owned(),
        id => format!("made-{id}"),
    };
    let mut places = std::collections::HashMap::new();
    bookmarks.walk(|node, _| {
        places.extend(node.children.iter().enumerate().map(|(at, id)| (*id, at)));
        if node.id > OTHER {
            let number = |at: Option<i64>| at.map_or_else(|| "NULL".into(), |at| at.to_string());
            let row = [
                ("id", text(&named(node.id))),
                ("parentId", maybe(node.parent.map(named).as_deref())),
                ("index_", places[&node.id].to_string()),
                ("url", maybe(node.url.as_deref())),
                ("title", text(&node.title)),
                ("dateAdded", number(node.date_added)),
                ("dateGroupModified", number(node.date_group_modified)),
            ];
            insert(&mut sql, "chromeBookmarks", &row);
        }
    });
    for item in Downloads::open(dir, 0.)?.newest() {
        let row = [
            ("id", item.id.to_string()),
            ("url", text(&item.url)),
            ("filename", text(&item.filename)),
            ("destinationPath", text(&item.destination)),
            ("bytesReceived", item.received.to_string()),
            ("totalBytes", item.total.to_string()),
            ("state", text(&item.state)),
            ("startedAt", date(item.started * 1000.)),
            ("fileMissing", u8::from(item.missing).to_string()),
            ("source", text(&item.source)),
        ];
        insert(&mut sql, "downloads", &row);
    }
    if let Some(icon) = Favicons::open(dir)?.get(&favicons::key(None, "127.0.0.1:9")) {
        let mut data = Vec::new();
        icon.write_data_url(&mut data);
        let row = [
            ("host", text("127.0.0.1:9")),
            ("dataURL", text(String::from_utf8(data)?.trim_matches('"'))),
            ("dominantColor", text(icon.color())),
            ("updatedAt", date(icon.checked())),
        ];
        insert(&mut sql, "favicons", &row);
    }
    for (host, level) in Zoom::open(dir)?.levels() {
        let row = [("host", text(host)), ("zoom", level.to_string())];
        insert(&mut sql, "zoomLevels", &row);
    }
    Settings::open(dir, "permissions")?.0.each(|key, value| {
        let (kind, origin) = key.split_once(' ').expect("a permission has an origin");
        let (decision, at) = value.split_once(' ').expect("a permission has a date");
        let row = [
            ("id", text(key)),
            ("origin", text(origin)),
            ("type", text(kind)),
            ("decision", text(decision)),
            ("updatedAt", date(at)),
        ];
        insert(&mut sql, "sitePermissions", &row);
    });
    Settings::open(dir, "extension-settings")?
        .0
        .each(|key, value| {
            let (extension, key) = key.split_once(' ').expect("a setting has an extension");
            let row = [
                ("extensionId", text(extension)),
                ("key", text(key)),
                ("value", text(value)),
            ];
            insert(&mut sql, "extensionSettings", &row);
        });
    drop((tabs, history, bookmarks));
    write(dir, "lilo.db", &sql)
}

/// Puts the database `sql` makes in the place of the stores of `dir`.
fn write(dir: &Path, name: &str, sql: &str) -> Result<()> {
    lilo_store::drain();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "log" || e == "run") {
            fs::remove_file(path)?;
        }
    }
    let _ = fs::remove_dir_all(dir.join("states"));
    let db = Db::open(&dir.join(name), true)?;
    db.exec("PRAGMA journal_mode = WAL")?;
    Ok(db.exec(&format!("BEGIN;\n{sql}COMMIT;"))?)
}

/// Whether nothing of 0.21.0 is left in `root` to take over.
pub fn taken(root: &Path) -> Result<bool> {
    let mut left = root.join("global.db").exists() || root.join("ArchivedTabs.json").exists();
    for entry in fs::read_dir(root.join("Profiles"))? {
        left |= entry?.path().join("lilo.db").exists();
    }
    Ok(!left)
}

/// Changes a copy of an extension as 0.21.0 did for WebKit.
fn prepare(copy: &Path) -> Result<()> {
    let manifest = copy.join("manifest.json");
    let text = fs::read_to_string(&manifest)?;
    let wrapped = r#""lilo_service_worker":"worker.js","service_worker":"lilo-background-wrapper.js?lilo=0011223344556677""#;
    let changed = text.replace(r#""service_worker":"worker.js""#, wrapped);
    assert_ne!(changed, text);
    fs::write(manifest, changed)?;
    fs::create_dir(copy.join("_lilo"))?;
    for (name, text) in [
        (
            "lilo-background-prelude.js",
            "globalThis.__liloWorkerScript = 'worker.js';",
        ),
        (
            "lilo-background-wrapper.js",
            "importScripts('lilo-background-prelude.js', 'worker.js');",
        ),
        (
            "_lilo/metadata.json",
            r#"{"originalServiceWorker":"worker.js","originalType":"classic","preparedBy":"Lilo","schema":1}"#,
        ),
    ] {
        fs::write(copy.join(name), text)?;
    }
    Ok(())
}

pub fn release(root: &Path, now: i64) -> Result<()> {
    let mut sql = include_str!("released-app.sql").to_owned();
    let app = App::open(root)?;
    let state = Settings::open(root, "state")?.0;
    let mut profiles = Vec::new();
    let mut extensions = String::new();
    state.each(|key, value| {
        let json = json::parse(value.as_bytes()).expect("a record is JSON");
        let field = |name| match json.get(name) {
            Some(Value::String(value)) => text(value),
            Some(value) => value.to_string(),
            None => "NULL".into(),
        };
        match key.split(' ').collect::<Vec<_>>()[..] {
            ["profile", id] => {
                profiles.push(id.to_owned());
                let row = [
                    ("id", text(id)),
                    ("name", field("name")),
                    ("isDefault", field("isDefault")),
                    ("createdAt", date(field("createdAt"))),
                    ("modifiedAt", date(field("modifiedAt"))),
                    ("color", field("color")),
                ];
                insert(&mut sql, "profiles", &row);
            }
            [profile, "extension", id] => {
                let row = [
                    ("id", text(id)),
                    ("profile_id", text(profile)),
                    ("name", field("name")),
                    ("version", field("version")),
                    ("enabled", field("enabled")),
                    ("install_date", date(field("installDate"))),
                    ("path", field("path")),
                ];
                insert(&mut extensions, "installed_extensions", &row);
            }
            ["app", key] => {
                let value = value.trim_matches('"');
                insert(
                    &mut sql,
                    "appState",
                    &[("key", text(key)), ("value", text(value))],
                );
            }
            _ => {}
        }
    });
    sql.push_str(&extensions);
    for space in app.spaces() {
        let row = [
            ("id", text(&format_id(space.id))),
            ("name", text(&space.props.name)),
            ("icon", text(&space.props.icon)),
            ("color", text(&space.props.color)),
            ("profileId", text(&format_id(space.profile))),
            ("sortOrder", space.props.sort_order.to_string()),
            ("createdAt", date(space.props.created_at)),
            ("modifiedAt", date(space.props.modified_at)),
            (
                "archiveAfterHours",
                space.props.archive_after_hours.to_string(),
            ),
            ("colorMode", text(&space.props.color_mode)),
            ("material", text(&space.props.material)),
        ];
        insert(&mut sql, "spaces", &row);
    }
    for (number, window) in app.windows() {
        let row = [
            ("sortOrder", (number - 1).to_string()),
            ("frame", text(&window.frame)),
            ("spaceId", maybe(window.space.map(format_id).as_deref())),
        ];
        insert(&mut sql, "windows", &row);
    }
    Settings::open(root, "settings")?.0.each(|key, value| {
        insert(
            &mut sql,
            "settings",
            &[("key", text(key)), ("value", text(value))],
        );
    });
    drop(app);
    let mut archive = Vec::new();
    for id in &profiles {
        let dir = root.join("Profiles").join(id);
        prepare(&dir.join("Extensions").join(NOTES))?;
        profile(&state, id, &dir, now, &mut archive)?;
    }
    drop(state);
    fs::write(
        root.join("ArchivedTabs.json"),
        format!("[{}]", archive.join(",")),
    )?;
    write(root, "global.db", &sql)
}
