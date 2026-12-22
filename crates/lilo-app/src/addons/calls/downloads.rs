//! `chrome.downloads`, on the download list of the extension's session.
use super::{
    Answer, App, Caller, NULL, Value, Who, answer_reply, extensions, failed, number, object, string,
};
use crate::{downloads, terminal::session::percent_decoded};
use lilo_core::{
    agents::log::timestamp,
    handler::{Change, Conflict, Core, Hooks, Wish, on_downloads},
    outside::outside,
};
use lilo_store::{
    downloads::Download,
    import::{base64, unbase64},
    tabs::Id,
};
use std::{
    cell::{Cell, RefCell},
    fmt::Write as _,
    time::{Duration, SystemTime},
};
use stitch_sdk::{
    DownloadRequest, ProfileHandle,
    window::{Shell, WindowApp},
};

/// Chrome's most results of a search.
const FOUND: usize = 1000;
/// How long extensions have to name a file, in seconds.
const NAMING: u64 = 10;
const NAMES: &str = "downloads.onDeterminingFilename";
const ENDED: [&str; 2] = ["complete", "interrupted"];

/// What an extension answered for a file's name.
enum Said {
    Nothing,
    Kept,
    Wished(Wish),
}

/// A file its extensions are naming.
struct Naming {
    request: i32,
    raw: u64,
    transfer: u64,
    /// Those that have not answered, and what the others wished, the last installed extension last.
    asked: Vec<(Who, Said)>,
}

#[derive(Default)]
pub struct State {
    /// The calls that wait for their transfer to have a row, by session and transfer.
    calls: RefCell<Vec<((u64, u64), u64)>>,
    naming: RefCell<Vec<Naming>>,
    last: Cell<i32>,
    /// The extensions that hide the downloads' button.
    quiet: RefCell<Vec<Who>>,
}

pub fn listen() {
    on_downloads(Hooks {
        changed: |core, private, change| {
            if let (Change::Ended(row), None) = (&change, private) {
                downloads::tell(core, row);
            }
            if let Some((app, raw)) = super::app().zip(raw(core, private)) {
                app.download_changed(raw, private.is_some(), &change);
            }
        },
        names: |core, private, transfer, row| {
            super::app()
                .zip(raw(core, private))
                .is_some_and(|(app, raw)| app.name_file(raw, private.is_some(), transfer, row))
        },
    });
}

fn raw(core: &Core, private: Option<Id>) -> Option<u64> {
    core.profile(private).map(ProfileHandle::raw)
}

fn time(seconds: f64) -> Value<'static> {
    let since = Duration::try_from_secs_f64(seconds).unwrap_or_default();
    string(&timestamp(SystemTime::UNIX_EPOCH + since))
}

/// Chrome's `DownloadItem`.
fn item(row: &Download, private: bool) -> Value<'static> {
    let state = match &*row.state {
        "inProgress" | "paused" => "in_progress",
        state => state,
    };
    let paused = row.state == "paused";
    #[expect(clippy::cast_precision_loss, reason = "a JavaScript number")]
    let count = |bytes: i64| Value::Number(bytes as f64);
    let mut item = vec![
        ("id", count(row.id)),
        ("url", string(&row.url)),
        ("finalUrl", string(&row.url)),
        ("referrer", string("")),
        ("filename", string(&row.destination)),
        ("incognito", Value::Bool(private)),
        ("danger", string("safe")),
        ("mime", string(row.mime.as_deref().unwrap_or_default())),
        ("startTime", time(row.started)),
        ("state", string(state)),
        ("paused", Value::Bool(paused)),
        ("canResume", Value::Bool(resumable(row))),
        ("bytesReceived", count(row.received)),
        ("totalBytes", count(row.total)),
        ("fileSize", count(row.total)),
        ("exists", Value::Bool(!row.missing)),
    ];
    item.extend(row.ended.map(|ended| ("endTime", time(ended))));
    item.extend(row.error.as_ref().map(|error| {
        // The engine numbers its errors: Chrome's word for them all is the general one.
        let named = error.contains(|c: char| c.is_ascii_uppercase());
        (
            "error",
            string(if named { error } else { "NETWORK_FAILED" }),
        )
    }));
    object(item)
}

fn resumable(row: &Download) -> bool {
    row.state == "paused" || row.state == "interrupted" && row.source != "blob"
}

