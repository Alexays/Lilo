mod batch;
mod downloads;
mod find;
mod folder;
pub(crate) mod panes;
mod permissions;
mod private;
mod profiles;
mod saved;
mod transfer;
mod typed;
mod visits;
mod windows;
use super::{Browser, Path, Result, WindowApp, fs};
use crate::support::fixture::{copy_root, profile};
use std::process::Command;

pub(super) fn restore(b: &Browser, app: &WindowApp) -> Result<()> {
    if std::env::var("LILO_TEST_CASE")? == "windows" {
        return windows::reopened(b, app);
    }
    super::loaded(b, app, &std::env::var("LILO_TEST_DESTINATION")?, "Loaded");
    let case = std::env::var("LILO_TEST_CASE")?;
    match case.as_str() {
        "consistent" => return super::navigation::check(b, app),
        "split" => return panes::check(b, app),
        "folder" => return folder::check(b),
        _ => assert_eq!(b.view().unwrap().state()?.history_count(), 1),
    }
    if case == "old-history" {
        find::check(b, app)?;
        crate::support::tools::check_events(b, app)?;
        crate::support::events::check(b, app)?;
        return downloads::check(b, app);
    }
    private::check(b, app)?;
    profiles::check(b, app)?;
    permissions::check(b, app)?;
    typed::check(b)?;
    saved::check(b, app)?;
    batch::check(b, app)?;
    transfer::check(b, app)?;
    windows::check(b, app)
}

// The original process stays alive. Only the files on disk survive in each copy.
pub(super) fn check(dir: &Path, path: &Path, old_log: &[u8], old_state: &[u8]) -> Result<()> {
    let log = fs::read(dir.join("tabs.log"))?;
    let history = fs::read(dir.join(path))?;
    assert_ne!(old_state, history);
    for (name, log, history, expected) in [
        ("old-history", log.as_slice(), old_state, "/entry"),
        ("old-log", old_log, history.as_slice(), "/destination"),
        ("folder", log.as_slice(), history.as_slice(), "/entry"),
        ("consistent", &log, &history, "/entry"),
    ] {
        let snapshot = profile(&dir.join(name));
        fs::create_dir_all(snapshot.join(path.parent().unwrap()))?;
        copy_root(dir, &snapshot)?;
        downloads::prepare(&snapshot)?;
        fs::write(snapshot.join("tabs.log"), log)?;
        fs::write(snapshot.join(path), history)?;
        match name {
            "old-log" => typed::seed(&snapshot)?,
            "folder" => folder::prepare(&snapshot, path)?,
            _ => (),
        }
        let child = Command::new(std::env::current_exe()?)
            .env("LILO_TEST_CHECKPOINT", snapshot)
            .env("LILO_TEST_DESTINATION", expected)
            .env("LILO_TEST_CASE", name)
            .status()?;
        assert!(child.success(), "{name} did not restore");
    }
    visits::check(dir)
}
