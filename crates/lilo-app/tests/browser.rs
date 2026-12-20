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
                "<title>Loaded</title><body style='margin:0'><textarea style='width:100%;height:100vh'></textarea>",
                "<script>let n=0;function tick(){document.title=String(++n);requestAnimationFrame(tick)}",
                "document.body.onclick=tick;document.oninput=()=>n=1000000;</script></body>"
            ).as_bytes());
        }
    });
    b.command("createTab", &Value::Null)?;
    let first = b.active().unwrap();
    let settle = |ms| app.run_until(Duration::from_millis(ms), || false);
    let key = |code, text: &str| b.window().dispatch_ui_key_text(b.child(), code, text);
    settle(350);
    for c in url.chars() {
        key(0, &c.to_string())?;
    }
    settle(250);
    key(36, "\r")?;
    loaded();
    let view = b.view().unwrap();
    let (w, h) = b.window().content_size();
    settle(300);
    b.window()
        .dispatch_ui_mouse_click(b.child(), w * 0.7, h * 0.5)?;
    let frame = || {
        view.state()
            .ok()
            .and_then(|s| s.title().parse::<u32>().ok())
            .unwrap_or_default()
    };
    assert!(app.run_until(WAIT, || frame() > 1), "click missed page");
    b.command("address", &Value::Null)?;
    settle(350);
    key(0, "a")?;
    let edited = || frame() >= 1_000_000;
    assert!(
        !app.run_until(Duration::from_millis(150), edited),
        "address input leaked"
    );
    key(53, "\u{1b}")?;
    settle(150);
    key(0, "a")?;
    assert!(
        app.run_until(WAIT, edited),
        "Escape did not restore page input"
    );
    b.command("createTab", &json::parse(&format!(r#"{{"url":"{url}"}}"#))?)?;
    loaded();
    assert_ne!(b.view(), Some(view));
    settle(150);
    let paused = frame();
    settle(300);
    assert_eq!(frame(), paused, "hidden page animated");
    let second = b.active().unwrap();
    assert_ne!(first, second);
    let select = |id| format!(r#"{{"id":"{}"}}"#, format_id(id));
    b.command("switchTab", &json::parse(&select(first))?)?;
    b.command("switchTab", &json::parse(&select(first))?)?;
    assert_eq!(b.view(), Some(view));
    assert!(
        app.run_until(WAIT, || frame() > paused),
        "page stayed frozen"
    );
    let saved = select(second);
    let saved = json::parse(&saved)?;
    b.command("bookmarkTab", &saved)?;
    b.command("closeTab", &saved)?;
    assert!(lilo_core::page::view(second).is_none());
    let glance = format!(r#"{{"tabId":"{}"}}"#, format_id(second));
    b.command("showTabGlance", &json::parse(&glance)?)?;
    assert_eq!(b.view(), Some(view));
    let preview = lilo_core::page::view(second).expect("a closed favorite loads on demand");
    b.command("switchTab", &saved)?;
    b.command("hideTabGlance", &Value::Null)?;
    assert_eq!(b.view(), Some(preview));
    loaded();
    b.command("unbookmarkTab", &saved)?;
    b.command("switchTab", &json::parse(&select(first))?)?;
    b.command("closeTab", &saved)?;
    assert!(lilo_core::page::view(second).is_none());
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
