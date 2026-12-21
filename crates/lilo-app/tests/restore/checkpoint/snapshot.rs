mod downloads;
mod find;
mod permissions;
use super::{Browser, Path, Result, WindowApp, fs};
use std::process::Command;

pub(super) fn restore(b: &Browser<'_>, app: &WindowApp) -> Result<()> {
    let expected = std::env::var("LILO_TEST_DESTINATION")?;
    super::loaded(b, app, &expected, "Loaded");
    if std::env::var_os("LILO_TEST_MIXED").is_none() {
        return super::navigation::check(b, app);
    }
    assert_eq!(b.view().unwrap().state()?.history_count(), 1);
    if expected == "/entry" {
        find::check(b, app)?;
        downloads::check(b, app)
    } else {
        permissions::check(b, app)
    }
}

// The original process stays alive. Only the files on disk survive in each copy.
pub(super) fn check(
    dir: &Path,
    path: &Path,
    previous_log: &[u8],
    previous_history: &[u8],
) -> Result<()> {
    let log = fs::read(dir.join("tabs.log"))?;
    let history = fs::read(dir.join(path))?;
    assert_ne!(previous_history, history);
    for (name, log, history, expected) in [
        ("old-history", log.as_slice(), previous_history, "/entry"),
        ("old-log", previous_log, history.as_slice(), "/destination"),
        ("consistent", &log, &history, "/entry"),
    ] {
        let snapshot = dir.join(name);
        fs::create_dir_all(snapshot.join(path.parent().unwrap()))?;
        fs::copy(dir.join("settings.log"), snapshot.join("settings.log"))?;
        downloads::prepare(&snapshot)?;
        fs::write(snapshot.join("tabs.log"), log)?;
        fs::write(snapshot.join(path), history)?;
        let mut child = Command::new(std::env::current_exe()?);
        child
            .env("LILO_TEST_CHECKPOINT", snapshot)
            .env("LILO_TEST_DESTINATION", expected);
        if name != "consistent" {
            child.env("LILO_TEST_MIXED", "1");
        }
        assert!(child.status()?.success(), "{name} did not restore");
    }
    Ok(())
}
