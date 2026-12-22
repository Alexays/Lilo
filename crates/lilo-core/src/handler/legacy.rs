//! The databases Lilo kept before lilo-core, read once into its stores: the app's `global.db` and each profile's
//! `lilo.db`, in the shapes the app wrote them through GRDB. A file goes once every part of it is in and synced; a part
//! that fails keeps it for the next launch, whose import adds nothing a store already holds.

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use lilo_store::import::base64;
use lilo_store::plist::{self, Plist, REFERENCE_DATE};
use lilo_store::settings::Settings;
use lilo_store::sqlite::Db;
use lilo_store::tabs::Id;
use stitch_sdk::json::{self, Value};

use super::Core;
use super::app::AppCore;
use super::tabs::{format_id, parse_id};

/// A GRDB date, `YYYY-MM-DD HH:MM:SS.SSS` in UTC, as ms since 1970.
fn ms(column: &str) -> String {
    format!("CAST(ROUND((julianday({column}) - 2440587.5) * 86400000) AS INTEGER)")
}

/// A GRDB boolean as JSON.
fn boolean(column: &str) -> String {
    format!("json(CASE WHEN {column} THEN 'true' ELSE 'false' END)")
}

/// The text of `sql`'s first column and row: a JSON array built by SQLite.
fn array(db: &Db, sql: &str) -> io::Result<String> {
    let mut value = None;
    db.rows(sql, |row| value = row.text(0).map(str::to_owned))?;
    Ok(value.unwrap_or_else(|| "[]".to_owned()))
}

/// Each `(key, value)` row of `sql`.
fn pairs(db: &Db, sql: &str, entries: &mut Vec<(String, String)>) -> io::Result<()> {
    db.rows(sql, |row| {
        if let (Some(key), Some(value)) = (row.text(0), row.text(1)) {
            entries.push((key.to_owned(), value.to_owned()));
        }
    })
}

fn import(settings: &Settings, entries: &[(String, String)]) -> io::Result<()> {
    if entries.is_empty() {
        return Ok(());
    }
    settings.import(
        entries
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str())),
    )
}

/// A part of a database to move in, by name.
type Part<'a> = (&'a str, &'a dyn Fn(&Db) -> io::Result<()>);

/// Runs every part, then removes the database at `path` once all of them moved in; else the first failure. A damaged
/// database becomes `<name>.unreadable`, kept for recovery and never read again; any other failure is tried again.
fn move_in(path: &Path, parts: &[Part<'_>], also: &[&Path]) -> io::Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let moved = Db::open(path, false).and_then(|db| {
        let mut failed = None;
        for (name, part) in parts {
            if let Err(error) = part(&db) {
                failed.get_or_insert_with(|| {
                    io::Error::new(error.kind(), format!("{name}: {error}"))
                });
            }
        }
        failed.map_or(Ok(()), Err)
    });
    let sibling = |suffix: &str| {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    };
    let files = ["", "-wal", "-shm"];
    match moved {
        Ok(()) => {
            for suffix in files {
                remove(&sibling(suffix))?;
            }
            also.iter().try_for_each(|path| remove(path))
        }
        Err(error) if error.kind() == io::ErrorKind::InvalidData => {
            for suffix in files {
                match std::fs::rename(sibling(suffix), sibling(&format!(".unreadable{suffix}"))) {
                    Err(failure) if failure.kind() != io::ErrorKind::NotFound => {
                        return Err(failure);
                    }
                    _ => {}
                }
            }
            Err(error)
        }
        Err(error) => Err(error),
    }
}

