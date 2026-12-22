//! A Little window from its menu to a tab, and the rules that send the links of other apps.
use super::{
    Browser, Result, WAIT, WindowApp,
    around::{Around, Heard, on, run, set, text, wait},
    loaded,
    menus::filled,
};
use stitch_sdk::{Context, json::Value};

/// Little windows are numbered from here, up from the last one open.
const LITTLE: u64 = 1 << 32;

/// The id in a command that shows a space.
fn space_of(command: &str) -> String {
    let id = command.split('"').find(|part| part.len() == 36);
    id.unwrap().to_owned()
}

pub fn exercise(b: &Browser, app: &WindowApp, url: &str, around: &Around) -> Result<()> {
    let first = b.active().unwrap();
    let shown = || filled(b, "spaces").into_iter().find(|item| item.2).unwrap();
    let home = space_of(&shown().1);
    run(b, "createSpace", r#"{"name":"Links","icon":"star"}"#)?;
    let links = space_of(&shown().1);
    b.command("switchToRecentTab", &crate::payload("id", first))?;
    let post = |action: &str, payload: &str| {
        b.post_little(&format!(r#"{{"action":"{action}","payload":{payload}}}"#));
    };
    let closed = || wait(app, "the Little window stays", || b.littles().is_empty());
    let little = |path: &str| {
        let shows = || {
            let state = b
                .littles()
                .pop()
                .flatten()
                .and_then(|view| view.state().ok());
            state.is_some_and(|s| !s.loading() && s.title() == "Loaded" && s.url().ends_with(path))
        };
        assert!(app.run_until(WAIT, shows), "no Little window on {path}");
    };

    let context = Context::new()?;
    b.choose("newLittleWindow");
    let heard = Heard::new(app, &context, LITTLE)?;
    post("littleReady", "null");
    let start = heard.hears("littleState", |event| text(event, "mode") == "start");
    assert_eq!(text(start.get("space").unwrap(), "id"), home);
    let others = start.get("otherSpaces").and_then(Value::as_array).unwrap();
    assert!(others.iter().any(|space| text(space, "id") == links));
    post("littleCopyLink", "null");
    assert!(around.did("copy").is_empty(), "the start card has no link");

    let address = format!("{url}little-page");
    post("navigate", &format!(r#"{{"url":"{address}"}}"#));
    heard.hears("littleState", |event| {
        text(event, "mode") == "page" && text(event, "url") == address && !on(event, "loading")
    });
    little("/little-page");
    around.did("");
    post("littleCopyLink", "null");
    assert_eq!(around.did("copy"), [&*address]);
    post("startWindowDrag", "null");
    assert_eq!(around.did("drag").len(), 1);

    drop(heard);

    // Its page moves, live, to the space chosen beside "Open in".
    let page = b.littles().pop().flatten();
    post("littleOpenInSpace", &format!(r#"{{"spaceId":"{links}"}}"#));
    assert_eq!(b.view(), page);
    assert_eq!(space_of(&shown().1), links);
    closed();
    b.command("closeTab", &Value::Null)?;

    // Closed, the page is the last tab to reopen.
    b.command("switchToRecentTab", &crate::payload("id", first))?;
    set(b, "externalLinkDefault", "little");
    b.open_link(&format!("{url}kept"))?;
    little("/kept");
    post("littleClose", "null");
    closed();
    let last = filled(b, "recentlyClosed").remove(0);
    assert!(last.0.contains("/kept") || last.0 == "Loaded", "{last:?}");
    b.choose("restoreClosedTab");
    loaded(b, app, "/kept", "Loaded");
    b.command("closeTab", &Value::Null)?;

    // The first rule that takes the address wins over the default.
    let rules = format!(
        r#"[{{"match":"url","pattern":"/team/","destination":"{links}"}},{{"match":"host","pattern":"127.0.0.1","destination":"little"}}]"#
    );
    set(b, "externalLinkRules", &rules);
    set(b, "externalLinkDefault", "");
    b.open_link(&format!("{url}team/plan"))?;
    assert_eq!(space_of(&shown().1), links);
    loaded(b, app, "/team/plan", "Loaded");
    assert!(b.littles().is_empty());
    b.open_link(&format!("{url}call"))?;
    little("/call");
    assert_eq!(
        space_of(&shown().1),
        links,
        "a Little window keeps the space"
    );
    post("littleClose", "null");
    closed();
    set(b, "externalLinkRules", "");

    // It belongs to the space on screen.
    b.choose("newLittleWindow");
    let heard = Heard::new(app, &context, LITTLE)?;
    post("littleReady", "null");
    let start = heard.hears("littleState", |event| text(event, "mode") == "start");
    assert_eq!(text(start.get("space").unwrap(), "id"), links);
    post("littleClose", "null");
    closed();
    drop(heard);
    b.command("switchToRecentTab", &crate::payload("id", first))?;
    run(b, "deleteSpace", &format!(r#"{{"id":"{links}"}}"#))?;
    run(b, "requestBrowserStateSync", "{}")
}
