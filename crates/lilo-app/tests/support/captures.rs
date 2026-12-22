//! The captures of a page: copied, shown on a card, edited, saved or let go. The buttons are captureCard.spec.ts's.
use super::{Browser, Result, WAIT, WindowApp, desk, fixture, tools::answers};
use desk::{Desk, text};
use std::{fs, path::Path, time::Duration};
use stitch_sdk::Context;

/// Three times as high as its window, with a box of 400 by 300 in the middle of what shows.
const PAGE: &str = "<!doctype html><title>Colors</title><body style='margin:0;height:300vh;background:#fff'>
<div style='position:fixed;inset:0;margin:auto;width:400px;height:300px;background:#00f'></div></body>";

const AREA: &str = r#"{"action":"screenshotPage","payload":{"mode":"region"}}"#;
const VISIBLE: &str = r#"{"action":"screenshotPage","payload":{"mode":"viewport"}}"#;
const WHOLE: &str = r#"{"action":"screenshotPage","payload":{"mode":"full"}}"#;

/// The width and height a PNG declares.
fn size(png: &[u8]) -> (u32, u32) {
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    let side = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
    (side(16), side(20))
}

fn image(event: &stitch_sdk::json::Value<'_>, key: &str) -> Vec<u8> {
    let data = text(event, key).strip_prefix("data:image/png;base64,");
    lilo_store::import::unbase64(data.unwrap()).unwrap()
}

