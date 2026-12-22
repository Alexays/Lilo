use super::{Browser, Path, Result, WAIT, WindowApp, loaded, probe};
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::mpsc,
};
use stitch_sdk::{
    Navigate, ScriptedPage,
    json::{self, Value},
};

/// A page whose download stalls until the returned sender goes, then breaks off.
pub(super) fn serve() -> Result<(String, mpsc::Sender<()>)> {
    let server = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/", server.local_addr()?);
    let (release, wait) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        for mut socket in server.incoming().flatten() {
            let mut request = [0; 1024];
            let _ = socket.read(&mut request);
            if request.starts_with(b"GET /pending ") {
                let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 1000000\r\n\r\n");
                let _ = socket.write_all(&vec![1; 65536]);
                let _ = wait.recv_timeout(WAIT);
                continue;
            }
            let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n<title>Cancel</title><a style='position:fixed;inset:0' download='pending.bin' href='/pending'>Save</a>");
        }
    });
    Ok((url, release))
}

pub(super) fn check(
    b: &Browser,
    app: &WindowApp,
    page: &mut ScriptedPage<'_>,
    dir: &Path,
) -> Result<()> {
    let (url, release) = serve()?;
    b.view().unwrap().navigate(Navigate::Load {
        url: &url,
        replace: false,
    })?;
    loaded(b, app, "/", "Cancel");
    let (w, h) = b.window().content_size();
    b.window()
        .dispatch_ui_mouse_click(b.child(), w * 0.65, h * 0.5)?;
    let path = dir.join("pending.bin");
    let mut id = None;
    assert!(app.run_until(WAIT, || {
        probe::drain(page, |msg| {
            if msg.get("filename").and_then(Value::as_str) == Some("pending.bin") {
                id = msg.get("id").and_then(Value::as_i64);
            }
        })
        .unwrap();
        id.is_some() && path.exists()
    }));
    let payload = format!(r#"{{"id":{}}}"#, id.unwrap());
    let payload = json::parse(payload.as_bytes())?;
    for (action, wanted) in [
        ("pauseDownload", "paused"),
        ("resumeDownload", "inProgress"),
    ] {
        b.command(action, &payload)?;
        let mut state = String::new();
        let told = app.run_until(WAIT, || {
            probe::drain(page, |msg| {
                if msg.get("id").and_then(Value::as_i64) == id
                    && let Some(now) = msg.get("state").and_then(Value::as_str)
                {
                    now.clone_into(&mut state);
                }
            })
            .unwrap();
            state == wanted
        });
        assert!(told, "{action} left it {state}");
    }
    b.command("cancelDownload", &payload)?;
    let mut cancelled = false;
    assert!(app.run_until(WAIT, || {
        probe::drain(page, |msg| {
            if msg.get("id").and_then(Value::as_i64) == id
                && msg.get("state").and_then(Value::as_str) == Some("interrupted")
            {
                cancelled = true;
            }
        })
        .unwrap();
        cancelled && !path.exists()
    }));
    drop(release);
    b.command("retryDownload", &payload)?;
    let mut states = Vec::new();
    let broken = app.run_until(WAIT, || {
        probe::drain(page, |msg| {
            if msg.get("id").and_then(Value::as_i64) == id
                && let Some(state) = msg.get("state").and_then(Value::as_str)
            {
                states.push(state.to_owned());
            }
        })
        .unwrap();
        states.last().is_some_and(|state| state == "interrupted")
    });
    assert!(
        broken && states.iter().any(|state| state == "inProgress"),
        "{states:?}"
    );
    b.command("eraseDownload", &payload)?;
    Ok(())
}
