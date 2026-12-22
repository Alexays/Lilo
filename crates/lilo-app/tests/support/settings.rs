//! What a page gets under the settings that decide for it, and the one which leaves a single window.
use super::{
    Browser, Result, WAIT, WindowApp,
    desk::{self, Desk, text},
    tools::ask,
};
use std::time::Duration;
use stitch_sdk::Context;

/// Has the scheme it shows for a title, kept up to date.
const SCHEME: &str = "<!doctype html><title></title><script>
const dark = matchMedia('(prefers-color-scheme: dark)');
(dark.onchange = () => document.title = dark.matches ? 'dark' : 'light')()</script>";

/// Tells in its title how a sound, which holds only silence, starts without a gesture.
const SOUND: &str = "<!doctype html><title>Sound</title><script>
new Audio('/silence.wav').play().then(() => document.title = 'plays', e => document.title = e.name);</script>";
/// Tells what the page may ask for, without a gesture.
const ASKS: &str = "<!doctype html><title>Asks</title><script>
const place = new Promise(done => navigator.geolocation.getCurrentPosition(() => done('found'), e => done(e.code)));
const media = navigator.mediaDevices.getUserMedia({ audio: true }).then(() => 'heard', e => e.name);
const news = navigator.permissions.query({ name: 'notifications' }).then(s => s.state);
Promise.all([place, media, news]).then(all => document.title = all.join(' '));</script>";
/// Asks for the place alone.
const PLACE: &str = "<!doctype html><title>Place</title><script>
navigator.geolocation.getCurrentPosition(() => document.title = 'found', e => document.title = 'refused ' + e.code);</script>";
const TEXT: &str =
    "<!doctype html><title>Text</title><p style='font-size:6px;line-height:1'>small</p><script>
document.title = document.querySelector('p').offsetHeight + ' ' + devicePixelRatio;</script>";

fn silence() -> Vec<u8> {
    const LENGTH: u32 = 8000;
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + LENGTH).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend(LENGTH.to_le_bytes());
    wav.extend(LENGTH.to_le_bytes());
    wav.extend(b"\x01\0\x08\0data");
    wav.extend(LENGTH.to_le_bytes());
    wav.resize(wav.len() + LENGTH as usize, 0x80);
    wav
}

pub fn exercise(b: &Browser, app: &WindowApp) -> Result<()> {
    let context = Context::new()?;
    let desk = Desk::new(b, app, &context)?;
    let url = desk::serve(|request| match request.split(' ').nth(1)? {
        "/sound" => Some(("text/html", SOUND.into())),
        "/silence.wav" => Some(("audio/wav", silence())),
        "/asks" => Some(("text/html", ASKS.into())),
        "/place" => Some(("text/html", PLACE.into())),
        "/gpc" => {
            let header = request.to_ascii_lowercase().contains("\r\nsec-gpc: 1\r\n");
            let page = format!(
                "<!doctype html><title>Control</title><script>document.title = '{header} ' + !!navigator.globalPrivacyControl</script>"
            );
            Some(("text/html", page.into()))
        }
        "/scheme" => Some(("text/html", SCHEME.into())),
        "/text" => Some(("text/html", TEXT.into())),
        _ => None,
    })?;
    let open = |path: &str, title: &str| {
        desk.open(&format!("{url}{path}"), title)?;
        desk.run("closeTab", "null")
    };

    for (policy, starts) in [
        ("audio", "NotAllowedError"),
        ("none", "plays"),
        ("all", "NotAllowedError"),
    ] {
        desk.set("autoplayPolicy", policy);
        open("sound", starts)?;
    }
    desk.set("autoplayPolicy", "audio");

    let defaults = [
        "permissionDefault.location",
        "permissionDefault.media",
        "permissionDefault.notifications",
    ];
    for key in defaults {
        desk.set(key, "block");
    }
    desk.forget("permissionRequest");
    open("asks", "1 NotAllowedError denied")?;
    assert!(
        !desk.heard("permissionRequest"),
        "asked for what is blocked"
    );
    for key in defaults {
        desk.set(key, "ask");
    }
    desk.run("createTab", &format!(r#"{{"url":"{url}place"}}"#))?;
    let asked = desk.hears("permissionRequest", |e| text(e, "type") == "location");
    let id = text(&asked, "requestId");
    desk.run(
        "permissionResponse",
        &format!(r#"{{"requestId":"{id}","granted":false,"remember":false}}"#),
    )?;
    super::loaded(b, app, "/place", "refused 1");
    desk.run("closeTab", "null")?;

    desk.run("createTab", &format!(r#"{{"url":"{url}scheme"}}"#))?;
    for theme in ["dark", "light", "dark", "system"] {
        desk.set("theme", theme);
        if theme != "system" {
            super::loaded(b, app, "/scheme", theme);
        }
    }
    desk.run("closeTab", "null")?;

    open("gpc", "true true")?;
    desk.set("sendGPC", "false");
    open("gpc", "false false")?;
    desk.set("sendGPC", "true");

    // The height of a line, and how large a pixel of the page is drawn.
    let text = || -> Result<(u32, f64)> {
        desk.run("createTab", &format!(r#"{{"url":"{url}text"}}"#))?;
        let read = || {
            let title = b.view()?.state().ok()?.title().to_owned();
            let (height, scale) = title.split_once(' ')?;
            Some((height.parse().ok()?, scale.parse().ok()?))
        };
        assert!(app.run_until(WAIT, || read().is_some()), "no text");
        let read = read().unwrap();
        desk.run("closeTab", "null")?;
        Ok(read)
    };
    let (height, scale) = text()?;
    assert_eq!(height, 6);
    desk.set("minimumFontSize", "14");
    assert_eq!(text()?, (14, scale));
    desk.set("minimumFontSize", "0");
    desk.set("defaultZoom", "2.0");
    assert_eq!(text()?, (6, scale * 2.));
    desk.set("defaultZoom", "1.0");

    // Sixty frames, in milliseconds.
    let pace = || -> Result<f64> {
        let view = b.view().unwrap();
        let count = "(window.pace = 0, (from => { let left = 60; const next = at => {
            from ||= at; left-- ? requestAnimationFrame(next) : pace = at - from; };
            requestAnimationFrame(next); })(0))";
        ask(app, view, count)?;
        let mut taken = 0.;
        app.run_until(WAIT, || {
            taken = ask(app, view, "pace").map_or(0., |ms| ms.parse().unwrap_or_default());
            taken > 0.
        });
        Ok(taken)
    };
    let full = pace()?;
    desk.set("fullRefreshRate", "false");
    let held = pace()?;
    desk.set("fullRefreshRate", "true");
    // A screen of 60 a second tells no difference.
    assert!(held > 950., "{full} ms, then {held} ms");

    let windows = b.windows();
    let first = b.active();
    desk.set("singleWindow", "true");
    desk.run("newWindow", "null")?;
    app.run_until(Duration::from_millis(300), || false);
    assert_eq!(b.windows(), windows, "a second window with a single one");
    assert_ne!(b.active(), first);
    desk.run("closeTab", "null")?;
    desk.set("singleWindow", "false");
    Ok(())
}
