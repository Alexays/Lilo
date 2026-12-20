use lilo_app::{Browser, Result};
use lilo_core::handler::tabs::format_id;
use std::{
    io::{Read, Write},
    net::TcpListener,
    rc::Rc,
    time::Duration,
};
use stitch_sdk::{
    Context,
    json::{self, Value},
    window::{ActivationPolicy, WindowApp},
};

const WAIT: Duration = Duration::from_secs(12);
fn main() -> Result<()> {
    let parent = std::env::var("LILO_TEST_PARENT")
        .ok()
        .map(|pid| pid.parse::<u32>())
        .transpose()?;
    let dir = std::env::temp_dir().join(format!(
        "lilo-app-test-{}",
        parent.unwrap_or_else(std::process::id)
    ));
    if parent.is_none() {
        std::fs::create_dir(&dir)?;
    }
    let app = Rc::new(WindowApp::new(ActivationPolicy::Regular)?);
    let context = Context::new()?;
    let b = Browser::open(&app, &context, &dir)?;
    let runner = Rc::clone(&app);
    b.window().set_always_on_top(true);
    b.on_ready(move || runner.stop());
    // The first native event loop must start before run_until can pump events.
    let (started, watchdog) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        if watchdog.recv_timeout(WAIT) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            std::process::abort();
        }
    });
    app.run();
    started.send(())?;
    let loaded = || {
        assert!(app.run_until(WAIT, || {
            b.view()
                .and_then(|v| v.state().ok())
                .is_some_and(|s| s.title() == "Loaded")
        }));
    };
    if parent.is_some() {
        assert_eq!(
            format_id(b.active().unwrap()),
            std::env::var("LILO_TEST_TAB")?
        );
        loaded();
        return Ok(());
    }
    let server = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/", server.local_addr()?);
    std::thread::spawn(move || {
        for mut stream in server.incoming().flatten() {
            let mut bytes = [0; 2048];
            let _ = stream.read(&mut bytes);
            let _ = stream.write_all(concat!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n",
                "<title>Loaded</title><body style='margin:0;height:100vh'>Example",
                "<script>let n=0; function tick(){document.title=String(++n);requestAnimationFrame(tick)}",
                "document.body.onclick=tick;</script></body>"
            ).as_bytes());
        }
    });
    b.command("createTab", &Value::Null)?;
    let first = b.active().unwrap();
    app.run_until(Duration::from_millis(350), || false);
    for c in url.chars() {
        b.window()
            .dispatch_ui_key_text(b.child(), 0, &c.to_string())?;
    }
    app.run_until(Duration::from_millis(250), || false);
    b.window().dispatch_ui_key_text(b.child(), 36, "\r")?;
    loaded();
    let view = b.view().unwrap();
    let (w, h) = b.window().content_size();
    app.run_until(Duration::from_millis(300), || false);
    b.window()
        .dispatch_ui_mouse_click(b.child(), w * 0.7, h * 0.5)?;
    assert!(
        app.run_until(WAIT, || view
            .state()
            .is_ok_and(|s| s.title().parse::<u32>().is_ok_and(|n| n > 1))),
        "expected frame counter after click, got {}",
        view.state()?.title()
    );
    b.command("createTab", &json::parse(&format!(r#"{{"url":"{url}"}}"#))?)?;
    loaded();
    assert_ne!(b.view(), Some(view));
    app.run_until(Duration::from_millis(150), || false);
    let frame = view.state()?.title().to_owned();
    app.run_until(Duration::from_millis(300), || false);
    assert_eq!(view.state()?.title(), frame, "hidden page animated");
    let second = b.active().unwrap();
    assert_ne!(first, second);
    let select = |id| format!(r#"{{"id":"{}"}}"#, format_id(id));
    b.command("switchTab", &json::parse(&select(first))?)?;
    b.command("switchTab", &json::parse(&select(first))?)?;
    assert_eq!(b.view(), Some(view));
    assert!(
        app.run_until(WAIT, || view.state().is_ok_and(|s| s.title() != frame)),
        "visible page did not resume"
    );
    b.command("closeTab", &json::parse(&select(second))?)?;
    assert_eq!(b.active(), Some(first));
    drop(b);
    let status = std::process::Command::new(std::env::current_exe()?)
        .env("LILO_TEST_PARENT", std::process::id().to_string())
        .env("LILO_TEST_TAB", format_id(first))
        .status()?;
    assert!(status.success(), "relaunch failed: {status}");
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
