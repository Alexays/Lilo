use crate::{Browser, Context, Result, WAIT, WindowApp};
use lilo_core::handler::{Core, app::AppCore};
use std::{
    io::{Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    rc::Rc,
};
use stitch_sdk::window::{ActivationPolicy, Window, WindowConfig};

/// The folder of the profile a new Lilo folder `root` gets.
pub fn profile(root: &Path) -> PathBuf {
    root.join("Profiles")
        .join(lilo_core::handler::tabs::format_id(1))
}

/// The Lilo folder of the profile kept in `dir`.
pub fn root(dir: &Path) -> &Path {
    dir.ancestors().nth(2).unwrap()
}

/// The stores of the profile kept in `dir`, without a browser.
#[allow(dead_code, reason = "the measuring example includes this file")]
pub fn core(dir: &Path) -> std::io::Result<Core> {
    let home = std::sync::Arc::new(AppCore::open(root(dir))?);
    Core::open_profile(&home, home.first_profile(), |_| {})
}

/// Copies what the folder keeps outside its profiles, for the profile folder `to`.
#[allow(dead_code, reason = "the measuring example includes this file")]
pub fn copy_root(from: &Path, to: &Path) -> Result<()> {
    for file in ["settings.log", "state.log", "app.log"] {
        let source = root(from).join(file);
        if source.exists() {
            std::fs::copy(source, root(to).join(file))?;
        }
    }
    Ok(())
}

/// A folder in use: no onboarding, news or crash banner covers the page under test.
fn settle(root: &Path) -> Result<()> {
    std::fs::create_dir_all(root)?;
    let home = AppCore::open(root)?;
    for (key, value) in [
        ("onboardingCompleted", "true"),
        ("whatsNewVersion", "9999.0.0"),
        ("sessionCleanShutdown", "true"),
    ] {
        home.settings.set(key, Some(value));
    }
    drop(home);
    lilo_store::drain();
    Ok(())
}

/// A window out of sight, which takes no name to keep its frame under.
#[allow(dead_code, reason = "the measuring example includes this file")]
pub fn offscreen(config: &WindowConfig) -> stitch_sdk::Result<Window> {
    Window::new_offscreen(&WindowConfig {
        frame_name: None,
        ..config.clone()
    })
}

// Launching a regular app can switch desktops and suspend the page under test.
pub fn open(
    context: &'static Context,
    dir: &Path,
    create: fn(&WindowConfig) -> stitch_sdk::Result<Window>,
) -> Result<(Rc<WindowApp>, Browser)> {
    let _ = lilo_app::ALERT.set(|text| panic!("Lilo shows an alert: {text}"));
    let app = Rc::new(WindowApp::new(ActivationPolicy::Accessory)?);
    let browser = reopen(&app, context, root(dir), create)?;
    Ok((app, browser))
}

/// A browser on the folder `root`, its interface shown.
pub fn reopen(
    app: &Rc<WindowApp>,
    context: &'static Context,
    root: &Path,
    create: fn(&WindowConfig) -> stitch_sdk::Result<Window>,
) -> Result<Browser> {
    settle(root)?;
    let browser = Browser::open(app, context, root, create, |_| Ok([42; 32]), None)?;
    assert!(
        app.run_until(WAIT, || browser.ready()),
        "chrome did not render"
    );
    Ok(browser)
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
