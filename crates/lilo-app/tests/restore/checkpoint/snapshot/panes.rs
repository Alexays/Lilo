mod divider;
mod gesture;
mod removal;
use super::{Browser, Path, Result, WindowApp, fs};
use crate::{WAIT, support};
use lilo_core::{
    handler::tabs::{format_id, parse_id},
    page,
};
use lilo_store::tabs::Id;
use std::{env, process::Command};

pub(crate) fn restart(b: &Browser<'_>, dir: &Path, left: Id, right: Id) -> Result<()> {
    gesture::drag(b, dir, left, right)?;
    let snapshot = support::fixture::profile(&dir.join("split"));
    fs::create_dir_all(&snapshot)?;
    support::fixture::copy_root(dir, &snapshot)?;
    fs::copy(dir.join("tabs.log"), snapshot.join("tabs.log"))?;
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
        support::click_and_type(b, app, view, x)?;
        assert_eq!(b.active(), Some(id));
        assert_eq!(b.view(), Some(view));
    }

    removal::check(b, app, left, right, first, second)
}
