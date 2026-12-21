//! Drive real hosted pages. Collect CPU and wake counters outside the browser.
#[path = "../tests/support/fixture.rs"]
mod fixture;
mod pages;
use lilo_app::{Browser, Result};
use lilo_core::handler::tabs::format_id;
use std::io::Write;
use std::time::{Duration, Instant, SystemTime};
use stitch_sdk::window::{Window, WindowApp};
use stitch_sdk::{Context, json::Value};

const WAIT: Duration = Duration::from_secs(15);

fn animation(browser: &Browser, app: &WindowApp) -> Result<()> {
    let view = browser.view().ok_or("missing animated page")?;
    let count = || view.state().ok()?.title().parse::<u64>().ok();
    assert!(app.run_until(WAIT, || count().is_some()));
    // Bracket only the measured interval. The external meter releases both barriers.
    let mut line = String::new();
    writeln!(std::io::stdout(), "ready")?;
    std::io::stdin().read_line(&mut line)?;
    let first = count().ok_or("missing initial frame count")?;
    let start = Instant::now();
    assert!(app.run_until(WAIT, || count().is_some_and(|n| n >= first + 360)));
    let elapsed = start.elapsed().as_micros();
    let frames = count().ok_or("missing final frame count")? - first;
    writeln!(std::io::stdout(), "anim {elapsed} {frames}")?;
    std::io::stdin().read_line(&mut line)?;
    Ok(())
}

fn main() -> Result<()> {
    let mode = std::env::var("LILO_MEASURE").unwrap_or_else(|_| "switch".into());
    let still = include_bytes!("pages/still.html");
    let animated = concat!(
        include_str!("pages/still.html"),
        include_str!("pages/animation.html")
    );
    let (count, page): (usize, &[u8]) = match mode.as_str() {
        "1" => (1, still),
        "20" => (20, still),
        "switch" => (2, still),
        "present" => (2, pages::COLORS),
        "selection" => (1, include_bytes!("pages/selection.html")),
        "anim" => (1, animated.as_bytes()),
        _ => return Err("LILO_MEASURE must be switch, present, selection, anim, 1 or 20".into()),
    };
    let url = fixture::serve(page)?;
    let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?;
    let dir = std::env::temp_dir().join(format!("lilo-measure-{}", stamp.as_nanos()));
    std::fs::create_dir(&dir)?;
    let context: &Context = Box::leak(Box::new(Context::new()?));
    let create = match mode.as_str() {
        "present" => Window::new,
        _ => Window::new_offscreen,
    };
    let (app, browser) = fixture::open(context, &fixture::profile(&dir), create)?;
    if mode == "present" {
        browser.window().set_always_on_top(true);
    }
    let settle = |ms| app.run_until(Duration::from_millis(ms), || false);
    settle(300);
    let mut tabs = Vec::with_capacity(count);
    let load_url = |address| Value::Object(vec![("url".into(), Value::String(address))]);
    let mut load = load_url(url.as_str().into());
    for index in 0..count {
        if mode == "present" {
            load = load_url(format!("{url}#{index}").into());
        }
        browser.command("createTab", &load)?;
        let id = browser.active().ok_or("no active tab")?;
        let view = browser.view().ok_or("no mounted view")?;
        assert!(app.run_until(WAIT, || {
            view.state()
                .is_ok_and(|s| !s.loading() && !s.title().is_empty())
        }));
        let select = Value::Object(vec![("id".into(), Value::String(format_id(id).into()))]);
        tabs.push((id, view, select));
    }
    settle(650);
    match mode.as_str() {
        "switch" => pages::switch(&browser, &app, &tabs)?,
        "present" => pages::present(&browser, &app, &tabs, context, &dir)?,
        "selection" => {
            // Keep state reads out of the samples.
            settle(8500);
            let result = tabs[0].1.state()?;
            assert!(result.title().starts_with("selection "));
            writeln!(std::io::stdout(), "{}", result.title())?;
        }
        "anim" => animation(&browser, &app)?,
        _ => {
            writeln!(std::io::stdout(), "start {count}")?;
            app.run();
        }
    }
    drop(browser);
    stitch_sdk::wait_for_profile_writes();
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
