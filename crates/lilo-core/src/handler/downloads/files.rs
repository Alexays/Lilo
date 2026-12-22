//! The files the rows name: a row whose file is found gone says so from then on.
use super::{
    Change, Download,
    transfer::{changed, updated},
};
use crate::handler::Core;
use lilo_store::tabs::Id;
use std::{fs, io, path::PathBuf};

impl Core {
    pub fn download(&self, private: Option<Id>, id: i64) -> Option<Download> {
        self.lists().of(private).get(id).cloned()
    }

    /// Every row, newest first.
    pub fn downloads(&self, private: Option<Id>) -> Vec<Download> {
        self.lists()
            .of(private)
            .newest()
            .into_iter()
            .cloned()
            .collect()
    }

    /// The file of a finished download, if it is still there.
    pub fn downloaded_file(&self, private: Option<Id>, id: i64) -> Option<PathBuf> {
        let row = self.download(private, id)?;
        if row.state != "complete" || row.missing {
            return None;
        }
        let path = PathBuf::from(row.destination);
        if matches!(path.try_exists(), Ok(false)) {
            self.lose_file(private, id);
            return None;
        }
        Some(path)
    }

    /// Deletes the file of a download that is not running, what an earlier run left of one included.
    pub fn remove_download_file(&self, private: Option<Id>, id: i64) -> io::Result<()> {
        let row = self.download(private, id);
        let busy = self
            .lists()
            .active
            .iter()
            .any(|(key, transfer)| key.0 == private && transfer.row == id);
        let Some(row) = row.filter(|row| !busy && row.state != "inProgress" && !row.missing) else {
            return Ok(());
        };
        if let Err(error) = fs::remove_file(&row.destination)
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(error);
        }
        self.lose_file(private, id);
        Ok(())
    }

    pub(super) fn lose_file(&self, private: Option<Id>, id: i64) {
        let mut lists = self.lists();
        let list = lists.of(private);
        let before = list.get(id).cloned();
        list.mark_missing(id);
        let rows = before.zip(list.get(id).cloned());
        drop(lists);
        if let Some((before, row)) = rows {
            self.tell(private, &updated(&row));
            changed(self, private, Change::Updated(&before, &row));
        }
    }

    pub(super) fn chosen_folder(&self) -> Option<PathBuf> {
        let dir = self
            .settings
            .get("downloadsFolder", |v| v.map(PathBuf::from));
        dir.filter(|dir| dir.is_absolute() && dir.is_dir())
    }

    /// The folder chosen in the settings, else the last download's: without one, each save asks where.
    pub fn downloads_folder(&self, private: Option<Id>) -> Option<PathBuf> {
        self.chosen_folder().or_else(|| {
            let mut lists = self.lists();
            let last = PathBuf::from(&lists.of(private).newest().first()?.destination);
            drop(lists);
            let dir = last.parent()?;
            dir.is_dir().then(|| dir.to_owned())
        })
    }
}

#[test]
fn a_row_follows_its_file() {
    let dir = std::env::temp_dir().join(format!("lilo-download-files-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("saved")).unwrap();
    let core = Core::open(&dir, |_| {}).unwrap();
    let add = |name: &str, state: &str, started: u32| {
        let path = dir.join("saved").join(name);
        fs::write(&path, b"bytes").unwrap();
        let row = format!(
            r#"{{"url":"https://example.com/","destinationPath":"{}","state":"{state}","startedAt":{started}}}"#,
            path.display()
        );
        let row = Download::parse(&stitch_sdk::json::parse(&row).unwrap()).unwrap();
        (core.lists().of(None).insert(row), path)
    };
    let missing = |id| core.download(None, id).unwrap().missing;
    assert_eq!(core.downloads_folder(None), None);

    let (opened, path) = add("opened", "complete", 1);
    assert_eq!(core.downloads_folder(None), Some(dir.join("saved")));
    assert_eq!(core.downloaded_file(None, opened), Some(path.clone()));
    assert!(!missing(opened));
    fs::remove_file(path).unwrap();
    assert_eq!(core.downloaded_file(None, opened), None);
    assert!(missing(opened));

    for state in ["complete", "interrupted"] {
        let (id, path) = add(state, state, 2);
        core.remove_download_file(None, id).unwrap();
        assert!(missing(id) && !path.exists());
        // Another file at that path is not the row's.
        fs::write(&path, b"other").unwrap();
        core.remove_download_file(None, id).unwrap();
        assert!(path.exists());
    }
    let (busy, path) = add("busy", "inProgress", 3);
    core.remove_download_file(None, busy).unwrap();
    assert!(path.exists() && !missing(busy));
    assert_eq!(core.downloaded_file(None, busy), None);

    let (paused, _) = add("paused", "paused", 4);
    let payload = format!(r#"{{"id":{paused}}}"#);
    let payload = stitch_sdk::json::parse(&payload).unwrap();
    let cancelled = core.download_command(None, "cancelDownload", &payload);
    let cancelled = String::from_utf8(cancelled.unwrap()).unwrap();
    assert!(
        cancelled.contains(r#""state":"interrupted""#),
        "{cancelled}"
    );
    assert!(!missing(paused));

    // `retryDownload` and `resumeDownload` leave a finished download alone, and keep what is on disk when nothing can start.
    let (whole, kept) = add("whole", "complete", 5);
    core.resume_download(None, whole).unwrap();
    assert!(core.resume_download(None, paused).is_err());
    assert!(kept.exists() && !missing(whole) && !missing(paused));

    core.settings.set("downloadsFolder", dir.to_str());
    assert_eq!(core.downloads_folder(None), Some(dir.clone()));
    drop(core);
    fs::remove_dir_all(dir).unwrap();
}
