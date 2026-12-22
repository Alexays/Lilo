use lilo_app::{Browser, Package, Result};
use std::path::{Path, PathBuf};
use stitch_sdk::window::{ActivationPolicy, Dialog, Window, WindowApp, profile_key};
fn main() -> Result<()> {
    let dir = match std::env::var_os("LILO_PROFILE") {
        Some(dir) => PathBuf::from(dir),
        None => std::env::home_dir()
            .ok_or("Set LILO_PROFILE to a Lilo data folder")?
            .join(Package::open()?.data),
    };
    let app = std::rc::Rc::new(WindowApp::new(ActivationPolicy::Regular)?);
    let context = Box::leak(Box::new(stitch_sdk::Context::new()?));
    let open = || {
        std::fs::create_dir_all(&dir)?;
        let root = dir.canonicalize()?;
        // The Swift app's data folders open under the key it keeps for each of its builds, and WebKit's stores go by the same.
        let swift = match root.file_name().and_then(|name| name.to_str()) {
            Some("Lilo") => Some("fr.arouillard.lilo"),
            Some("Lilo-Nightly") => Some("fr.arouillard.lilo.nightly"),
            Some("Lilo-Debug") => Some("fr.arouillard.lilo.debug"),
            _ => None,
        };
        let library = std::env::home_dir().map(|home| home.join("Library/WebKit"));
        let webkit = library
            .zip(swift)
            .map(|(library, app)| library.join(app).join("WebsiteDataStore"));
        let key = move |session: &Path| {
            if let Some(app) = swift {
                return profile_key(&format!("{app}.stitch-cookies"), "cookies", session);
            }
            // A throwaway folder of the Swift app's keeps its own key.
            if root.join("stitch-cookie-key").exists() {
                return std::fs::read(root.join("stitch-cookie-key"))?
                    .try_into()
                    .map_err(|_| std::io::ErrorKind::InvalidData.into());
            }
            profile_key(
                "fr.arouillard.lilo.stitch",
                &root.to_string_lossy(),
                session,
            )
        };
        Browser::open(&app, context, &dir, Window::new, key, webkit)
    };
    let browser = open().inspect_err(|error| {
        let _ = Dialog::alert("Lilo", &error.to_string());
    })?;
    browser.keep_filter_lists()?;
    app.run();
    Ok(())
}
