use super::{Browser, Result, WindowApp};
use crate::restore::probe;
use crate::support::{fixture, loaded, visibility::address};
use std::time::Duration;
use stitch_sdk::{
    Navigate,
    json::{self, Value},
};

pub fn check(b: &Browser<'_>, app: &WindowApp) -> Result<()> {
    let view = b.view().unwrap();
    let url = fixture::serve(b"<title>Find</title><body>Rose rose<script>document.onkeydown=e=>document.title=e.key</script>")?;
    view.navigate(Navigate::Load {
        url: &url,
        replace: false,
    })?;
    loaded(b, app, "/", "Find");
    let expect = |total, index| {
        assert!(
            app.run_until(crate::WAIT, || {
                view.state().is_ok_and(|s| {
                    let (count, active, _) = s.find();
                    (count, active) == (total, index)
                })
            }),
            "expected {index}/{total}, got {:?}",
            view.state().unwrap().find()
        );
    };
    b.command("showFindBar", &Value::Null)?;
    app.run_until(Duration::from_millis(350), || false);
    address::type_text(b, "rose")?;
    expect(2, 1);
    address::submit(b)?;
    expect(2, 2);
    b.command("findPrevious", &Value::Null)?;
    expect(2, 1);
    b.window().dispatch_ui_key_text(b.child(), 53, "\u{1b}")?;
    expect(0, 0);
    address::type_text(b, "a")?;
    loaded(b, app, "/", "a");
    b.command("findNext", &Value::Null)?;
    expect(2, 1);
    let ctx = stitch_sdk::Context::new()?;
    let mut page = probe::attach(&ctx)?;
    b.command(
        "findInPage",
        &json::parse(r#"{"query":"rose","caseSensitive":true}"#)?,
    )?;
    expect(1, 1);
    let mut results = Vec::new();
    probe::drain(&mut page, |msg| {
        if msg.get("event").and_then(Value::as_str) == Some("findInPageResult") {
            assert_eq!(msg.get("query").and_then(Value::as_str), Some("rose"));
            assert!(msg.get("matchFound").is_some_and(Value::truthy));
            results.push((
                msg.get("matchIndex").and_then(Value::as_i64),
                msg.get("matchCount").and_then(Value::as_i64),
            ));
        }
    })?;
    assert_eq!(results, [(Some(1), Some(1))]);
    b.command("dismissFind", &Value::Null)?;
    lilo_core::chrome::detach(1);
    expect(0, 0);
    Ok(())
}
