use lilo_app::Result;
use lilo_core::handler::{Core, ui};
use std::path::Path;
use stitch_sdk::{
    Context, Size, json,
    window::{Rect, TitlebarStyle, Window, WindowApp, WindowConfig},
};

pub fn check(context: &Context, app: &WindowApp, dir: &Path) -> Result<()> {
    let core = Core::open(dir, |_| {})?;
    let initial = core.restore_window(1)?;
    let boot = format!("window.__liloBootstrapEvents=[{initial}];");
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../build/chrome-ui")
        .canonicalize()?;
    let page = context.load_script_file(
        &root,
        "index.html",
        &["lilo", "core", "probe"],
        &[("boot.js", &boot), ("editor.js", include_str!("editor.js"))],
        Size {
            width: 1280,
            height: 800,
            scale: 1.0,
        },
    )?;
    let win = Window::new_offscreen(&WindowConfig {
        titlebar: TitlebarStyle::Hidden,
        ..WindowConfig::default()
    })?;
    let ui = page.ui_handle();
    let child = win.mount_ui_page(&ui, Rect::new(0., 0., 1280., 800.))?;
    win.focus();
    let wait = |step: &str| {
        let mut point = None;
        let mut done = false;
        win.request_child_frame(child).unwrap();
        assert!(
            app.run_until(crate::WAIT, || {
                ui.drain_messages(|channel, raw| {
                    let msg = json::parse(raw).unwrap();
                    if channel == "probe" {
                        if step == "name" {
                            assert_eq!(msg.get("value").unwrap().as_str(), Some("Travel"));
                        }
                        let coord = |key| msg.get(key).unwrap().as_f64().unwrap();
                        point = Some((coord("x"), coord("y")));
                        done = true;
                        return;
                    }
                    let action = msg
                        .get("action")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default();
                    assert_ne!(action, "reportChromeError", "{raw}");
                    if step == "ready" && action == "chromeVisualReady" {
                        done = true;
                    }
                    if ui::handles(action, channel == "core") {
                        let reply = core.dispatch(Some(1), Ok(msg));
                        if reply.starts_with(br#"{"event":"#) {
                            ui.call_global(
                                0,
                                "__lilo.receive",
                                std::str::from_utf8(&reply).unwrap(),
                            )
                            .unwrap();
                            done |=
                                step == "save" && reply.starts_with(br#"{"event":"spaceUpdated","#);
                        }
                    }
                })
                .unwrap();
                done
            }),
            "settings stalled at {step}"
        );
        point
    };
    let locate = |step: &str| -> Result<_> {
        ui.call_global(0, "locate", &format!(r#""{step}""#))?;
        Ok(wait(step).unwrap())
    };
    let click = |step, text: &str| -> Result<()> {
        let (x, y) = locate(step)?;
        win.dispatch_ui_mouse_click(child, x, y)?;
        for c in text.chars() {
            win.dispatch_ui_key_text(child, 0, &c.to_string())?;
        }
        Ok(())
    };
    let search = || -> Result<()> {
        ui.call_global(0, "__lilo.receive", r#"{"event":"openSettings"}"#)?;
        click("search", "Travel")
    };
    wait("ready");
    search()?;
    click("edit", "")?;
    click("name", "z")?;
    win.dispatch_ui_key_text(child, 36, "\r")?;
    wait("save");
    search()?;
    locate("saved")?;
    win.unmount(child)?;
    drop(core);
    lilo_store::drain();
    let core = Core::open(dir, |_| {})?;
    core.restore_window(1)?;
    core.with_tabs(|tabs| {
        assert_eq!(tabs.shown_space(1), Some(1));
        assert!(
            tabs.spaces()
                .any(|(id, space)| id != 1 && space.props.name.as_ref() == "Travelz")
        );
    });
    Ok(())
}