fn remove(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

impl Core {
    fn call(&self, action: &str, payload: &str) -> io::Result<()> {
        let reply =
            self.handle(format!(r#"{{"action":"{action}","payload":{payload}}}"#).as_bytes());
        if reply.starts_with(b"{\"error\":") {
            return Err(io::Error::other(
                String::from_utf8_lossy(&reply).into_owned(),
            ));
        }
        Ok(())
    }

    /// Moves in what the profile and its spaces kept, wherever the folder of `home` still holds it. A caller that goes on
    /// after a failure would write to the stores, which then take nothing more from the older ones.
    pub(super) fn take_over(&self) -> io::Result<()> {
        let archive = self.home.dir().join("ArchivedTabs.json");
        if !self.dir.join("lilo.db").exists() && !archive.exists() {
            return Ok(());
        }
        let list = self.home.handle(br#"{"action":"spaces.list"}"#);
        let list = json::parse(&list).map_err(io::Error::other)?;
        let profile = format_id(self.profile);
        let (mut own, mut known) = (Vec::new(), Vec::new());
        for space in list.as_array().unwrap_or_default() {
            if space.get("profileId").and_then(Value::as_str) == Some(&profile) {
                own.push(space.to_string());
            }
            known.extend(space.get("id").map(ToString::to_string));
        }
        let mut file = String::new();
        string(&mut file, &archive.to_string_lossy());
        let (own, known) = (own.join(","), known.join(","));
        self.call(
            "legacy.moveIn",
            &format!(r#"{{"spaces":[{own}],"archiveFile":{file},"knownSpaces":[{known}]}}"#),
        )
    }

    /// The profile's `lilo.db` and its tabs from the shared `ArchivedTabs.json`; `{"spaces"}` are its spaces' props,
    /// whose saved sidebars move in with them.
    pub(super) fn move_in(&self, payload: &Value<'_>) -> io::Result<()> {
        let spaces = payload
            .get("spaces")
            .and_then(Value::as_array)
            .unwrap_or_default();
        move_in(
            &self.dir.join("lilo.db"),
            &[
                ("history", &|db| self.history_in(db)),
                ("bookmarks", &|db| self.bookmarks_in(db)),
                ("favicons", &|db| self.favicons_in(db)),
                ("tabs", &|db| self.tabs_in(db, spaces)),
                ("permissions", &|db| self.permissions_in(db)),
                ("zoom", &|db| self.zoom_in(db)),
                ("page states", &|db| self.states_in(db)),
                ("downloads", &|db| self.downloads_in(db)),
                ("extension settings", &|db| self.extension_settings_in(db)),
                ("user scripts", &|db| self.user_scripts_in(db)),
            ],
            &[],
        )?;
        if let Some(archive) = payload.get("archiveFile").and_then(Value::as_str) {
            let known = payload
                .get("knownSpaces")
                .and_then(Value::as_array)
                .unwrap_or_default();
            self.archive_in(Path::new(archive), spaces, known)?;
        }
        Ok(())
    }

    /// Moves in this profile's tabs of the archive file kept before lilo-core. The file keeps the tabs of the other
    /// spaces still in `known` until their profile opens, and goes once none is left; `tabs.importLegacy` skips tabs
    /// already known, so after a failed rewrite the next open moves nothing twice.
    fn archive_in(&self, path: &Path, spaces: &[Value<'_>], known: &[Value<'_>]) -> io::Result<()> {
        let raw = match std::fs::read_to_string(path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        let Ok(parsed) = json::parse(&raw) else {
            return Ok(());
        };
        let Some(entries) = parsed.as_array() else {
            return Ok(());
        };
        let owned: HashSet<Id> = spaces
            .iter()
            .filter(|space| !space.get("isPrivate").is_some_and(Value::truthy))
            .filter_map(|space| space.get("id").and_then(Value::as_str).and_then(parse_id))
            .collect();
        let known: HashSet<Id> = known
            .iter()
            .filter_map(|space| space.as_str().and_then(parse_id))
            .collect();
        let mut mine = String::from(r#"{"archive":["#);
        let mut rest = String::from("[");
        for entry in entries {
            let Some(space) = entry
                .get("spaceId")
                .and_then(Value::as_str)
                .and_then(parse_id)
            else {
                continue;
            };
            if owned.contains(&space) {
                let Some(fields) = entry.as_object() else {
                    continue;
                };
                if !mine.ends_with('[') {
                    mine.push(',');
                }
                mine.push('{');
                for (key, value) in fields {
                    if key == "archivedAt" {
                        continue;
                    }
                    string(&mut mine, key);
                    let _ = write!(mine, ":{value},");
                }
                // JSONEncoder's default: seconds since 2001.
                let at = entry
                    .get("archivedAt")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                #[expect(clippy::cast_possible_truncation, reason = "a date in ms")]
                let ms = ((at + REFERENCE_DATE) * 1000.0) as i64;
                let _ = write!(mine, r#""archivedAt":{ms}}}"#);
            } else if known.contains(&space) {
                if !rest.ends_with('[') {
                    rest.push(',');
                }
                let _ = write!(rest, "{entry}");
            }
        }
        mine.push_str("]}");
        rest.push(']');
        if !mine.ends_with("[]}") {
            self.call("tabs.importLegacy", &mine)?;
        }
        if rest == "[]" {
            remove(path)
        } else {
            let part = path.with_extension("part");
            let mut file = std::fs::File::create(&part)?;
            file.write_all(rest.as_bytes())?;
            stitch_sdk::sync(&file)?;
            std::fs::rename(&part, path)
        }
    }

    fn history_in(&self, db: &Db) -> io::Result<()> {
        if !db.has_table("history")? {
            return Ok(());
        }
        // A profile from before visits were kept has each page's last.
        let visits = if db.has_table("historyVisit")? {
            format!(
                "(SELECT json_group_array(json_object('time', {}, 'openedFrom', openedFrom)) FROM historyVisit WHERE pageId = h.id)",
                ms("visitedAt")
            )
        } else {
            format!(
                "json_array(json_object('time', {}, 'openedFrom', openedFrom))",
                ms("lastVisitedAt")
            )
        };
        let pages = array(
            db,
            &format!(
                "SELECT json_group_array(json_object('url', url, 'title', title, 'visitCount', visitCount,
                   'lastVisitTime', {}, 'openedFrom', openedFrom, 'visits', json({visits}))) FROM history h",
                ms("lastVisitedAt")
            ),
        )?;
        if pages == "[]" {
            return Ok(());
        }
        self.call("import", &format!(r#"{{"pages":{pages}}}"#))
    }

    /// None when the table holds only the permanent folders.
    fn bookmarks_in(&self, db: &Db) -> io::Result<()> {
        if !db.has_table("chromeBookmarks")? {
            return Ok(());
        }
        let nodes = array(
            db,
            "SELECT json_group_array(json_object('id', id, 'parentId', parentId, 'index', index_, 'url', url,
               'title', title, 'dateAdded', dateAdded, 'dateGroupModified', dateGroupModified)) FROM chromeBookmarks
             WHERE EXISTS (SELECT 1 FROM chromeBookmarks WHERE id NOT IN ('0', '1', '2'))",
        )?;
        if nodes == "[]" {
            return Ok(());
        }
        self.call("bookmarks.import", &format!(r#"{{"nodes":{nodes}}}"#))
    }

    /// Newest first: lilo-core keeps the first icon of a site.
    fn favicons_in(&self, db: &Db) -> io::Result<()> {
        if !db.has_table("favicons")? {
            return Ok(());
        }
        let icons = array(
            db,
            &format!(
                "SELECT json_group_array(json_object('url', 'https://' || host || '/', 'dataURL', dataURL,
                   'checked', {}, 'color', dominantColor)) FROM (SELECT * FROM favicons ORDER BY updatedAt DESC)",
                ms("updatedAt")
            ),
        )?;
        if icons == "[]" {
            return Ok(());
        }
        self.call("favicons.import", &format!(r#"{{"icons":{icons}}}"#))
    }

    fn tabs_in(&self, db: &Db, spaces: &[Value<'_>]) -> io::Result<()> {
        if !db.has_table("spaceTabStates")? {
            return Ok(());
        }
        let mut states = BTreeMap::new();
        db.rows(
            "SELECT spaceId, state FROM spaceTabStates WHERE codec = 'bplist' AND version <= 1",
            |row| {
                if let (Some(space), Some(Ok(state))) = (row.text(0), row.blob(1).map(plist::parse))
                {
                    states.insert(space.to_owned(), state);
                }
            },
        )?;
        let mut out = String::from(r#"{"spaces":["#);
        for space in spaces
            .iter()
            .filter(|space| !space.get("isPrivate").is_some_and(Value::truthy))
        {
            let Some(props) = space.as_object() else {
                continue;
            };
            if !out.ends_with('[') {
                out.push(',');
            }
            out.push('{');
            for (key, value) in props {
                string(&mut out, key);
                let _ = write!(out, ":{value},");
            }
            out.push_str(r#""state":"#);
            let id = space.get("id").and_then(Value::as_str).unwrap_or_default();
            sidebar(&mut out, states.get(id).unwrap_or(&Plist::Null));
            out.push('}');
        }
        out.push_str("]}");
        if !out.ends_with("[]}") {
            self.call("tabs.importLegacy", &out)?;
        }
        Ok(())
    }

    /// Less their external app decisions, which were for no scheme in particular.
    pub(super) fn permissions_in(&self, db: &Db) -> io::Result<()> {
        if !db.has_table("sitePermissions")? {
            return Ok(());
        }
        let mut entries = Vec::new();
        let sql = format!(
            "SELECT type, origin, decision, {} FROM sitePermissions
             WHERE type <> 'external-scheme' AND decision IN ('allow','deny')",
            ms("updatedAt")
        );
        db.rows(&sql, |row| {
            if let (Some(kind), Some(origin), Some(decision)) =
                (row.text(0), row.text(1), row.text(2))
            {
                let key = format!(
                    "{} {}",
                    kind.trim().to_lowercase(),
                    origin.trim().to_lowercase()
                );
                entries.push((
                    key,
                    format!("{decision} {}", row.int(3).unwrap_or_default()),
                ));
            }
        })?;
        import(&self.permissions, &entries)
    }

    fn zoom_in(&self, db: &Db) -> io::Result<()> {
        if !db.has_table("zoomLevels")? {
            return Ok(());
        }
        let levels = array(
            db,
            "SELECT json_group_array(json_object('host', host, 'zoom', zoom)) FROM zoomLevels
             WHERE host IS NOT NULL AND zoom IS NOT NULL",
        )?;
        if levels == "[]" {
            return Ok(());
        }
        self.call("zoom.import", &format!(r#"{{"levels":{levels}}}"#))
    }

    fn states_in(&self, db: &Db) -> io::Result<()> {
        if !db.has_table("tabInteractionStates")? {
            return Ok(());
        }
        let mut spaces: BTreeMap<String, Vec<(String, Vec<u8>)>> = BTreeMap::new();
        db.rows(
            "SELECT spaceId, tabId, state FROM tabInteractionStates",
            |row| {
                if let (Some(space), Some(tab), Some(state)) =
                    (row.text(0), row.text(1), row.blob(2))
                {
                    spaces
                        .entry(space.to_owned())
                        .or_default()
                        .push((tab.to_owned(), state.to_vec()));
                }
            },
        )?;
        let mut store = self.states();
        spaces
            .iter()
            .try_for_each(|(space, states)| store.import(space, states))
    }

    fn downloads_in(&self, db: &Db) -> io::Result<()> {
        if !db.has_table("downloads")? {
            return Ok(());
        }
        let mut items = String::from(r#"{"items":["#);
        db.rows(
            &format!(
                "SELECT json_object('id', id, 'url', url, 'filename', ifnull(filename, ''),
                   'destinationPath', ifnull(destinationPath, ''), 'bytesReceived', ifnull(bytesReceived, 0),
                   'totalBytes', ifnull(totalBytes, -1), 'state', ifnull(state, 'interrupted'),
                   'startedAt', {} / 1000.0, 'endedAt', {} / 1000.0, 'fileMissing', {},
                   'source', ifnull(source, 'wk'), 'error', error, 'mimeType', mimeType), resumeData
                 FROM downloads WHERE id IS NOT NULL AND url IS NOT NULL AND startedAt IS NOT NULL",
                ms("startedAt"),
                ms("endedAt"),
                boolean("fileMissing")
            ),
            |row| {
                let Some(item) = row.text(0).and_then(|item| item.strip_suffix('}')) else {
                    return;
                };
                if !items.ends_with('[') {
                    items.push(',');
                }
                items.push_str(item);
                if let Some(resume) = row.blob(1) {
                    let mut encoded = Vec::new();
                    base64(&mut encoded, resume);
                    let _ = write!(items, r#","resumeData":"{}""#, String::from_utf8_lossy(&encoded));
                }
                items.push('}');
            },
        )?;
        if items.ends_with('[') {
            return Ok(());
        }
        items.push_str("]}");
        self.call("downloads.import", &items)
    }

    fn extension_settings_in(&self, db: &Db) -> io::Result<()> {
        if !db.has_table("extensionSettings")? {
            return Ok(());
        }
        let mut entries = Vec::new();
        pairs(
            db,
            "SELECT extensionId || ' ' || key, value FROM extensionSettings
             WHERE instr(extensionId, ' ') = 0 AND json_valid(value)",
            &mut entries,
        )?;
        import(&self.extension_settings, &entries)
    }

    /// An extension's registrations and worlds, in registration order, as `chrome.userScripts` gives them.
    fn user_scripts_in(&self, db: &Db) -> io::Result<()> {
        if !db.has_table("registeredUserScripts")? || !db.has_table("userScriptWorldConfigs")? {
            return Ok(());
        }
        let mut entries = Vec::new();
        pairs(
            db,
            &format!(
                "SELECT extensionId || ' scripts', json_group_array(json_object('id', id, 'matches', json(matches),
                   'excludeMatches', json(excludeMatches), 'includeGlobs', json(includeGlobs),
                   'excludeGlobs', json(excludeGlobs), 'js', json(js), 'allFrames', {}, 'runAt', runAt,
                   'world', world, 'worldId', nullif(worldId, '')))
                 FROM (SELECT * FROM registeredUserScripts ORDER BY rowid) GROUP BY extensionId
                 UNION ALL
                 SELECT extensionId || ' worlds', json_group_array(json_object('worldId', nullif(worldId, ''),
                   'csp', csp, 'messaging', {}))
                 FROM (SELECT * FROM userScriptWorldConfigs ORDER BY rowid) GROUP BY extensionId",
                boolean("allFrames"),
                boolean("messaging")
            ),
            &mut entries,
        )?;
        import(&self.user_scripts, &entries)
    }
}

/// A space's saved sidebar as `tabs.importLegacy` reads it: its tree's sections, active tab, activation history, and
/// when each tab was last seen, in ms.
fn sidebar(out: &mut String, state: &Plist) {
    out.push_str(r#"{"activationHistory":["#);
    let history = state
        .get("activationHistory")
        .map_or(&[][..], Plist::as_array);
    for (at, id) in history.iter().filter_map(Plist::as_str).enumerate() {
        if at > 0 {
            out.push(',');
        }
        string(out, id);
    }
    out.push_str(r#"],"viewedAt":{"#);
    // A dictionary keyed by UUID encodes as an array of keys and values in turn.
    let viewed = state.get("viewedAt").map_or(&[][..], Plist::as_array);
    let mut first = true;
    for pair in viewed.chunks_exact(2) {
        if let (Some(id), Plist::Date(at)) = (pair[0].as_str(), &pair[1]) {
            if !first {
                out.push(',');
            }
            first = false;
            string(out, id);
            #[expect(clippy::cast_possible_truncation, reason = "a date in ms")]
            let _ = write!(out, ":{}", ((at + REFERENCE_DATE) * 1000.0) as i64);
        }
    }
    out.push_str(r#"},"tree":{"#);
    let tree = state.get("tree").unwrap_or(&Plist::Null);
    for (at, section) in ["pinned", "unpinned", "bookmarked"].into_iter().enumerate() {
        if at > 0 {
            out.push(',');
        }
        let _ = write!(out, r#""{section}":"#);
        nodes(out, tree.get(section).map_or(&[][..], Plist::as_array));
    }
    out.push('}');
    if let Some(active) = state.get("activeTabId").and_then(Plist::as_str) {
        out.push_str(r#","activeTabId":"#);
        string(out, active);
    }
    out.push('}');
}

fn nodes(out: &mut String, items: &[Plist]) {
    out.push('[');
    let mut first = true;
    for item in items {
        let mark = out.len();
        if !first {
            out.push(',');
        }
        if node(out, item) {
            first = false;
        } else {
            out.truncate(mark);
        }
    }
    out.push(']');
}

/// A sidebar node, from the plist of its Codable enum: `{"tab":{"_0":tab}}` or `{"folder":{"_0":folder}}`, whose
/// fields lilo-core reads by the same names. False for neither.
fn node(out: &mut String, node: &Plist) -> bool {
    if let Some(tab) = node
        .get("tab")
        .and_then(|tab| tab.get("_0"))
        .filter(|tab| matches!(tab, Plist::Dict(_)))
    {
        value(out, tab);
        return true;
    }
    let Some(Plist::Dict(fields)) = node.get("folder").and_then(|folder| folder.get("_0")) else {
        return false;
    };
    out.push('{');
    let mut first = true;
    for (key, field) in fields {
        let mark = out.len();
        if !first {
            out.push(',');
        }
        string(out, key);
        out.push(':');
        let kept = match key.as_str() {
            "children" => {
                nodes(out, field.as_array());
                true
            }
            "splitLayout" => layout(out, field),
            _ => {
                value(out, field);
                true
            }
        };
        if kept {
            first = false;
        } else {
            out.truncate(mark);
        }
    }
    if !fields.iter().any(|(key, _)| key == "children") {
        out.push_str(if first { "" } else { "," });
        out.push_str(r#""children":[]"#);
    }
    out.push('}');
    true
}

/// `{"pane":{"tabId"}}` or `{"split":{vertical, ratio, first, second}}` as lilo-core reads a layout. False for neither.
fn layout(out: &mut String, layout: &Plist) -> bool {
    if let Some(pane) = layout.get("pane") {
        value(out, pane);
        return true;
    }
    let Some(Plist::Dict(fields)) = layout.get("split") else {
        return false;
    };
    let mark = out.len();
    out.push('{');
    for (at, (key, field)) in fields.iter().enumerate() {
        if at > 0 {
            out.push(',');
        }
        string(out, key);
        out.push(':');
        if matches!(key.as_str(), "first" | "second") {
            if !self::layout(out, field) {
                out.truncate(mark);
                return false;
            }
        } else {
            value(out, field);
        }
    }
    out.push('}');
    if fields
        .iter()
        .filter(|(key, _)| key == "first" || key == "second")
        .count()
        < 2
    {
        out.truncate(mark);
        return false;
    }
    true
}

fn string(out: &mut String, text: &str) {
    let mut bytes = Vec::new();
    json::string(&mut bytes, text);
    out.push_str(&String::from_utf8_lossy(&bytes));
}

/// A plist value as JSON; data, which none of these hold, as null.
fn value(out: &mut String, value: &Plist) {
    match value {
        Plist::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        Plist::Int(number) => {
            let _ = write!(out, "{number}");
        }
        Plist::Real(number) | Plist::Date(number) => {
            let mut bytes = Vec::new();
            json::number(&mut bytes, *number);
            out.push_str(&String::from_utf8_lossy(&bytes));
        }
        Plist::String(text) => string(out, text),
        Plist::Array(items) => {
            out.push('[');
            for (at, item) in items.iter().enumerate() {
                if at > 0 {
                    out.push(',');
                }
                self::value(out, item);
            }
            out.push(']');
        }
        Plist::Dict(fields) => {
            out.push('{');
            for (at, (key, field)) in fields.iter().enumerate() {
                if at > 0 {
                    out.push(',');
                }
                string(out, key);
                out.push(':');
                self::value(out, field);
            }
            out.push('}');
        }
        Plist::Null | Plist::Data(_) => out.push_str("null"),
    }
}

impl AppCore {
    /// The app's `global.db`: its settings, spaces and windows, profiles, last active profile and installed
    /// extensions, and each profile's `lilo.db`'s selected spaces. The disk reserve the old store kept goes with it.
    pub fn move_in(&self) -> io::Result<()> {
        let global = self.dir.join("global.db");
        move_in(
            &global,
            &[
                ("settings", &|db| {
                    if !db.has_table("settings")? {
                        return Ok(());
                    }
                    let mut entries = Vec::new();
                    pairs(db, "SELECT key, value FROM settings", &mut entries)?;
                    import(&self.settings, &entries)
                }),
                ("spaces", &|db| self.spaces_in(db)),
                ("state", &|db| self.state_in(db, &global)),
            ],
            &[&self.dir.join("disk-reserve")],
        )
    }

    fn spaces_in(&self, db: &Db) -> io::Result<()> {
        if !db.has_table("windows")? || !db.has_table("spaces")? {
            return Ok(());
        }
        let columns = db.columns("spaces")?;
        let or = |column: &str, fallback: &str| {
            if columns.iter().any(|name| name == column) {
                column.to_owned()
            } else {
                format!("'{fallback}'")
            }
        };
        let now = super::now_ms();
        let spaces = array(
            db,
            &format!(
                "SELECT json_group_array(json_object('id', ifnull(id, ''), 'profileId', ifnull(profileId, ''),
                   'name', ifnull(name, ''), 'icon', ifnull(icon, ''), 'color', ifnull(color, ''),
                   'sortOrder', ifnull(sortOrder, 0), 'archiveAfterHours', ifnull(archiveAfterHours, 12),
                   'colorMode', {}, 'material', {}, 'createdAt', ifnull({}, {now}), 'modifiedAt', ifnull({}, {now})))
                 FROM (SELECT * FROM spaces ORDER BY sortOrder)",
                or("colorMode", "fixed"),
                or("material", "solid"),
                ms("createdAt"),
                ms("modifiedAt")
            ),
        )?;
        // The table's order is the restore slot, as a window's number is: the first reopens as window 1.
        let windows = array(
            db,
            "SELECT json_group_array(json_object('window', slot, 'frame', ifnull(frame, ''), 'space', spaceId))
             FROM (SELECT row_number() OVER (ORDER BY sortOrder) AS slot, frame, spaceId FROM windows)",
        )?;
        let reply = self.handle(
            format!(r#"{{"action":"import","payload":{{"spaces":{spaces},"windows":{windows}}}}}"#)
                .as_bytes(),
        );
        if reply.starts_with(b"{\"error\":") {
            return Err(io::Error::other(
                String::from_utf8_lossy(&reply).into_owned(),
            ));
        }
        Ok(())
    }

    /// Keyed as `state.*` reads them. A profile database from before its own site permissions first takes the app's,
    /// as the old store's migration gave them.
    fn state_in(&self, db: &Db, global: &Path) -> io::Result<()> {
        let mut entries = Vec::new();
        if db.has_table("profiles")? {
            pairs(
                db,
                &format!(
                    "SELECT 'profile ' || id, json_object('name', name, 'isDefault', {}, 'color', color,
                       'createdAt', {}, 'modifiedAt', {}) FROM profiles",
                    boolean("isDefault"),
                    ms("createdAt"),
                    ms("modifiedAt")
                ),
                &mut entries,
            )?;
        }
        if db.has_table("appState")? {
            pairs(
                db,
                "SELECT 'app ' || key, json_quote(value) FROM appState WHERE key = 'lastActiveProfileId'",
                &mut entries,
            )?;
        }
        if db.has_table("installed_extensions")? {
            let mut emptied = false;
            if db.has_table("grdb_migrations")? {
                db.rows(
                    "SELECT 1 WHERE NOT EXISTS (SELECT 1 FROM grdb_migrations WHERE identifier = 'v4')",
                    |_| emptied = true,
                )?;
            }
            // Up to v4 an empty host list stood for every host the manifest asks for, now a missing one.
            let access = if emptied {
                "CASE WHEN json_array_length(site_access, '$.hosts') = 0 THEN json_remove(site_access, '$.hosts') ELSE site_access END"
            } else {
                "site_access"
            };
            pairs(
                db,
                &format!(
                    "SELECT profile_id || ' extension ' || id, json_object('name', name, 'version', version,
                       'path', path, 'enabled', {}, 'installDate', {}) FROM installed_extensions
                     UNION ALL
                     SELECT profile_id || ' access ' || id, {access} FROM installed_extensions
                     WHERE site_access <> '' AND json_valid(site_access)",
                    boolean("enabled"),
                    ms("install_date")
                ),
                &mut entries,
            )?;
        }
        let permissions = db.has_table("sitePermissions")?;
        let profiles = self.dir.join("Profiles");
        for entry in std::fs::read_dir(&profiles).into_iter().flatten().flatten() {
            let id = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path().join("lilo.db");
            if !id
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
                || !path.exists()
            {
                continue;
            }
            let mut share = || -> io::Result<()> {
                let profile = Db::open(&path, false)?;
                if profile.has_table("appState")? {
                    pairs(
                        &profile,
                        &format!(
                            "SELECT '{id} ' || key, json_quote(value) FROM appState
                             WHERE key IN ('lastActiveSpaceId', 'lastPersistentSpaceId')"
                        ),
                        &mut entries,
                    )?;
                }
                if permissions && !profile.has_table("sitePermissions")? {
                    profile.exec(&format!(
                        "ATTACH DATABASE '{}' AS global;
                         CREATE TABLE sitePermissions AS SELECT origin, type, decision, updatedAt FROM global.sitePermissions;
                         DETACH DATABASE global",
                        global.to_string_lossy().replace('\'', "''")
                    ))?;
                }
                Ok(())
            };
            match share() {
                // Its own move-in tells and sets it aside: the app's database is whole.
                Err(error) if error.kind() == io::ErrorKind::InvalidData => {}
                shared => shared?,
            }
        }
        import(&self.state, &entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(handle: impl Fn(&[u8]) -> Vec<u8>, action: &str, payload: &str) -> String {
        let message = format!(r#"{{"action":"{action}","payload":{payload}}}"#);
        String::from_utf8(handle(message.as_bytes())).unwrap()
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lilo-legacy-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const PROFILE: &str = "
        CREATE TABLE history (id TEXT PRIMARY KEY, url TEXT, title TEXT, visitCount INTEGER, lastVisitedAt DATETIME,
          openedFrom TEXT, host TEXT);
        CREATE TABLE historyVisit (id INTEGER PRIMARY KEY, pageId TEXT, visitedAt DATETIME, openedFrom TEXT);
        INSERT INTO history VALUES ('p', 'https://a.example/', 'A', 2, '2025-06-15 14:13:20.500', NULL, 'a.example');
        INSERT INTO historyVisit (pageId, visitedAt, openedFrom) VALUES ('p', '2025-06-14 14:13:20.000', 'project'),
          ('p', '2025-06-15 14:13:20.500', NULL);
        CREATE TABLE sitePermissions (id TEXT, origin TEXT, type TEXT, decision TEXT, updatedAt DATETIME);
        INSERT INTO sitePermissions VALUES ('1', 'https://a.example', 'camera', 'allow', '2025-01-01 00:00:00.000'),
          ('2', 'https://a.example', 'external-scheme', 'allow', '2025-01-01 00:00:00.000');
        CREATE TABLE downloads (id INTEGER PRIMARY KEY, url TEXT, filename TEXT, destinationPath TEXT, bytesReceived INTEGER,
          totalBytes INTEGER, state TEXT, error TEXT, resumeData BLOB, startedAt DATETIME, endedAt DATETIME, mimeType TEXT,
          fileMissing BOOLEAN, source TEXT);
        INSERT INTO downloads VALUES (7, 'https://a.example/f.zip', 'f.zip', '/tmp/f.zip', 5, 10, 'interrupted', NULL,
          x'010203', '2025-01-01 00:00:01.250', NULL, NULL, 0, 'wk');
        CREATE TABLE extensionSettings (extensionId TEXT, key TEXT, value TEXT);
        INSERT INTO extensionSettings VALUES ('ext', 'proxy', '{\"mode\":\"direct\"}');
        CREATE TABLE registeredUserScripts (id TEXT, extensionId TEXT, matches TEXT, excludeMatches TEXT, includeGlobs TEXT,
          excludeGlobs TEXT, js TEXT, allFrames BOOLEAN, runAt TEXT, world TEXT, worldId TEXT);
        INSERT INTO registeredUserScripts VALUES ('s2', 'ext', '[\"*://*/*\"]', NULL, NULL, NULL, '[{\"code\":\"1\"}]', 1,
          'document_start', 'MAIN', ''), ('s1', 'ext', '[]', NULL, NULL, NULL, '[]', 0, 'document_idle', 'USER_SCRIPT', 'w');
        CREATE TABLE userScriptWorldConfigs (extensionId TEXT, worldId TEXT, csp TEXT, messaging BOOLEAN);
        INSERT INTO userScriptWorldConfigs VALUES ('ext', '', NULL, 1);
    ";

    #[test]
    fn a_damaged_database_is_set_aside_once_and_a_failed_read_tried_again() {
        let dir = folder("damaged");
        let path = dir.join("lilo.db");
        let garbage: Vec<u8> = (0..8192u32)
            .map(|at| u8::try_from(at * 7919 % 251).unwrap())
            .collect();
        std::fs::write(&path, &garbage).unwrap();
        let core = Core::open(&dir, |_| {}).unwrap();
        let handle = |message: &[u8]| core.handle(message);
        assert!(call(handle, "legacy.moveIn", r#"{"spaces":[]}"#).starts_with(r#"{"error":"#));
        assert!(!path.exists());
        assert_eq!(
            std::fs::read(dir.join("lilo.db.unreadable")).unwrap(),
            garbage
        );
        assert_eq!(
            call(handle, "legacy.moveIn", r#"{"spaces":[]}"#),
            "",
            "never read again"
        );

        // A database SQLite cannot open, a folder here, is no damaged file: it stays for the next launch.
        std::fs::create_dir(&path).unwrap();
        assert!(call(handle, "legacy.moveIn", r#"{"spaces":[]}"#).starts_with(r#"{"error":"#));
        assert!(path.is_dir());
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_damaged_profile_leaves_the_apps_database_whole_and_does_not_open_as_empty() {
        let dir = folder("shares");
        let profile = dir
            .join("Profiles")
            .join("8B1C1D3E-0000-4000-8000-000000000002");
        std::fs::create_dir_all(&profile).unwrap();
        std::fs::write(profile.join("lilo.db"), [7; 4096]).unwrap();
        let db = Db::open(&dir.join("global.db"), true).unwrap();
        db.exec(
            "CREATE TABLE settings (key TEXT, value TEXT);
             INSERT INTO settings VALUES ('theme', 'dark');",
        )
        .unwrap();
        drop(db);

        let home = std::sync::Arc::new(AppCore::open(&dir).unwrap());
        home.move_in().unwrap();
        assert!(!dir.join("global.db").exists());
        home.settings
            .get("theme", |theme| assert_eq!(theme, Some("dark")));

        let id = parse_id("8B1C1D3E-0000-4000-8000-000000000002").unwrap();
        assert!(Core::open_profile(&home, id, |_| {}).is_err());
        assert!(profile.join("lilo.db.unreadable").exists());
        assert!(Core::open_profile(&home, id, |_| {}).is_ok());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_profile_database_moves_in_once_and_goes() {
        let dir = folder("profile");
        let path = dir.join("lilo.db");
        Db::open(&path, true).unwrap().exec(PROFILE).unwrap();
        let core = Core::open(&dir, |_| {}).unwrap();
        let handle = |message: &[u8]| core.handle(message);
        assert_eq!(call(handle, "legacy.moveIn", r#"{"spaces":[]}"#), "");
        assert!(!path.exists());
        let page = call(handle, "entry", r#"{"url":"https://a.example/"}"#);
        assert!(
            page.contains(r#""visitCount":2"#) && page.contains(r#""lastVisitTime":1749996800500"#),
            "{page}"
        );
        assert_eq!(
            core.permission("https://a.example", "external-scheme"),
            None
        );
        let download = call(handle, "downloads.get", r#"{"id":7}"#);
        assert!(
            download.contains("f.zip") && download.contains("AQID"),
            "{download}"
        );
        assert_eq!(
            call(handle, "extensionSettings.list", "{}"),
            r#"{"ext proxy":{"mode":"direct"}}"#
        );
        assert_eq!(
            call(handle, "userScripts.list", r#"{"owner":"ext"}"#),
            concat!(
                r#"{"ext scripts":[{"id":"s2","matches":["*://*/*"],"excludeMatches":null,"includeGlobs":null,"#,
                r#""excludeGlobs":null,"js":[{"code":"1"}],"allFrames":true,"runAt":"document_start","world":"MAIN","worldId":null},"#,
                r#"{"id":"s1","matches":[],"excludeMatches":null,"includeGlobs":null,"excludeGlobs":null,"js":[],"#,
                r#""allFrames":false,"runAt":"document_idle","world":"USER_SCRIPT","worldId":"w"}],"#,
                r#""ext worlds":[{"worldId":null,"csp":null,"messaging":true}]}"#
            )
        );

        // As after a failed removal: moving again adds nothing.
        Db::open(&path, true).unwrap().exec(PROFILE).unwrap();
        assert_eq!(call(handle, "legacy.moveIn", r#"{"spaces":[]}"#), "");
        let again = call(handle, "entry", r#"{"url":"https://a.example/"}"#);
        assert_eq!(again, page);
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_app_database_moves_in_with_each_profiles_selection() {
        let dir = folder("app");
        let profile = "8B1C1D3E-0000-4000-8000-000000000001";
        Db::open(&dir.join("global.db"), true)
            .unwrap()
            .exec(&format!(
                "CREATE TABLE grdb_migrations (identifier TEXT);
                 INSERT INTO grdb_migrations VALUES ('v1'), ('v2'), ('v3');
                 CREATE TABLE settings (key TEXT, value TEXT); INSERT INTO settings VALUES ('searchEngine', 'duckduckgo');
                 CREATE TABLE profiles (id TEXT, name TEXT, isDefault BOOLEAN, createdAt DATETIME, modifiedAt DATETIME, color TEXT);
                 INSERT INTO profiles VALUES ('{profile}', 'Work', 1, '2025-01-01 00:00:00.000', '2025-01-02 00:00:00.000', '#92a8ff');
                 CREATE TABLE appState (key TEXT, value TEXT); INSERT INTO appState VALUES ('lastActiveProfileId', '{profile}');
                 CREATE TABLE installed_extensions (id TEXT, profile_id TEXT, name TEXT, version TEXT, enabled INTEGER,
                   install_type TEXT, install_date DATETIME, path TEXT, site_access TEXT);
                 INSERT INTO installed_extensions VALUES ('ext', '{profile}', 'Ext', '1.0', 0, 'normal', '2025-01-01 00:00:00',
                   '/ext', '{{\"hosts\":[],\"allowsUserScripts\":true}}');
                 CREATE TABLE sitePermissions (id TEXT, origin TEXT, type TEXT, decision TEXT, updatedAt DATETIME);
                 INSERT INTO sitePermissions VALUES ('1', 'https://a.example', 'camera', 'deny', '2025-01-01 00:00:00.000');"
            ))
            .unwrap();
        std::fs::write(dir.join("disk-reserve"), b"").unwrap();
        let profile_dir = dir.join("Profiles").join(profile);
        std::fs::create_dir_all(&profile_dir).unwrap();
        Db::open(&profile_dir.join("lilo.db"), true)
            .unwrap()
            .exec(
                "CREATE TABLE appState (key TEXT, value TEXT);
                 INSERT INTO appState VALUES ('lastActiveSpaceId', 'S1'), ('other', 'x');",
            )
            .unwrap();

        let app = AppCore::open(&dir).unwrap();
        let handle = |message: &[u8]| app.handle(message);
        assert_eq!(call(handle, "legacy.moveIn", "{}"), "");
        assert!(!dir.join("global.db").exists() && !dir.join("disk-reserve").exists());
        assert_eq!(
            call(handle, "state.list", "{}"),
            format!(
                concat!(
                    r#"{{"{p} access ext":{{"allowsUserScripts":true}},"#,
                    r#""{p} extension ext":{{"name":"Ext","version":"1.0","path":"/ext","enabled":false,"installDate":1735689600000}},"#,
                    r#""{p} lastActiveSpaceId":"S1","app lastActiveProfileId":"{p}","#,
                    r##""profile {p}":{{"name":"Work","isDefault":true,"color":"#92a8ff","createdAt":1735689600000,"modifiedAt":1735776000000}}}}"##
                ),
                p = profile
            )
        );
        let settings = Settings::open(&dir, "settings").unwrap().0;
        assert_eq!(
            settings
                .get("searchEngine", |value| value.map(str::to_owned))
                .as_deref(),
            Some("duckduckgo")
        );

        // A profile from before its own site permissions takes the app's.
        let core = Core::open(&profile_dir, |_| {}).unwrap();
        assert_eq!(
            call(
                |message| core.handle(message),
                "legacy.moveIn",
                r#"{"spaces":[]}"#
            ),
            ""
        );
        assert_eq!(core.permission("https://a.example", "camera"), Some(false));
        drop((app, core, settings));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_archive_file_splits_by_profile_and_goes_when_empty() {
        let dir = folder("archive");
        let space = "11111111-1111-4111-8111-111111111111";
        let other = "22222222-2222-4222-8222-222222222222";
        let gone = "33333333-3333-4333-8333-333333333333";
        let mine_id = "44444444-4444-4444-8444-444444444444";
        let other_id = "55555555-5555-4555-8555-555555555555";
        let gone_id = "66666666-6666-4666-8666-666666666666";
        let archive_file = dir.join("ArchivedTabs.json");
        let core = Core::open(&dir, |_| {}).unwrap();
        let handle = |message: &[u8]| core.handle(message);
        assert!(
            !call(
                handle,
                "spaces.put",
                &format!(r#"{{"id":"{space}","name":"Work"}}"#)
            )
            .starts_with(r#"{"error":"#)
        );
        // Seconds since 2001-01-01T00:00:00Z -> 1_750_000_000_000 ms since Unix epoch.
        let archived_at = 1_750_000_000.0 - REFERENCE_DATE;
        let mine_entry = format!(
            r#"{{"id":"{mine_id}","spaceId":"{space}","url":"https://recent.example/","title":"Recent","archivedAt":{archived_at},"index":2}}"#
        );
        let initial = format!(
            r#"[{mine_entry},{{"id":"{other_id}","spaceId":"{other}","url":"https://other.example/","title":"Other","archivedAt":{archived_at}}},{{"id":"{gone_id}","spaceId":"{gone}","url":"https://gone.example/","title":"Gone","archivedAt":{archived_at}}}]"#
        );
        std::fs::write(&archive_file, &initial).unwrap();
        let payload = format!(
            r#"{{"spaces":[{{"id":"{space}","name":"Work"}}],"archiveFile":"{}","knownSpaces":["{space}","{other}"]}}"#,
            archive_file.display()
        );
        assert_eq!(call(handle, "legacy.moveIn", &payload), "");

        let archived = call(handle, "archive.list", &format!(r#"{{"space":"{space}"}}"#));
        assert!(
            archived.contains(mine_id)
                && archived.contains("https://recent.example/")
                && archived.contains("1750000000000")
                && archived.contains(r#""index":2"#),
            "{archived}"
        );
        // Only the other profile's entry stays in the file; unknown space is dropped.
        let remaining = std::fs::read_to_string(&archive_file).unwrap();
        assert!(
            remaining.contains(other_id)
                && !remaining.contains(mine_id)
                && !remaining.contains(gone_id),
            "{remaining}"
        );

        // Moving the same entry again adds nothing and deletes the file once no other space remains.
        std::fs::write(&archive_file, format!("[{mine_entry}]")).unwrap();
        assert_eq!(call(handle, "legacy.moveIn", &payload), "");
        assert_eq!(
            call(handle, "archive.list", &format!(r#"{{"space":"{space}"}}"#)),
            archived
        );
        assert!(!archive_file.exists());
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
