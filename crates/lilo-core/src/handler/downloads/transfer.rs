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
use stitch_sdk::{Decision, HostEvent, json::Value, window::FileDialogOptions};

/// The source of rows whose resume data is what Stitch names their body with; the rows of earlier versions have their own.
const STITCH: &str = "stitch";

thread_local! {
    static ENDED: Cell<fn(&Core, &Download)> = const { Cell::new(|_, _| ()) };
}

/// Hands `told` each download of this thread's profiles that completes or fails by itself, a private space's left out.
pub fn on_download_end(told: fn(&Core, &Download)) {
    ENDED.set(told);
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

    fn destination(&self, name: &str) -> Option<PathBuf> {
        let name = safe_name(name);
        if !self
            .settings
            .get("askDownloadLocation", |v| v == Some("true"))
            && let Some(dir) = self.chosen_folder()
        {
            return available(&dir, name);
        }
        outside()
            .save_file(&FileDialogOptions {
                default_name: Some(name.into()),
                ..FileDialogOptions::default()
            })
            .ok()?
    }

    fn start_download(&self, private: Option<Id>, e: &mut HostEvent) -> Option<Vec<u8>> {
        let reply = e.reply.take()?;
        let validator = e.download_validator();
        let asked = self.lists().asked.remove(&(private, e.id));
        if !e.user_gesture && asked.is_none() {
            return None;
        }
        let path = self.destination(&e.name)?;
        let destination = path.to_str()?;
        let filename = path.file_name()?.to_str()?;
        if reply.answer(Decision::Allow, destination, "") != StitchStatus::Ok {
            return None;
        }
        let source = if e.url.starts_with("blob:") {
            "blob"
        } else {
            STITCH
        };
        let row = Download {
            id: asked.unwrap_or_default(),
            url: std::mem::take(&mut e.url),
            filename: filename.into(),
            destination: destination.into(),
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
        lists.active.insert((private, e.id), Transfer::new(id));
        let message = updated(lists.of(private).get(id)?);
        drop(lists);
        for id in lost {
            self.lose_file(private, id);
        }
        Some(message)
    }

    fn progress(&self, private: Option<Id>, e: &HostEvent) -> Option<Vec<u8>> {
        let mut lists = self.lists();
        if e.download_state == STITCH_DOWNLOAD_FAILED {
            lists.asked.remove(&(private, e.id));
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
        if ended && private.is_none() {
            ENDED.get()(self, &row);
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
                STITCH_EVENT_DOWNLOAD => self.start_download(private, e),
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
        if let Some(profile) = self.profile(private) {
            let transfer = profile.download(url).map_err(io::Error::other)?;
            self.lists().asked.insert((private, transfer), 0);
        }
        Ok(())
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
                .map(|(key, &row)| (key, row))
                .find_map(mine)
                .is_some()
        {
            return Ok(());
        }
        let path = Path::new(&row.destination);
        let validator = row.resume.as_deref();
        let validator = validator.filter(|_| row.source == STITCH && !row.missing);
        let Some(validator) = validator.filter(|_| path.is_file()) else {
            let transfer = profile.download(&row.url).map_err(io::Error::other)?;
            lists.asked.insert((private, transfer), id);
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
        let message = list.get(id).map(updated);
        drop(lists);
        if let Some(message) = message {
            self.tell(private, &message);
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
            let list = lists.of(private);
            list.edit(id, interrupt);
            return Some(updated(list.get(id)?));
        }
        let list = lists.of(private);
        // Paused by an earlier run: what is on disk stays the row's.
        if action == "cancelDownload" && list.get(id)?.state == "paused" {
            list.edit(id, |row| {
                "interrupted".clone_into(&mut row.state);
                row.ended = Some(now());
            });
            return Some(updated(list.get(id)?));
        }
        if action != "eraseDownload" {
            return None;
        }
        list.remove(id);
        drop(lists);
        Some(format!(r#"{{"event":"downloadErased","id":{id}}}"#).into_bytes())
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
