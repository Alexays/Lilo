pub mod addons;
pub mod focus;
pub mod peek;
pub mod remote;
pub mod visibility;
use super::WAIT;
use lilo_app::{Browser, Result};
use std::{
    io::{Read, Write},
    net::TcpListener,
};
use stitch_sdk::{
    json::{self, Value},
    window::WindowApp,
};

pub fn frame(view: stitch_sdk::ViewHandle) -> u32 {
    view.state()
        .ok()
        .and_then(|s| s.title().parse().ok())
        .unwrap_or_default()
}

/// The redirect works once. Reloading its source instead of restoring the destination fails.
pub fn server() -> Result<String> {
    let server = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/", server.local_addr()?);
    std::thread::spawn(move || {
        let mut redirected = false;
        for mut stream in server.incoming().flatten() {
            let mut bytes = [0; 2048];
            let _ = stream.read(&mut bytes);
            if bytes.starts_with(b"GET /go ") && !redirected {
                redirected = true;
                let _ = stream.write_all(b"HTTP/1.1 302 Found\r\nLocation: /final\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                continue;
            }
            let _ = stream.write_all(concat!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n",
                "<title>Loaded</title><body style='margin:0'><textarea style='width:100%;height:100vh'></textarea>",
                "<script>let n=0;function tick(){document.title=String(++n);requestAnimationFrame(tick)}",
                "if(location.hash==='#metrics')setInterval(()=>document.title=innerWidth+':'+(++n),30);",
                "document.onkeydown=e=>{if(!n)document.title=e.key};",
                "document.body.onclick=tick;document.oninput=()=>n+=1000000;</script></body>"
            ).as_bytes());
        }
    });
    Ok(url)
}

pub fn follow_redirect(b: &Browser<'_>, app: &WindowApp, url: &str) -> Result<()> {
    let view = b.view().unwrap();
    b.command(
        "navigate",
        &json::parse(&format!(r#"{{"url":"{url}go"}}"#))?,
    )?;
    assert!(app.run_until(WAIT, || view.state().is_ok_and(
        |s| s.url().ends_with("/final") && s.history_count() > 1 && !s.loading()
    )));
    Ok(())
}

pub fn check_history(b: &Browser<'_>, app: &WindowApp) -> Result<()> {
    let view = b.view().unwrap();
    assert!(view.state()?.url().ends_with("/final"), "redirect was lost");
    assert!(view.state()?.history_index() > 0, "back history was lost");
    b.command("goBack", &Value::Null)?;
    assert!(app.run_until(WAIT, || {
        view.state()
            .is_ok_and(|s| s.url().ends_with('/') && !s.loading())
    }));
    b.command("goForward", &Value::Null)?;
    assert!(app.run_until(WAIT, || {
        view.state()
            .is_ok_and(|s| s.url().ends_with("/final") && !s.loading())
    }));
    Ok(())
}
