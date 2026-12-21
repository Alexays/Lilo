use crate::{Browser, Context, Result, WAIT, WindowApp};
use std::{
    io::{Read, Write},
    net::TcpListener,
    path::Path,
    rc::Rc,
};
use stitch_sdk::window::ActivationPolicy;

// Launching a regular app can switch desktops and suspend the page under test.
pub fn open<'a>(context: &'a Context, dir: &Path) -> Result<(Rc<WindowApp>, Browser<'a>)> {
    let app = Rc::new(WindowApp::new(ActivationPolicy::Accessory)?);
    let browser = Browser::open(&app, context, dir, |_| Ok([42; 32]))?;
    let runner = Rc::clone(&app);
    browser.window().set_always_on_top(true);
    browser.on_ready(move || runner.stop());
    // The first native event loop must start before run_until can pump events.
    let (started, watchdog) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        if watchdog.recv_timeout(WAIT) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            std::process::abort();
        }
    });
    app.run();
    started.send(())?;
    Ok((app, browser))
}

/// The redirect works once. Reloading its source instead of restoring the destination fails.
pub fn serve(page: &'static [u8]) -> Result<String> {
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
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n",
            );
            let _ = stream.write_all(page);
        }
    });
    Ok(url)
}
