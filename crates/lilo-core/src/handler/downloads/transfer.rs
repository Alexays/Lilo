use super::{Download, Lists, now};
use crate::{chrome, handler::Core};
use std::{
    path::{Path, PathBuf},
    sync::{MutexGuard, PoisonError, atomic::Ordering},
};
use stitch_embed::{
    STITCH_DOWNLOAD_DONE, STITCH_DOWNLOAD_FAILED, STITCH_EVENT_DOWNLOAD,
    STITCH_EVENT_DOWNLOAD_PROGRESS, StitchProfile, StitchStatus, stitch_profile_cancel_download,
};
use stitch_sdk::{
    Decision, HostEvent,
    json::Value,
    window::{Dialog, FileDialogOptions},
};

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

fn updated(row: &Download) -> Vec<u8> {
    let mut out = Vec::new();
    row.write_bridge(&mut out);
    out.pop();
    out.extend_from_slice(br#","event":"downloadUpdated"}"#);
    out
}

impl Core {
    pub(crate) fn regular_window(&self, tab: lilo_store::tabs::Id) -> Option<u64> {
        self.with_tabs(|tabs| {
            let space = tabs.node(tab)?.space;
            if tabs.space(space)?.props.private {
                return None;
            }
            tabs.shown()
                .find_map(|(window, shown)| (shown == space).then_some(window))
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
            && let Some(dir) = self
                .settings
                .get("downloadsFolder", |v| v.map(PathBuf::from))
            && dir.is_absolute()
            && dir.is_dir()
        {
            return available(&dir, name);
        }
        Dialog::save_file(&FileDialogOptions {
            default_name: Some(name.into()),
            ..FileDialogOptions::default()
        })
        .ok()?
    }

    fn start_download(&self, e: &mut HostEvent) -> Option<Vec<u8>> {
        let reply = e.reply.take()?;
        if !e.user_gesture {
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
            "url"
        };
        let row = Download {
            id: 0,
            url: std::mem::take(&mut e.url),
            filename: filename.into(),
            destination: destination.into(),
            received: 0,
            total: e.total,
            state: "inProgress".into(),
            error: None,
            resume: None,
            started: now(),
            ended: None,
            mime: (!e.text.is_empty()).then(|| std::mem::take(&mut e.text)),
            missing: false,
            source: source.into(),
        };
        let mut lists = self.lists();
        let id = lists.profile.insert(row);
        lists.active.insert(e.id, id);
        let message = updated(lists.profile.get(id)?);
        drop(lists);
        Some(message)
    }

    fn progress(&self, e: &HostEvent) -> Option<Vec<u8>> {
        let mut lists = self.lists();
        let id = *lists.active.get(&e.id)?;
        let terminal = match e.download_state {
            STITCH_DOWNLOAD_DONE => Some("complete"),
            STITCH_DOWNLOAD_FAILED => Some("interrupted"),
            _ => None,
        };
        if terminal.is_some() {
            lists.active.remove(&e.id);
        }
        let row = lists.profile.get(id)?;
        let received = i64::try_from(e.received).unwrap_or(i64::MAX);
        if terminal.is_none() && row.received == received && row.total == e.total {
            return None;
        }
        lists.profile.edit(id, |r| {
            r.received = received;
            r.total = e.total;
            if let Some(state) = terminal {
                state.clone_into(&mut r.state);
                r.ended = Some(now());
                r.error = (e.error_code != 0).then(|| e.error_code.to_string());
            }
        });
        let message = updated(lists.profile.get(id)?);
        drop(lists);
        Some(message)
    }

    pub(crate) fn view_downloads(&self, tab: lilo_store::tabs::Id, events: &mut Vec<HostEvent>) {
        if events.iter().any(|e| e.kind == STITCH_EVENT_DOWNLOAD)
            && let Some(window) = self.regular_window(tab)
        {
            self.download_events(window, events);
        }
    }

    pub fn pick_folder() -> stitch_sdk::Result<Option<PathBuf>> {
        Ok(Dialog::open_file(&FileDialogOptions {
            can_choose_directories: true,
            can_choose_files: false,
            ..FileDialogOptions::default()
        })?
        .into_iter()
        .next())
    }

    pub fn choose_downloads_folder(&self, window: u64) -> stitch_sdk::Result<()> {
        if let Some(path) = Self::pick_folder()?
            && let Some(folder) = path.to_str()
        {
            self.settings.set("downloadsFolder", Some(folder));
            let mut out = Vec::new();
            crate::handler::ui::run(&self.settings, "getSettings", &Value::Null, &mut out);
            chrome::send(window, &out);
        }
        Ok(())
    }

    pub fn download_events(&self, window: u64, events: &mut Vec<HostEvent>) {
        events.retain_mut(|e| {
            let message = match e.kind {
                STITCH_EVENT_DOWNLOAD => self.start_download(e),
                STITCH_EVENT_DOWNLOAD_PROGRESS => self.progress(e),
                _ => return true,
            };
            if let Some(message) = message {
                chrome::send(window, &message);
            }
            false
        });
    }

    pub fn download_command(&self, action: &str, payload: &Value<'_>) -> Option<Vec<u8>> {
        let mut lists = self.lists();
        if action == "requestDownloadsSnapshot" {
            let mut out = br#"{"event":"downloadsSnapshot","items":["#.to_vec();
            for (i, row) in lists.profile.newest().into_iter().enumerate() {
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
        lists.profile.get(id)?;
        if let Some(&key) = lists
            .active
            .iter()
            .find_map(|(key, &v)| (v == id).then_some(key))
        {
            if action != "cancelDownload" {
                return None;
            }
            drop(lists);
            let profile = StitchProfile {
                raw: self.stitch_profile.load(Ordering::Acquire),
            };
            if stitch_profile_cancel_download(profile, key) != StitchStatus::Ok {
                return None;
            }
            lists = self.lists();
            lists.active.remove(&key)?;
            lists.profile.edit(id, |row| {
                "interrupted".clone_into(&mut row.state);
                row.ended = Some(now());
            });
            return Some(updated(lists.profile.get(id)?));
        }
        if action != "eraseDownload" {
            return None;
        }
        lists.profile.remove(id);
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
