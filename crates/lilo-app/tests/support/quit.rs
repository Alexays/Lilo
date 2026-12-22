//! What sites kept is still there at the next launch, unless the settings erase it on the way out: then no profile has
//! any, not even one which was not opened.
use super::{Browser, Result, WindowApp, desk, desk::Desk, fixture, loaded};
use lilo_core::handler::tabs::format_id;
use std::{path::Path, rc::Rc};
use stitch_sdk::Context;

/// Tells what it kept, then keeps its address.
const PAGE: &str = "<!doctype html><title>Page</title><script>
const kept = [localStorage.kept, /kept=(\\w+)/.exec(document.cookie)?.[1]].join(' ');
localStorage.kept = location.pathname.slice(1);
document.cookie = `kept=${localStorage.kept}; Max-Age=3600`;
document.title = kept.trim() || 'nothing';</script>";

pub fn check(app: &Rc<WindowApp>, context: &'static Context, root: &Path) -> Result<()> {
    let root = root.join("quit");
    let url = desk::serve(|_| Some(("text/html", PAGE.into())))?;
    let outside = Context::new()?;
    let run = |step: &dyn Fn(&Browser, &Desk<'_>) -> Result<()>| -> Result<()> {
        let b = fixture::reopen(app, context, &root, fixture::offscreen)?;
        step(&b, &Desk::new(&b, app, &outside)?)?;
        drop(b);
        stitch_sdk::wait_for_profile_writes();
        Ok(())
    };
    let open = |desk: &Desk<'_>, path: &str, kept: &str| desk.open(&format!("{url}{path}"), kept);
    let home = format!(r#"{{"id":"{}"}}"#, format_id(1));

    run(&|b, desk| {
        open(desk, "one", "nothing")?;
        desk.run(
            "createSpace",
            r#"{"name":"Office","newProfileName":"Work"}"#,
        )?;
        open(desk, "office", "nothing")?;
        open(desk, "office", "office office")?;
        desk.run("switchSpace", &home)?;
        loaded(b, app, "/one", "nothing");
        Ok(())
    })?;
    run(&|_, desk| {
        open(desk, "two", "one one")?;
        desk.set("clearSiteDataOnQuit", "true");
        Ok(())
    })?;
    // The restored pages are the first to look.
    run(&|b, desk| {
        loaded(b, app, "/two", "nothing");
        b.choose("nextSpace");
        loaded(b, app, "/office", "nothing");
        desk.set("emptyWindowOnLaunch", "true");
        Ok(())
    })?;
    run(&|b, _| {
        assert_eq!(b.active(), None, "a tab in a window asked to be empty");
        Ok(())
    })
}
