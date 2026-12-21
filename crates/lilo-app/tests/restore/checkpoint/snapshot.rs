use super::{Browser, Path, Result, Value, WindowApp, fs, loaded};
use std::process::Command;

pub(super) fn restore(b: &Browser<'_>, app: &WindowApp) -> Result<()> {
    let expected = std::env::var("LILO_TEST_DESTINATION")?;
    let view = b.view().unwrap();
    assert!(app.run_until(crate::WAIT, || {
        view.state()
            .is_ok_and(|s| !s.loading() && s.title() == "Loaded")
    }));
    let state = view.state()?;
    assert!(
        state.url().ends_with(&expected),
        "expected {expected}, got {}",
        state.url()
    );
    if std::env::var_os("LILO_TEST_MIXED").is_some() {
        assert_eq!(state.history_count(), 1, "stale stack attached");
    } else {
        b.command("goForward", &Value::Null)?;
        loaded(b, app, "/destination", "Loaded");
        b.command("goBack", &Value::Null)?;
        loaded(b, app, "/entry", "Loaded");
    }
    Ok(())
}

// The original process stays alive. Only the files on disk survive in each copy.
pub(super) fn check(
    dir: &Path,
    path: &Path,
    previous_log: &[u8],
    previous_history: &[u8],
) -> Result<()> {
    let current_log = fs::read(dir.join("tabs.log"))?;
    let current_history = fs::read(dir.join(path))?;
    assert_ne!(previous_history, current_history);
    for (name, log, history, expected) in [
        (
            "old-history",
            current_log.as_slice(),
            previous_history,
            "/entry",
        ),
        (
            "old-log",
            previous_log,
            current_history.as_slice(),
            "/destination",
        ),
        ("consistent", &current_log, &current_history, "/entry"),
    ] {
        let snapshot = dir.join(name);
        fs::create_dir_all(snapshot.join(path.parent().unwrap()))?;
        fs::copy(dir.join("settings.log"), snapshot.join("settings.log"))?;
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