pub fn exercise(b: &Browser, app: &WindowApp, root: &Path) -> Result<()> {
    let context = Context::new()?;
    let desk = Desk::new(b, app, &context)?;
    let folder = root.join("captures");
    fs::create_dir(&folder)?;
    let at = |name: &str| folder.join(name).to_str().unwrap().to_owned();
    desk.set("downloadsFolder", folder.to_str().unwrap());
    desk.open(&fixture::serve(PAGE.as_bytes())?, "Colors")?;
    let view = b.view().unwrap();
    // The page starts as large as the window, until the interface gives it its place.
    let whole = b.window().content_size().0 * b.window().backing_scale();
    let placed = || {
        view.device_size()
            .is_ok_and(|size| f64::from(size.0) < whole)
    };
    assert!(app.run_until(WAIT, placed), "no place for the page");
    let (width, height) = view.device_size()?;

    // Each is on the clipboard and on a card, under a name of its own.
    let copied = |id: &str| format!(r#"{{"captureId":"{id}"}}"#);
    let take = |command: &str| {
        b.choose(command);
        let (kind, png) = desk.takes("copy");
        assert_eq!(kind, "image/png");
        let event = desk.hears("captureCopied", |_| true);
        assert_eq!(image(&event, "thumbURL"), png);
        let name = text(&event, "filename").to_owned();
        assert!(name.starts_with("screenshot-127.0.0.1-20"), "{name}");
        assert!(Path::new(&name).extension().is_some_and(|e| e == "png"));
        (text(&event, "captureId").to_owned(), name, png)
    };
    let titles = [AREA, VISIBLE, WHOLE].map(|item| b.menu_state(item).unwrap());
    assert!(titles.iter().all(|item| item.enabled));
    let titles = titles.map(|item| item.title.unwrap());
    assert_eq!(titles, ["Selected Area", "Visible Area", "Full Page"]);

    let (whole, _, png) = take(WHOLE);
    assert_eq!(size(&png), (width, height * 3));
    // The page is laid out as before once the capture is over.
    let tall = (f64::from(height) / b.window().backing_scale()).to_string();
    answers(app, view, "innerHeight", &tall)?;
    let (shown, name, png) = take(VISIBLE);
    assert_eq!(size(&png), (width, height));

    // An area: the element clicked, or nothing with Escape.
    let asking = "!!document.querySelector('lilo-region')";
    b.choose(AREA);
    answers(app, view, asking, "true")?;
    b.window().dispatch_ui_key_text(b.child(), 53, "\u{1b}")?;
    answers(app, view, asking, "false")?;
    desk.idle();
    b.choose(AREA);
    answers(app, view, asking, "true")?;
    desk.click(0.6, 0.5)?;
    let (_, area) = desk.takes("copy");
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a scale of 1 to 3"
    )]
    let scale = b.window().backing_scale() as u32;
    assert_eq!(size(&area), (400 * scale, 300 * scale));
    let element = text(&desk.hears("captureCopied", |_| true), "captureId").to_owned();

    // The card's Save, then its release: the file is the capture, and a second one replaces nothing.
    let save = |id: &str| format!(r#"{{"id":"{id}","filename":"{name}"}}"#);
    let (again, ..) = take(VISIBLE);
    for (id, saved) in [
        (&shown, name.clone()),
        (&again, name.replace(".png", " (2).png")),
    ] {
        desk.run("screenshot.saveDefault", &save(id))?;
        let event = desk.hears("screenshotSaved", |_| true);
        assert_eq!(text(&event, "path"), at(&saved));
        assert_eq!(fs::read(at(&saved))?, png);
        desk.run("releaseCapture", &copied(id))?;
        desk.run("editCapture", &copied(id))?;
        desk.hears("screenshotError", |e| {
            text(e, "message") == "The screenshot is no longer available."
        });
    }

    // The editor takes the capture over from its card.
    desk.run("editCapture", &copied(&element))?;
    let edited = desk.hears("screenshotCaptured", |_| true);
    assert_eq!(image(&edited, "url"), area);
    let id = text(&edited, "id").to_owned();
    desk.run("releaseCapture", &copied(&element))?;
    // Its Save As keeps what it drew; a panel given up leaves the capture in it.
    let drawn = |name: &str| {
        let data = "data:image/png;base64,iVBORw0KGgo=";
        format!(r#"{{"id":"{id}","filename":"{name}","dataURL":"{data}"}}"#)
    };
    desk.pick(None);
    desk.run("screenshot.saveAs", &drawn("../drawn.png"))?;
    assert_eq!(desk.takes("save").0, "drawn.png");
    assert!(!desk.heard("screenshotSaved"));
    desk.pick(Some(&at("kept.png")));
    desk.run("screenshot.saveAs", &drawn("drawn.png"))?;
    desk.takes("save");
    desk.hears("screenshotSaved", |e| text(e, "path") == at("kept.png"));
    assert_eq!(fs::read(at("kept.png"))?, b"\x89PNG\r\n\x1a\n");
    desk.run(
        "screenshot.saveDefault",
        &format!(r#"{{"id":"{id}","dataURL":"broken"}}"#),
    )?;
    desk.hears("screenshotError", |e| {
        text(e, "message") == "Could not decode the edited screenshot."
    });
    desk.run("screenshot.copy", &format!(r#"{{"id":"{id}"}}"#))?;
    assert_eq!(desk.takes("copy").1, area);
    desk.run("screenshot.copy", &format!(r#"{{"id":"{id}"}}"#))?;
    desk.hears("screenshotError", |_| true);

    desk.run("editCapture", &copied(&whole))?;
    let edited = desk.hears("screenshotCaptured", |_| true);
    let id = format!(r#"{{"id":"{}"}}"#, text(&edited, "id"));
    desk.run("screenshot.cancel", &id)?;
    desk.run("screenshot.copy", &id)?;
    desk.hears("screenshotError", |_| true);

    // The color picked anywhere on screen, or none.
    desk.pick(Some("a color"));
    desk.run("sampleScreenColor", "null")?;
    desk.hears("screenColorSampled", |e| text(e, "color") == "#017fff");
    desk.pick(None);
    desk.run("sampleScreenColor", "null")?;
    desk.hears("screenColorSampled", |e| e.get("color").is_none());
    desk.idle();
    desk.run("closeTab", "null")?;
    assert!(app.run_until(WAIT, || view.state().is_err()));
    app.run_until(Duration::from_millis(100), || false);
    Ok(())
}
