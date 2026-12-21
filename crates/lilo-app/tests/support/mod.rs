pub mod addons;
pub mod focus;
pub mod glance;
pub mod history;
pub mod peek;
pub mod remote;
pub mod visibility;
use super::{Browser, Result, WAIT};
use std::{
    io::{Read, Write},
    net::TcpListener,
};
use stitch_sdk::{
    ViewHandle,
    json::{self, Value},
    window::WindowApp,
};

pub fn frame(view: ViewHandle) -> u32 {
    let Ok(s) = view.state() else { return 0 };
    s.title().parse().unwrap_or_default()
}

pub fn click_and_type(b: &Browser<'_>, app: &WindowApp, view: ViewHandle, x: f64) -> Result<u32> {
    let (width, height) = b.window().content_size();
    b.window()
        .dispatch_ui_mouse_click(b.child(), width * x, height * 0.5)?;
    if !app.run_until(WAIT, || frame(view) > 1) {
        let s = view.state()?;
        return Err(format!("click stalled at {} on {}", s.title(), s.url()).into());
    }
    b.window().dispatch_ui_key_text(b.child(), 0, "a")?;
    let edited = || frame(view) >= 1_000_000;
    assert!(app.run_until(WAIT, edited), "first edit missing");
    Ok(frame(view))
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
                "<body style='margin:0'><textarea style='width:100%;height:100vh'></textarea>",
                "<script>const field=document.querySelector('textarea');let n=0;function tick(){document.title=String(++n);requestAnimationFrame(tick)}",
                "if(location.hash==='#metrics')setInterval(()=>document.title=innerWidth+':'+(++n),30);",
                "document.onkeydown=e=>{if(!n&&e.key==='a')document.title=e.key};",
                "field.onpointerdown=()=>document.title='down';field.onpointerup=()=>document.title='up';",
                "field.onclick=()=>{if(document.activeElement===field)tick();else document.title='unfocused'};",
                "field.oninput=()=>document.title=String(n+=1000000);requestAnimationFrame(()=>{if(!n)document.title='Loaded'});</script></body>"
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
    let ready = || {
        view.state().is_ok_and(|s| {
            !s.loading()
                && s.history_count() > 1
                && s.url().ends_with("/final")
                && s.title() == "Loaded"
        })
    };
    assert!(app.run_until(WAIT, ready));
    Ok(())
}
