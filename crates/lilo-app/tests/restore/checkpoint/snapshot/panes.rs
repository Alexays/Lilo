mod divider;
mod gesture;
use super::{Browser, Path, Result, WindowApp, fs};
use crate::{
    WAIT, payload,
    support::{self, click_and_type, frame},
};
use lilo_core::{
    handler::tabs::{format_id, parse_id},
    page,
};
use lilo_store::tabs::Id;
use std::{env, process::Command};

pub(crate) fn restart(b: &Browser<'_>, dir: &Path, left: Id, right: Id) -> Result<()> {
    gesture::drag(b, dir, left, right)?;
    let snapshot = dir.join("split");
    fs::create_dir(&snapshot)?;
    for file in ["settings.log", "tabs.log"] {
        fs::copy(dir.join(file), snapshot.join(file))?;
    }
    support::visibility::address::submit(b)?;
    let child = Command::new(env::current_exe()?)
        .env("LILO_TEST_CHECKPOINT", snapshot)
        .env("LILO_TEST_DESTINATION", "/pane")
        .env("LILO_TEST_CASE", "split")
        .env("LILO_TEST_LEFT", format_id(left))
        .env("LILO_TEST_RIGHT", format_id(right))
        .status()?;
    assert!(child.success(), "split did not restore");
    Ok(())
}

pub(super) fn check(b: &Browser<'_>, app: &WindowApp) -> Result<()> {
    let left = parse_id(&env::var("LILO_TEST_LEFT")?).unwrap();
    let right = parse_id(&env::var("LILO_TEST_RIGHT")?).unwrap();
    assert_eq!(b.active(), Some(right));
    let first = page::view(left).expect("missing sibling after relaunch");
    let second = b.view().unwrap();
    assert!(app.run_until(WAIT, || {
        first
            .state()
            .is_ok_and(|s| s.title() == "Loaded" && s.url().ends_with("/left"))
    }));
    divider::reset(b, app, left, right)?;
    for (x, id, view) in [(0.42, left, first), (0.85, right, second)] {
        click_and_type(b, app, view, x)?;
        assert_eq!(b.active(), Some(id));
        assert_eq!(b.view(), Some(view));
    }

    b.command("bookmarkTab", &payload("id", right))?;
    let start = frame(second);
    assert!(
        app.run_until(WAIT, || frame(second) > start + 10),
        "bookmarking the selected pane left it bound to a removed slot"
    );
    let frozen = frame(first);
    let at = click_and_type(b, app, second, 0.42)?;
    assert!(app.run_until(WAIT, || frame(second) > at + 10));
    assert_eq!(frame(first), frozen, "hidden pane kept animating");
    assert_eq!(b.active(), Some(right));
    assert_eq!(b.view(), Some(second));
    Ok(())
}
