use super::{Browser, Result, Value, WAIT, WindowApp, json};
use lilo_store::tabs::{Field, Tabs};
use std::path::Path;

pub fn check_history(b: &Browser<'_>, app: &WindowApp) -> Result<()> {
    let source = b.active().unwrap();
    let view = b.view().unwrap();
    let state = view.state()?;
    assert!(state.url().ends_with("/final"), "redirect was lost");
    assert!(state.history_index() > 0, "back history was lost");
    let open = |forward, foreground| {
        b.command(
            "openHistoryInNewTab",
            &json::parse(&format!(
                r#"{{"forward":{forward},"foreground":{foreground}}}"#
            ))
            .unwrap(),
        )
    };
    let loaded = |suffix: &str| {
        app.run_until(WAIT, || {
            b.view().is_some_and(|v| {
                v.state()
                    .is_ok_and(|s| s.url().ends_with(suffix) && !s.loading())
            })
        })
    };
    open(true, true)?;
    assert_eq!(b.active(), Some(source), "past the end of history");
    for (forward, destination) in [(false, "/"), (true, "/final")] {
        let index = view.state()?.history_index();
        open(forward, true)?;
        assert_ne!(
            b.active(),
            Some(source),
            "history command did not open a tab"
        );
        assert_ne!(b.view(), Some(view));
        assert!(loaded(destination));
        assert_eq!(view.state()?.history_index(), index);
        b.command("closeTab", &Value::Null)?;
        assert_eq!(b.active(), Some(source));
        assert_eq!(b.view(), Some(view));
        if !forward {
            b.command("goBack", &Value::Null)?;
            assert!(loaded("/"));
        }
    }
    open(true, false)?;
    assert_eq!(b.view(), Some(view));
    assert!(view.state()?.url().ends_with('/'));
    b.command("goForward", &Value::Null)?;
    assert!(loaded("/final"));
    Ok(())
}

pub fn check_background(dir: &Path) -> Result<()> {
    let tabs = Tabs::open(dir, 0)?;
    let mut count = 0;
    for (space, _) in tabs.spaces() {
        tabs.walk(space, |_, node, _| {
            if node.open_tab()
                && node
                    .tab()
                    .and_then(|tab| tab.get(Field::Url))
                    .is_some_and(|url| url.ends_with("/final"))
            {
                count += 1;
            }
        });
    }
    assert_eq!(count, 2, "expected the source and one background copy");
    Ok(())
}
