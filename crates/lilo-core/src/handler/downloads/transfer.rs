use super::{Download, Lists, Transfer, now};
use crate::{chrome, handler::Core, outside::outside};
use lilo_store::{downloads::Downloads, tabs::Id};
use std::{
    cell::Cell,
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::{MutexGuard, PoisonError},
    time::{Duration, Instant},
};
use stitch_embed::{
    STITCH_DOWNLOAD_DONE, STITCH_DOWNLOAD_FAILED, STITCH_DOWNLOAD_PAUSED, STITCH_EVENT_DOWNLOAD,
    STITCH_EVENT_DOWNLOAD_PROGRESS, StitchStatus,
};
use stitch_sdk::{
    Decision, DownloadRequest, HostEvent, ReplyHandle, json::Value, window::FileDialogOptions,
};

/// The source of rows whose resume data is what Stitch names their body with; the rows of earlier versions have their own.
const STITCH: &str = "stitch";
/// Why a download the user or an extension ended has no file, as Chrome names it.
const CANCELLED: &str = "USER_CANCELED";

/// What became of a download.
#[derive(Debug)]
pub enum Change<'a> {
    /// The transfer of this number has a row.
    Started(u64, &'a Download),
    /// The row as it was, then as it is.
    Updated(&'a Download, &'a Download),
    /// It completed or failed by itself.
    Ended(&'a Download),
    Erased(i64),
    /// The transfer of this number, which Lilo asked for, ended without a row.
    Refused(u64),
}

/// Who hears of the downloads of this thread's profiles, those of a private space with its id.
#[derive(Clone, Copy, Debug)]
pub struct Hooks {
    pub changed: fn(&Core, Option<Id>, Change<'_>),
    /// Whether the transfer of this number waits for [`Core::name_download`]. The row is the one it is to have.
    pub names: fn(&Core, Option<Id>, u64, &Download) -> bool,
}

thread_local! {
    static HOOKS: Cell<Hooks> = const {
        Cell::new(Hooks {
            changed: |_, _, _| (),
            names: |_, _, _, _| false,
        })
    };
}

pub fn on_downloads(hooks: Hooks) {
    HOOKS.set(hooks);
}

pub(super) fn changed(core: &Core, private: Option<Id>, change: Change<'_>) {
    (HOOKS.get().changed)(core, private, change);
}

/// What to do about a file that has the name already.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Conflict {
    #[default]
    Rename,
    Overwrite,
    Ask,
}

/// How an extension wants a file saved.
#[derive(Clone, Debug, Default)]
pub struct Wish {
    /// Its path in the downloads folder, the server's name when empty.
    pub name: String,
    pub conflict: Conflict,
    /// The user picks the place.
    pub ask: bool,
}

impl Wish {
    /// Whether its path stays inside the downloads folder and hides nothing.
    pub fn fits(&self) -> bool {
        self.name.is_empty() || self.name.split('/').all(|part| safe_name(part) == part)
    }
}

#[derive(Debug, Default)]
pub(in crate::handler) struct Asked {
    /// The row it starts over, zero for a new one.
    row: i64,
    wish: Wish,
}

/// The response of a download, which waits for a place.
#[derive(Debug)]
pub(in crate::handler) struct Waiting {
    private: Option<Id>,
    transfer: u64,
    reply: ReplyHandle,
    asked: Option<Asked>,
    /// Its destination is still empty.
    row: Download,
}

impl Transfer {
    pub(super) const fn new(row: i64) -> Self {
        Self {
            row,
            measured: None,
            speed: 0,
        }
    }

    /// Measures the speed at most every 0.3 s, and smooths it: a page shows it as text.
    fn measure(&mut self, received: i64, now: Instant) {
        if let Some((then, had)) = self.measured {
            let elapsed = now - then;
            if elapsed < Duration::from_millis(300) {
                return;
            }
            let elapsed = i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX);
            let speed = (received - had).max(0).saturating_mul(1000) / elapsed;
            self.speed = if self.speed == 0 {
                speed
            } else {
                (speed * 3 + self.speed * 7) / 10
            };
        }
        self.measured = Some((now, received));
    }
}