/// Chrome's `DownloadDelta`: what differs between two items of one download, but its bytes.
fn delta(before: &Value<'_>, now: &Value<'static>) -> Option<Value<'static>> {
    let mut changes = Vec::new();
    for (key, value) in now.as_object()? {
        let old = before.get(key);
        if key != "bytesReceived" && old != Some(value) {
            let mut change = vec![("current", value.clone())];
            change.extend(old.map(|old| ("previous", old.clone().into_owned())));
            changes.push((key.clone(), object(change)));
        }
    }
    for (key, old) in before.as_object()? {
        if now.get(key).is_none() {
            let change = object(vec![("previous", old.clone().into_owned())]);
            changes.push((key.clone().into_owned().into(), change));
        }
    }
    if changes.is_empty() {
        return None;
    }
    changes.insert(0, ("id".into(), now.get("id")?.clone()));
    Some(Value::Object(changes))
}

/// A moment a query names, in milliseconds or as a date, as items have theirs.
fn moment(value: &Value<'_>) -> String {
    let text = value.as_str().unwrap_or_default();
    match text.parse() {
        Ok(ms) => timestamp(SystemTime::UNIX_EPOCH + Duration::from_millis(ms)),
        Err(_) => text.to_owned(),
    }
}

/// Whether an item is one a `DownloadQuery` asks for.
fn matches(item: &Value<'_>, query: &Value<'_>) -> bool {
    let text = |key| item.get(key).and_then(Value::as_str).unwrap_or_default();
    let holds = |term: &str| {
        let term = term.to_lowercase();
        ["url", "filename"]
            .iter()
            .any(|key| text(key).to_lowercase().contains(&term))
    };
    let size = || {
        item.get("totalBytes")
            .and_then(Value::as_f64)
            .unwrap_or(-1.)
    };
    let asks = query.as_object().unwrap_or_default().iter();
    asks.filter(|(_, wanted)| *wanted != Value::Null)
        .all(|(key, wanted)| match &**key {
            "query" => {
                let terms = wanted
                    .as_array()
                    .unwrap_or_else(|| std::slice::from_ref(wanted))
                    .iter();
                terms
                    .filter_map(Value::as_str)
                    .all(|term| match term.strip_prefix('-') {
                        Some("") => true,
                        Some(term) => !holds(term),
                        None => holds(term),
                    })
            }
            "startedBefore" => text("startTime") < &*moment(wanted),
            "startedAfter" => text("startTime") > &*moment(wanted),
            "endedBefore" => !text("endTime").is_empty() && text("endTime") < &*moment(wanted),
            "endedAfter" => text("endTime") > &*moment(wanted),
            "totalBytesGreater" => wanted.as_f64().is_some_and(|least| size() > least),
            "totalBytesLess" => wanted.as_f64().is_some_and(|most| size() < most),
            "limit" | "orderBy" | "filenameRegex" | "urlRegex" => true,
            key => match (item.get(key), wanted) {
                (Some(Value::Number(has)), wanted) => wanted.as_f64() == Some(*has),
                (Some(has), wanted) => has == wanted,
                (None, _) => false,
            },
        })
}

