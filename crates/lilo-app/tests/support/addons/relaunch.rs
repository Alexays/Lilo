use super::{Browser, Path, Result, WAIT, WindowApp, fs, json, keyboard};

const POPUP: &str = r#""action":{"default_popup":"index.html"}"#;
const PANEL: &str = r#""permissions":["sidePanel"],"side_panel":{"default_path":"index.html"}"#;

pub(super) fn install(b: &Browser, app: &WindowApp, dir: &Path) -> Result<()> {
    for (name, entry) in [
        ("Missing", POPUP),
        ("Popup", POPUP),
        ("Changed", POPUP),
        ("Panel", PANEL),
    ] {
        let path = dir.join(name);
        fs::create_dir(&path)?;
        fs::write(
            path.join("manifest.json"),
            format!(r#"{{"manifest_version":3,"name":"{name}","version":"1.0",{entry}}}"#),
        )?;
        keyboard::fixture(&path, name)?;
        let id = b.load_unpacked(&path)?;
        assert!(app.run_until(WAIT, || b.extension_ready(&id)), "{name}");
        assert_eq!(b.load_unpacked(&path)?, id);
    }
    Ok(())
}

pub(super) fn change(dir: &Path) -> Result<()> {
    fs::rename(dir.join("Missing"), dir.join("Unavailable"))?;
    fs::write(
        dir.join("Changed/manifest.json"),
        format!(
            r#"{{"manifest_version":3,"name":"Changed","version":"2.0","permissions":["activeTab"],{POPUP}}}"#
        ),
    )?;
    Ok(())
}

pub fn surfaces(b: &Browser, app: &WindowApp, restored: bool) -> Result<()> {
    let tab = b.view().unwrap();
    let surfaces = [("unpacked-2", "Popup"), ("unpacked-4", "Panel")];
    let ready = || surfaces.iter().all(|(id, _)| b.extension_ready(id));
    assert!(app.run_until(WAIT, ready), "restored={restored}");
    for (id, name) in surfaces {
        let request = format!(r#"{{"id":"{id}"}}"#);
        b.command("openExtensionPopup", &json::parse(&request)?)?;
        let opened = app.run_until(WAIT, || b.extension_view().is_some());
        assert!(opened, "missing extension surface");
        let surface = b.extension_view().unwrap();
        assert!(app.run_until(WAIT, || surface.state().is_ok_and(|s| s.title() == name)));
        assert!(surface.state()?.url().starts_with("chrome-extension://"));
        if restored {
            b.command("closeExtensionSurface", &json::Value::Null)?;
            assert!(b.extension_view().is_none());
        } else {
            keyboard::check(b, app, tab, surface)?;
        }
    }
    if restored {
        assert!(!b.extension_ready("unpacked-1"), "its folder is gone");
        assert!(app.run_until(WAIT, || b.extension_ready("unpacked-3")));
    }
    assert_eq!(b.view(), Some(tab));
    Ok(())
}