fn safe_name(name: &str) -> &str {
    let name = name.trim();
    if name.is_empty()
        || name.starts_with('.')
        || name.contains(['/', '\\', ':'])
        || name.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        "download"
    } else {
        name
    }
}

fn available(dir: &Path, name: &str) -> Option<PathBuf> {
    let path = Path::new(name);
    let stem = path.file_stem()?.to_str()?;
    let suffix = &name[stem.len()..];
    // Stitch creates exclusively. A concurrent writer can fail this save, never overwrite a file.
    (0..100)
        .map(|i| {
            if i == 0 {
                dir.join(name)
            } else {
                dir.join(format!("{stem} ({i}){suffix}"))
            }
        })
        .find(|path| matches!(path.try_exists(), Ok(false)))
}

pub(super) fn updated(row: &Download) -> Vec<u8> {
    let mut out = Vec::new();
    row.write_bridge(&mut out);
    out.pop();
    out.extend_from_slice(br#","event":"downloadUpdated"}"#);
    out
}

/// A transfer cancelled, its unfinished file with it.
fn interrupt(row: &mut Download) {
    "interrupted".clone_into(&mut row.state);
    row.error = Some(CANCELLED.into());
    row.ended = Some(now());
    row.missing = true;
}

impl Core {
    /// Where a tab's requests go: the window with it on screen, else one on its space; and that space when it is private.
    pub(crate) fn tab_window(&self, tab: Id) -> Option<(u64, Option<Id>)> {
        let displaying = chrome::displaying(tab);
        self.with_tabs(|tabs| {
            let space = tabs.node(tab)?.space;
            let private = tabs.space(space)?.props.private.then_some(space);
            let window = displaying.or_else(|| {
                let mut shown = tabs.shown();
                shown.find_map(|(window, shown)| (shown == space).then_some(window))
            });
            Some((window?, private))
        })
    }

    pub fn private_space(&self, window: u64) -> Option<Id> {
        self.with_tabs(|tabs| {
            let space = tabs.shown_space(window)?;
            tabs.space(space)?.props.private.then_some(space)
        })
    }

    pub(in crate::handler) fn lists(&self) -> MutexGuard<'_, Lists> {
        self.downloads
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Where `wish` puts a file the server calls `name`; none when the user gives up. What it takes the place of is gone.
    fn destination(&self, name: &str, wish: &Wish) -> Option<PathBuf> {
        let name = match &*wish.name {
            "" => safe_name(name),
            wished => wished,
        };
        let ask = |v: Option<&str>| v == Some("true");
        let asks = wish.ask || self.settings.get("askDownloadLocation", ask);
        let mut path = None;
        if let Some(dir) = self.chosen_folder().filter(|_| !asks) {
            let target = dir.join(name);
            let folder = target.parent()?;
            let last = target.file_name()?.to_str()?;
            std::fs::create_dir_all(folder).ok()?;
            if wish.conflict == Conflict::Rename {
                return available(folder, last);
            }
            let taken = target.exists() && wish.conflict == Conflict::Ask;
            path = Some(target).filter(|_| !taken);
        }
        let path = path.or_else(|| {
            let options = FileDialogOptions {
                default_name: name.rsplit('/').next().map(Into::into),
                ..FileDialogOptions::default()
            };
            outside().save_file(&options).ok()?
        })?;
        // Stitch writes new files alone.
        if path.is_file() {
            std::fs::remove_file(&path).ok()?;
        }
        Some(path)
    }

    fn start_download(&self, private: Option<Id>, e: &mut HostEvent) {
        let Some(reply) = e.reply.take() else { return };
        let validator = e.download_validator();
        let asked = self.lists().asked.remove(&(private, e.id));
        if !e.user_gesture && asked.is_none() {
            return;
        }
        let source = if e.url.starts_with("blob:") {
            "blob"
        } else {
            STITCH
        };
        let row = Download {
            id: 0,
            url: std::mem::take(&mut e.url),
            filename: std::mem::take(&mut e.name),
            destination: String::new(),
            received: 0,
            total: e.total,
            state: "inProgress".into(),
            error: None,
            resume: (source == STITCH && !validator.is_empty()).then_some(validator),
            started: now(),
            ended: None,
            mime: (!e.text.is_empty()).then(|| std::mem::take(&mut e.text)),
            missing: false,
            source: source.into(),
        };
        let waits = (HOOKS.get().names)(self, private, e.id, &row);
        let waiting = Waiting {
            private,
            transfer: e.id,
            reply,
            asked,
            row,
        };
        if waits {
            self.lists().waiting.push(waiting);
        } else {
            self.place_download(waiting);
        }
    }

    /// Saves the download that waits for its name, `wished` in place of what it was asked with, if it still waits.
    pub fn name_download(&self, private: Option<Id>, transfer: u64, wished: Option<Wish>) {
        let mut lists = self.lists();
        let mine = |known: &Waiting| (known.private, known.transfer) == (private, transfer);
        let at = lists.waiting.iter().position(mine);
        let waiting = at.map(|at| lists.waiting.swap_remove(at));
        drop(lists);
        let Some(mut waiting) = waiting else { return };
        if let Some(wish) = wished {
            let asked = waiting.asked.get_or_insert_default();
            let ask = asked.wish.ask;
            asked.wish = Wish { ask, ..wish };
        }
        self.place_download(waiting);
    }

    fn place_download(&self, waiting: Waiting) {
        let Waiting {
            private,
            transfer,
            reply,
            asked,
            mut row,
        } = waiting;
        let wanted = asked.is_some();
        let Asked { row: id, wish } = asked.unwrap_or_default();
        let path = self.destination(&row.filename, &wish);
        let place = path.as_ref().and_then(|path| {
            let place = (path.to_str()?, path.file_name()?.to_str()?);
            (reply.answer(Decision::Allow, place.0, "") == StitchStatus::Ok).then_some(place)
        });
        let Some((destination, filename)) = place else {
            if wanted {
                changed(self, private, Change::Refused(transfer));
            }
            return;
        };
        row.id = id;
        row.filename = filename.into();
        row.destination = destination.into();
        let id = self.add_download(private, row, Some(transfer));
        if let Some(row) = self.download(private, id) {
            changed(self, private, Change::Started(transfer, &row));
        }
    }

    /// Puts `row` in the list, in place of the one with its id if there is one, and shows it: its id.
    fn add_download(&self, private: Option<Id>, row: Download, transfer: Option<u64>) -> i64 {
        let mut lists = self.lists();
        let list = lists.of(private);
        // The path was free: a row that had its file there has lost it.
        let earlier = list.newest().into_iter();
        let earlier = earlier.filter(|r| !r.missing && r.destination == row.destination);
        let lost: Vec<_> = earlier.map(|r| r.id).collect();
        let id = if list.get(row.id).is_some() {
            let id = row.id;
            list.update(row);
            id
        } else {
            list.insert(row)
        };
        if let Some(transfer) = transfer {
            let transfer = (private, transfer);
            lists.active.insert(transfer, Transfer::new(id));
        }
        let message = lists.of(private).get(id).map(updated);
        drop(lists);
        for id in lost {
            self.lose_file(private, id);
        }
        if let Some(message) = message {
            self.tell(private, &message);
        }
        id
    }

    fn progress(&self, private: Option<Id>, e: &HostEvent) -> Option<Vec<u8>> {
        let mut lists = self.lists();
        if e.download_state == STITCH_DOWNLOAD_FAILED
            && lists.asked.remove(&(private, e.id)).is_some()
        {
            drop(lists);
            changed(self, private, Change::Refused(e.id));
            return None;
        }
        let received = i64::try_from(e.received).unwrap_or(i64::MAX);
        let transfer = lists.active.get_mut(&(private, e.id))?;
        let id = transfer.row;
        let state = match e.download_state {
            STITCH_DOWNLOAD_DONE => "complete",
            STITCH_DOWNLOAD_FAILED => "interrupted",
            STITCH_DOWNLOAD_PAUSED => "paused",
            _ => "inProgress",
        };
        if state == "inProgress" {
            transfer.measure(received, Instant::now());
        } else {
            *transfer = Transfer::new(id);
        }
        let speed = transfer.speed;
        let ended = matches!(state, "complete" | "interrupted");
        if ended {
            lists.active.remove(&(private, e.id));
        }
        let list = lists.of(private);
        let row = list.get(id)?;
        if row.state == state && row.received == received && row.total == e.total {
            return None;
        }
        // Only the count of bytes changes most of the time, which nobody but the interface hears.
        let before = (row.state != state || row.total != e.total).then(|| row.clone());
        list.edit(id, |r| {
            r.received = received;
            r.total = e.total;
            state.clone_into(&mut r.state);
            if ended {
                r.ended = Some(now());
                r.error = (e.error_code != 0).then(|| e.error_code.to_string());
                // Stitch removes the file of a download that failed, unless it had been taken up again.
                r.missing = state != "complete" && !Path::new(&r.destination).is_file();
            }
            if state == "complete" {
                r.resume = None;
            }
        });
        let row = list.get(id)?.clone();
        drop(lists);
        if let Some(before) = &before {
            changed(self, private, Change::Updated(before, &row));
        }
        if ended {
            changed(self, private, Change::Ended(&row));
        }
        let mut message = updated(&row);
        if speed > 0 {
            message.pop();
            let _ = write!(message, r#","speedBytesPerSec":{speed}"#);
            if row.total > 0 {
                // The last second counts as one.
                let left = (row.total - received + speed - 1) / speed;
                let _ = write!(message, r#","eta":{left}"#);
            }
            message.push(b'}');
        }
        Some(message)
    }

    pub(crate) fn view_downloads(&self, tab: Id, events: &mut Vec<HostEvent>) {
        if events.iter().any(|e| e.kind == STITCH_EVENT_DOWNLOAD)
            && let Some(private) = self.with_tabs(|tabs| {
                let space = tabs.node(tab)?.space;
                Some(tabs.space(space)?.props.private.then_some(space))
            })
        {
            self.download_events(private, events);
        }
    }

    pub fn pick_folder() -> stitch_sdk::Result<Option<PathBuf>> {
        Ok(outside()
            .open_file(&FileDialogOptions {
                can_choose_directories: true,
                can_choose_files: false,
                ..FileDialogOptions::default()
            })?
            .into_iter()
            .next())
    }

    pub fn choose_downloads_folder(&self) -> stitch_sdk::Result<()> {
        if let Some(path) = Self::pick_folder()?
            && let Some(folder) = path.to_str()
        {
            self.settings.set("downloadsFolder", Some(folder));
            let mut out = Vec::new();
            crate::handler::ui::run(&self.settings, "getSettings", &Value::Null, &mut out);
            chrome::broadcast(&out);
        }
        Ok(())
    }

    pub fn download_events(&self, private: Option<Id>, events: &mut Vec<HostEvent>) {
        events.retain_mut(|e| {
            let message = match e.kind {
                STITCH_EVENT_DOWNLOAD => {
                    self.start_download(private, e);
                    None
                }
                STITCH_EVENT_DOWNLOAD_PROGRESS => self.progress(private, e),
                _ => return true,
            };
            // The chrome lists one space at a time and takes a snapshot when that changes.
            if let Some(message) = message {
                self.tell(private, &message);
            }
            false
        });
    }

    /// How many downloads quitting would stop.
    pub fn running_downloads(&self) -> usize {
        let lists = self.lists();
        let all = lists.private.values().chain([&lists.profile]);
        let rows = all.flat_map(Downloads::newest);
        let running = rows.filter(|row| row.state == "inProgress").count();
        drop(lists);
        running
    }

    /// Runs before the Stitch profile goes, which leaves the unfinished files behind. With `keep`, those the server
    /// can give the rest of wait there, paused.
    pub fn stop_downloads(&self, private: Option<Id>, keep: bool) {
        let Some(profile) = self.profile(private) else {
            return;
        };
        let mut lists = self.lists();
        let transfers: Vec<_> = lists.active.extract_if(|key, _| key.0 == private).collect();
        let list = lists.of(private);
        for ((_, transfer), Transfer { row: id, .. }) in transfers {
            if keep && list.get(id).is_some_and(|row| row.resume.is_some()) {
                list.edit(id, |row| "paused".clone_into(&mut row.state));
            } else if profile.cancel_download(transfer).is_ok() {
                list.edit(id, interrupt);
            }
        }
        drop(lists);
    }

    /// Saves what is at `url` for the user, who asked Lilo and not the page.
    pub fn save_url(&self, private: Option<Id>, url: &str) -> io::Result<()> {
        let request = DownloadRequest {
            url,
            ..DownloadRequest::default()
        };
        self.save(private, &request, Wish::default()).map(|_| ())
    }

    /// Saves the answer of `request`: the number of the transfer, which `Change::Started` or `Refused` tells of.
    pub fn save(
        &self,
        private: Option<Id>,
        request: &DownloadRequest<'_>,
        wish: Wish,
    ) -> io::Result<u64> {
        if !wish.fits() {
            return Err(io::Error::other("Invalid filename"));
        }
        let profile = self.profile(private);
        let profile = profile.ok_or(io::ErrorKind::NotFound)?;
        let transfer = profile.download(request).map_err(io::Error::other)?;
        let asked = Asked { row: 0, wish };
        self.lists().asked.insert((private, transfer), asked);
        Ok(transfer)
    }

    /// Saves `bytes`, which `url` holds itself, as a download that is over: the id of its row, none when the user
    /// gives up.
    pub fn save_bytes(
        &self,
        private: Option<Id>,
        (url, mime, bytes): (&str, &str, &[u8]),
        wish: &Wish,
    ) -> io::Result<Option<i64>> {
        if !wish.fits() {
            return Err(io::Error::other("Invalid filename"));
        }
        let Some(path) = self.destination("download", wish) else {
            return Ok(None);
        };
        std::fs::write(&path, bytes)?;
        let size = i64::try_from(bytes.len()).unwrap_or(i64::MAX);
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let row = Download {
            id: 0,
            url: url.into(),
            filename: name.into_owned(),
            destination: path.to_string_lossy().into_owned(),
            received: size,
            total: size,
            state: "complete".into(),
            error: None,
            resume: None,
            started: now(),
            ended: Some(now()),
            mime: (!mime.is_empty()).then(|| mime.into()),
            missing: false,
            source: "blob".into(),
        };
        Ok(Some(self.add_download(private, row, None)))
    }

    /// Takes a paused or interrupted download up on the same row: from where it stopped, or from its start when the
    /// server cannot give the rest. A blob's bytes came from its page, which its address is not.
    pub fn resume_download(&self, private: Option<Id>, id: i64) -> io::Result<()> {
        let mut lists = self.lists();
        let row = lists.of(private).get(id).cloned();
        let Some((row, profile)) = row.zip(self.profile(private)) else {
            return Ok(());
        };
        let mine = |(key, row): (&(Option<Id>, u64), i64)| {
            (key.0 == private && row == id).then_some(key.1)
        };
        if let Some(transfer) = lists
            .active
            .iter()
            .map(|(key, t)| (key, t.row))
            .find_map(mine)
        {
            return profile.resume_download(transfer).map_err(io::Error::other);
        }
        if !matches!(row.state.as_str(), "paused" | "interrupted")
            || row.source == "blob"
            || lists
                .asked
                .iter()
                .map(|(key, asked)| (key, asked.row))
                .find_map(mine)
                .is_some()
        {
            return Ok(());
        }
        let path = Path::new(&row.destination);
        let validator = row.resume.as_deref();
        let validator = validator.filter(|_| row.source == STITCH && !row.missing);
        let Some(validator) = validator.filter(|_| path.is_file()) else {
            let request = DownloadRequest {
                url: &row.url,
                ..DownloadRequest::default()
            };
            let transfer = profile.download(&request).map_err(io::Error::other)?;
            let wish = Wish::default();
            let asked = Asked { row: id, wish };
            lists.asked.insert((private, transfer), asked);
            drop(lists);
            // The answer comes on this thread later, when its name is free again for the new file.
            return self.remove_download_file(private, id);
        };
        let transfer = profile
            .continue_download(&row.url, path, validator)
            .map_err(io::Error::other)?;
        lists.active.insert((private, transfer), Transfer::new(id));
        let list = lists.of(private);
        list.edit(id, |row| {
            "inProgress".clone_into(&mut row.state);
            (row.ended, row.error) = (None, None);
        });
        let now = list.get(id).cloned();
        drop(lists);
        if let Some(now) = now {
            self.tell(private, &updated(&now));
            changed(self, private, Change::Updated(&row, &now));
        }
        Ok(())
    }

    pub fn download_command(
        &self,
        private: Option<Id>,
        action: &str,
        payload: &Value<'_>,
    ) -> Option<Vec<u8>> {
        let mut lists = self.lists();
        if action == "requestDownloadsSnapshot" {
            let mut out = br#"{"event":"downloadsSnapshot","items":["#.to_vec();
            for (i, row) in lists.of(private).newest().into_iter().enumerate() {
                if i != 0 {
                    out.push(b',');
                }
                row.write_bridge(&mut out);
            }
            drop(lists);
            out.extend_from_slice(b"]}");
            return Some(out);
        }
        let id = payload.get("id")?.as_i64()?;
        lists.of(private).get(id)?;
        if let Some(&key) = lists
            .active
            .iter()
            .find_map(|(key, transfer)| (key.0 == private && transfer.row == id).then_some(key))
        {
            let profile = self.profile(private)?;
            if action == "pauseDownload" {
                // Its progress tells the row.
                let _ = profile.pause_download(key.1);
                return None;
            }
            if action != "cancelDownload" || profile.cancel_download(key.1).is_err() {
                return None;
            }
            lists.active.remove(&key)?;
            return self.end_download(lists, private, id, interrupt);
        }
        // Paused by an earlier run: what is on disk stays the row's.
        if action == "cancelDownload" && lists.of(private).get(id)?.state == "paused" {
            return self.end_download(lists, private, id, |row| {
                "interrupted".clone_into(&mut row.state);
                row.error = Some(CANCELLED.into());
                row.ended = Some(now());
            });
        }
        if action != "eraseDownload" {
            return None;
        }
        lists.of(private).remove(id);
        drop(lists);
        changed(self, private, Change::Erased(id));
        Some(format!(r#"{{"event":"downloadErased","id":{id}}}"#).into_bytes())
    }
    fn end_download(
        &self,
        mut lists: MutexGuard<'_, Lists>,
        private: Option<Id>,
        id: i64,
        end: impl FnOnce(&mut Download),
    ) -> Option<Vec<u8>> {
        let list = lists.of(private);
        let before = list.get(id)?.clone();
        list.edit(id, end);
        let row = list.get(id)?.clone();
        drop(lists);
        changed(self, private, Change::Updated(&before, &row));
        Some(updated(&row))
    }
}

#[test]
fn remote_names_cannot_select_a_path_or_hide_an_extension() {
    for name in [
        "..",
        ".secret",
        "a/b",
        "a\\b",
        "C:x",
        "a\0b",
        "a\u{202e}txt",
    ] {
        assert_eq!(safe_name(name), "download");
    }
    assert_eq!(safe_name(" résumé.txt "), "résumé.txt");
    let fits = |name: &str| {
        let wish = Wish {
            name: name.into(),
            ..Wish::default()
        };
        wish.fits()
    };
    assert!(fits("") && fits("a.txt") && fits("a/b/c.txt"));
    for name in ["/a", "a//b", "../a", "a/.b", "a/"] {
        assert!(!fits(name), "{name}");
    }
}

#[test]
fn a_speed_is_smoothed_over_measures_a_third_of_a_second_apart() {
    let start = Instant::now();
    let mut transfer = Transfer::new(1);
    let mut at = |ms, received| {
        transfer.measure(received, start + Duration::from_millis(ms));
        transfer.speed
    };
    assert_eq!(at(0, 500), 0);
    assert_eq!(at(100, 900), 0);
    assert_eq!(at(500, 1000), 1000);
    assert_eq!(at(700, 9000), 1000);
    assert_eq!(at(1500, 3000), 1300);
    assert_eq!(at(2000, 0), 910, "one that starts over is not negative");
}