/// The items a query asks for, in its order, the newest first without one.
fn search(rows: &[Download], private: bool, query: &Value<'_>) -> Vec<Value<'static>> {
    let items = rows.iter().map(|row| item(row, private));
    let mut found: Vec<_> = items.filter(|item| matches(item, query)).collect();
    let orders = query.get("orderBy").and_then(Value::as_array);
    for order in orders
        .unwrap_or_default()
        .iter()
        .rev()
        .filter_map(Value::as_str)
    {
        let (key, down) = order
            .strip_prefix('-')
            .map_or((order, false), |key| (key, true));
        found.sort_by(|a, b| {
            let order = match (a.get(key), b.get(key)) {
                (Some(Value::Number(a)), Some(Value::Number(b))) => a.total_cmp(b),
                (Some(Value::String(a)), Some(Value::String(b))) => a.cmp(b),
                (a, b) => a.is_some().cmp(&b.is_some()),
            };
            if down { order.reverse() } else { order }
        });
    }
    let limit = query.get("limit").and_then(Value::as_i64);
    found.truncate(match limit.and_then(|limit| usize::try_from(limit).ok()) {
        Some(0) => usize::MAX,
        limit => limit.unwrap_or(FOUND),
    });
    found
}

fn conflict(action: Option<&str>) -> Result<Conflict, String> {
    match action.unwrap_or("uniquify") {
        "uniquify" => Ok(Conflict::Rename),
        "overwrite" => Ok(Conflict::Overwrite),
        "prompt" => Ok(Conflict::Ask),
        _ => Err("Invalid conflictAction".into()),
    }
}

/// The lines of the headers a call asks for.
fn headers(asked: Option<&Value<'_>>) -> Result<String, String> {
    let mut lines = String::new();
    for header in asked.and_then(Value::as_array).unwrap_or_default() {
        let text = |key| header.get(key).and_then(Value::as_str).unwrap_or_default();
        let (name, value) = (text("name"), text("value"));
        if name.is_empty()
            || name.contains(|c: char| c == ':' || c.is_whitespace() || c.is_control())
        {
            return Err("Invalid request header name".into());
        }
        if value.contains(['\r', '\n', '\0']) {
            return Err("Invalid request header value".into());
        }
        let _ = write!(lines, "{name}: {value}\r\n");
    }
    Ok(lines)
}

impl Caller<'_> {
    pub(super) fn downloads(&self, method: &str, args: &[Value<'_>], reply: u64) -> Answer {
        let core = &self.profile.core;
        let first = args.first().unwrap_or(&Value::Null);
        let null = Ok(Some(NULL.into()));
        let found = || search(&core.downloads(self.private), self.private.is_some(), first);
        match method {
            "downloads.download" => return self.save(first, reply),
            "downloads.search" => return Ok(Some(Value::Array(found()).to_string())),
            "downloads.erase" => {
                let ids: Vec<_> = found()
                    .iter()
                    .filter_map(|item| item.get("id").cloned())
                    .collect();
                for id in &ids {
                    self.command("eraseDownload", id.clone());
                }
                return Ok(Some(Value::Array(ids).to_string()));
            }
            "downloads.showDefaultFolder" => {
                let folder = core.downloads_folder(self.private);
                let folder = folder.ok_or("There is no downloads folder")?;
                outside().open_path(&folder).map_err(failed)?;
                return null;
            }
            "downloads.setUiOptions" | "downloads.setShelfEnabled" => {
                let shown = first.get("enabled").unwrap_or(first) != &Value::Bool(false);
                return self.show_downloads(shown);
            }
            "downloads.suggestFilename" => {
                self.app.suggest_name(&self.who(), first, args.get(1))?;
                return null;
            }
            _ => {}
        }
        // The others name one download, which is in the list.
        let id = first.as_i64();
        let row = id.and_then(|id| core.download(self.private, id));
        let row = row.ok_or("Invalid downloadId")?;
        let (id, over) = (row.id, ENDED.contains(&&*row.state));
        let file = || -> Result<_, String> {
            if row.state != "complete" {
                return Err("Download must be complete".into());
            }
            let file = core.downloaded_file(self.private, id);
            file.ok_or_else(|| "Download file already deleted".into())
        };
        match method {
            "downloads.pause" | "downloads.acceptDanger" if over => {
                return Err("Download must be in progress".into());
            }
            "downloads.pause" => self.command("pauseDownload", first.clone().into_owned()),
            "downloads.resume" if !resumable(&row) => {
                return Err("DownloadItem.canResume must be true".into());
            }
            "downloads.resume" => core.resume_download(self.private, id).map_err(failed)?,
            "downloads.cancel" if over => {}
            "downloads.cancel" => self.command("cancelDownload", first.clone().into_owned()),
            "downloads.open" | "downloads.show" => {
                file()?;
                let action = if method == "downloads.open" {
                    "openDownload"
                } else {
                    "showDownloadInFinder"
                };
                let window = self.window().ok_or("No window is open")?;
                let payload = object(vec![("id", first.clone().into_owned())]);
                window.download_files(action, &payload).map_err(failed)?;
            }
            "downloads.removeFile" => {
                file()?;
                core.remove_download_file(self.private, id)
                    .map_err(failed)?;
            }
            // Lilo finds no download dangerous, so none waits to be accepted.
            "downloads.acceptDanger" => return Err("Download must be dangerous".into()),
            "downloads.getFileIcon" => {
                let size = args.get(1).and_then(|options| number(options.get("size")));
                let size = u16::try_from(size.unwrap_or(32)).unwrap_or(32);
                let icon = Shell::app_icon(&row.destination, size).ok_or("Icon not found")?;
                let mut url = b"data:image/png;base64,".to_vec();
                base64(&mut url, &icon);
                return Ok(Some(string(&String::from_utf8_lossy(&url)).to_string()));
            }
            _ => return Err(format!("{method} is not available")),
        }
        null
    }

    /// Has the list do what its interface asks, and shows it.
    pub(super) fn command(&self, action: &str, id: Value<'static>) {
        let core = &self.profile.core;
        let payload = object(vec![("id", id)]);
        if let Some(event) = core.download_command(self.private, action, &payload) {
            core.tell(self.private, &event);
        }
    }

    fn save(&self, options: &Value<'_>, reply: u64) -> Answer {
        let core = &self.profile.core;
        let text = |key| options.get(key).and_then(Value::as_str);
        let url = text("url").ok_or("Invalid URL")?;
        let wish = Wish {
            name: text("filename").unwrap_or_default().to_owned(),
            conflict: conflict(text("conflictAction"))?,
            ask: options.get("saveAs") == Some(&Value::Bool(true)),
        };
        if let Some(data) = url.strip_prefix("data:") {
            let (kind, data) = data.split_once(',').ok_or("Invalid URL")?;
            let bytes = match kind.strip_suffix(";base64") {
                Some(_) => unbase64(data).ok_or("Invalid URL")?,
                None => percent_decoded(data),
            };
            let mime = kind.split(';').next().unwrap_or_default();
            let kept = format!("data:{mime},");
            let saved = core.save_bytes(self.private, (&kept, mime, &bytes), &wish);
            let id = saved.map_err(failed)?.ok_or("Download canceled")?;
            return Ok(Some(id.to_string()));
        }
        if !crate::page::web_url(url) {
            return Err("blob: and file: addresses cannot be downloaded".into());
        }
        let method = text("method").unwrap_or("GET");
        if !["GET", "POST"].contains(&method) {
            return Err("Invalid method".into());
        }
        let headers = headers(options.get("headers"))?;
        let request = DownloadRequest {
            url,
            method,
            headers: &headers,
            body: text("body")
                .filter(|_| method == "POST")
                .unwrap_or_default(),
        };
        let transfer = core.save(self.private, &request, wish).map_err(failed)?;
        let calls = &self.app.addons.held.downloads.calls;
        calls.borrow_mut().push(((self.raw, transfer), reply));
        Ok(None)
    }

    fn show_downloads(&self, shown: bool) -> Answer {
        let mut quiet = self.app.addons.held.downloads.quiet.borrow_mut();
        let who = self.who();
        quiet.retain(|known| *known != who);
        if shown && quiet.iter().any(|(raw, _)| *raw == self.raw) {
            return Err("Another extension has disabled the download UI".into());
        }
        quiet.extend((!shown).then_some(who));
        drop(quiet);
        self.app.publish_addons(self.profile);
        Ok(Some(NULL.into()))
    }
}

impl App {
    /// Whether no extension of the session hides the downloads' button.
    pub(in crate::addons) fn shows_downloads(&self, raw: u64) -> bool {
        let quiet = self.addons.held.downloads.quiet.borrow();
        quiet.iter().all(|(known, _)| *known != raw)
    }

    fn download_changed(&self, raw: u64, private: bool, change: &Change<'_>) {
        let (event, args) = match change {
            Change::Started(transfer, row) => {
                self.answer_download(raw, *transfer, Ok(row.id));
                ("downloads.onCreated", item(row, private))
            }
            Change::Refused(transfer) => {
                return self.answer_download(raw, *transfer, Err("Download canceled"));
            }
            Change::Updated(before, row) => {
                if self.listeners("downloads.onChanged").is_empty() {
                    return;
                }
                match delta(&item(before, private), &item(row, private)) {
                    Some(delta) => ("downloads.onChanged", delta),
                    None => return,
                }
            }
            Change::Erased(id) => {
                let id = i32::try_from(*id).unwrap_or(i32::MAX);
                ("downloads.onErased", Value::Int(id))
            }
            Change::Ended(_) => return,
        };
        self.tell_session(raw, event, &Value::Array(vec![args]).to_string());
    }

    fn answer_download(&self, raw: u64, transfer: u64, row: Result<i64, &str>) {
        let mut calls = self.addons.held.downloads.calls.borrow_mut();
        let at = calls.iter().position(|(call, _)| *call == (raw, transfer));
        let reply = at.map(|at| calls.swap_remove(at).1);
        drop(calls);
        if let Some(reply) = reply {
            let text = row.map_or_else(str::to_owned, |id| id.to_string());
            answer_reply(reply, row.is_ok(), &text);
        }
    }

    /// Asks the extensions that listen for the name of a file about to be saved: whether any does.
    fn name_file(&self, raw: u64, private: bool, transfer: u64, row: &Download) -> bool {
        let mut asked: Vec<_> = self.listeners(NAMES);
        asked.retain(|who| who.0 == raw);
        if asked.is_empty() {
            return false;
        }
        if let Some((profile, _)) = self.profiles.named(raw) {
            let catalog = profile.addons.borrow();
            asked.sort_by_key(|who| catalog.items.iter().position(|addon| addon.id == who.1));
        }
        let held = &self.addons.held.downloads;
        let request = held.last.get() + 1;
        held.last.set(request);
        let mut details = item(row, private);
        super::super::put(&mut details, "id", None);
        super::super::put(&mut details, "filename", Some(string(&row.filename)));
        let args = Value::Array(vec![details, Value::Int(request)]).to_string();
        held.naming.borrow_mut().push(Naming {
            request,
            raw,
            transfer,
            asked: asked
                .iter()
                .map(|who| (who.clone(), Said::Nothing))
                .collect(),
        });
        for who in &asked {
            extensions::send_event(raw, &who.1, NAMES, &args);
        }
        let _ = WindowApp::after(Duration::from_secs(NAMING), move || {
            if let Some(app) = super::app() {
                app.end_naming(request);
            }
        });
        true
    }

    /// An extension's answer about request `first`; only its first one counts.
    fn suggest_name(
        &self,
        who: &Who,
        first: &Value<'_>,
        wished: Option<&Value<'_>>,
    ) -> Result<(), String> {
        let request = number(Some(first)).unwrap_or_default();
        let text = |key| wished.and_then(|wished| wished.get(key)?.as_str());
        let conflict = conflict(text("conflictAction"));
        let name = text("filename").filter(|name| !name.is_empty());
        let wish = name
            .zip(conflict.clone().ok())
            .map(|(name, conflict)| Wish {
                name: name.to_owned(),
                conflict,
                ask: false,
            });
        let mut naming = self.addons.held.downloads.naming.borrow_mut();
        let Some(known) = naming.iter_mut().find(|known| known.request == request) else {
            return Ok(());
        };
        let own = known.asked.iter_mut().find(|(known, _)| known == who);
        if let Some((_, answer @ Said::Nothing)) = own {
            *answer = wish.filter(Wish::fits).map_or(Said::Kept, Said::Wished);
        }
        let over = !known
            .asked
            .iter()
            .any(|(_, answer)| matches!(answer, Said::Nothing));
        drop(naming);
        if over {
            self.end_naming(request);
        }
        conflict.map(|_| ())
    }

    /// Saves a file under the name the last installed extension that has one wished, or its own.
    fn end_naming(&self, request: i32) {
        let mut naming = self.addons.held.downloads.naming.borrow_mut();
        let at = naming.iter().position(|known| known.request == request);
        let Some(named) = at.map(|at| naming.swap_remove(at)) else {
            return;
        };
        drop(naming);
        let wish = named
            .asked
            .into_iter()
            .rev()
            .find_map(|(_, answer)| match answer {
                Said::Wished(wish) => Some(wish),
                _ => None,
            });
        if let Some((profile, private)) = self.profiles.named(named.raw) {
            profile.core.name_download(private, named.transfer, wish);
        }
    }

    pub(super) fn release_downloads(&self, runs: impl Fn(&Who) -> bool) {
        let held = &self.addons.held.downloads;
        held.quiet.borrow_mut().retain(&runs);
        let mut naming = held.naming.borrow_mut();
        for known in naming.iter_mut() {
            known.asked.retain(|(who, _)| runs(who));
        }
        let over = naming.iter().filter(|known| {
            let mut asked = known.asked.iter();
            !asked.any(|(_, answer)| matches!(answer, Said::Nothing))
        });
        let over: Vec<_> = over.map(|known| known.request).collect();
        drop(naming);
        for request in over {
            self.end_naming(request);
        }
    }
}
