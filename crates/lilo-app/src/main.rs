use lilo_app::{Browser, Result};
use std::path::PathBuf;
use stitch_sdk::window::{ActivationPolicy, Window, WindowApp};
fn main() -> Result<()> {
    let dir = std::env::var_os("LILO_PROFILE")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|home| home.join(".lilo")))
        .ok_or("Set LILO_PROFILE to a profile directory")?;
    let app = std::rc::Rc::new(WindowApp::new(ActivationPolicy::Regular)?);
    let context = stitch_sdk::Context::new()?;
    let _browser = Browser::open(&app, &context, &dir, Window::new, |web| {
        stitch_sdk::window::profile_key("fr.arouillard.lilo.stitch", web)
    })?;
    app.run();
    Ok(())
}
