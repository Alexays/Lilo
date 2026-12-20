//! Drive real hosted pages. Collect CPU and wake counters outside the browser.
use lilo_app::{Browser, Result};
use lilo_core::handler::tabs::format_id;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};
use stitch_sdk::window::{ActivationPolicy, WindowApp};
use stitch_sdk::{Context, json::Value};

const WAIT: Duration = Duration::from_secs(15);

fn serve(page: &'static [u8]) -> Result<String> {
    let server = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/", server.local_addr()?);
    std::thread::spawn(move || {
        for mut stream in server.incoming().flatten() {
            let _ = stream.read(&mut [0; 2048]);
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n",
            );
            let _ = stream.write_all(page);
        }
    });
    Ok(url)
}

fn animation(browser: &Browser<'_>, app: &WindowApp) -> Result<()> {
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
        "selection" => (1, include_bytes!("pages/selection.html")),
        "anim" => (1, animated.as_bytes()),
        _ => return Err("LILO_MEASURE must be switch, selection, anim, 1 or 20".into()),
    };
    let url = serve(page)?;
    let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?;
    let dir = std::env::temp_dir().join(format!("lilo-measure-{}", stamp.as_nanos()));
    std::fs::create_dir(&dir)?;
    let app = Rc::new(WindowApp::new(ActivationPolicy::Regular)?);
    let context = Context::new()?;
    let browser = Browser::open(&app, &context, &dir)?;
    let runner = Rc::clone(&app);
    browser.window().set_always_on_top(true);
    browser.on_ready(move || runner.stop());
    app.run();
    let settle = |ms| app.run_until(Duration::from_millis(ms), || false);
    settle(300);
    let load = Value::Object(vec![("url".into(), Value::String(url.into()))]);
    let mut tabs = Vec::with_capacity(count);
    for _ in 0..count {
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
        "switch" => {
            let mut samples = [0; 60];
            for (index, sample) in samples.iter_mut().enumerate() {
                let (id, view, select) = &tabs[index % 2];
                assert_ne!(browser.active(), Some(*id));
                let start = Instant::now();
                browser.command("switchTab", select)?;
                *sample = start.elapsed().as_nanos();
                assert_eq!(browser.active(), Some(*id));
                assert_eq!(browser.view(), Some(*view));
                settle(40);
            }
            samples.sort_unstable();
            writeln!(std::io::stdout(), "switch {}", samples[samples.len() / 2])?;
        }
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
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
