use lilo_app::{Browser, Package, Result};
use std::path::PathBuf;
use stitch_sdk::window::{ActivationPolicy, Dialog, Window, WindowApp, profile_key};
fn main() -> Result<()> {
    let dir = match std::env::var_os("LILO_PROFILE") {
        Some(dir) => PathBuf::from(dir),
        None => std::env::home_dir()
            .ok_or("Set LILO_PROFILE to a Lilo data folder")?
            .join(Package::open()?.data),
    };
    let root = dir.clone();
    let app = std::rc::Rc::new(WindowApp::new(ActivationPolicy::Regular)?);
    let context = Box::leak(Box::new(stitch_sdk::Context::new()?));
    let browser = Browser::open(&app, context, &dir, Window::new, move |session| {
        let root = root.canonicalize()?;
        // The data folders of each released build open under that build's key.
        let app = match root.file_name().and_then(|name| name.to_str()) {
            Some("Lilo") => "fr.arouillard.lilo.stitch-cookies",
            Some("Lilo-Nightly") => "fr.arouillard.lilo.nightly.stitch-cookies",
            Some("Lilo-Debug") => "fr.arouillard.lilo.debug.stitch-cookies",
            // A throwaway folder of an earlier version keeps its own key.
            _ if root.join("stitch-cookie-key").exists() => {
                return std::fs::read(root.join("stitch-cookie-key"))?
                    .try_into()
                    .map_err(|_| std::io::ErrorKind::InvalidData.into());
            }
            _ => {
                return profile_key(
                    "fr.arouillard.lilo.stitch",
                    &root.to_string_lossy(),
                    session,
                );
            }
        };
        profile_key(app, "cookies", session)
    })
    .inspect_err(|error| {
        let _ = Dialog::alert("Lilo", &error.to_string());
    })?;
    browser.keep_filter_lists()?;
    app.run();
    Ok(())
}
