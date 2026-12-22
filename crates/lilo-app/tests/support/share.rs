//! A page that asks for the screen is offered tabs, and shares the one chosen, then another in its place, until it is told to stop.
use super::{Browser, Result, WAIT, WindowApp, fixture, json};
use lilo_core::{chrome::share, handler::tabs::format_id};
use std::time::Duration;

const ASKS: &str = "<title>Call</title><body style='margin:0'><button style='width:100%;height:100vh'>Share</button><script>
document.querySelector('button').onclick = async () => {
    document.title = 'Asked';
    try {
        const stream = await navigator.mediaDevices.getDisplayMedia();
        const [track] = stream.getVideoTracks();
        track.onended = () => document.title = 'Ended';
        document.title = 'Shares ' + track.getSettings().displaySurface;
    } catch (error) {
        document.title = error.name;
    }
};</script>";

pub fn exercise(b: &Browser, app: &WindowApp) -> Result<()> {
    let send = |action: &str, payload: &str| b.command(action, &json::parse(payload)?);
    let url = fixture::serve(ASKS.as_bytes())?;
    send("createTab", &format!(r#"{{"url":"{url}"}}"#))?;
    super::loaded(b, app, "/", "Call");
    let (call, page) = (b.active().unwrap(), b.view().unwrap());
    let title = || {
        page.state()
            .map(|state| state.title().to_owned())
            .unwrap_or_default()
    };
    let click = || -> Result<()> {
        let (width, height) = b.window().content_size();
        b.window()
            .dispatch_ui_mouse_click(b.child(), width / 2., height / 2.)?;
        Ok(())
    };

    // The picker opens on the likeliest tab, which Enter shares, and Escape refuses the page.
    let picker = |code, key: &str, then: &str| -> Result<()> {
        click()?;
        assert!(app.run_until(WAIT, || title() == "Asked"), "{}", title());
        let done = (0..50).any(|_| {
            app.run_until(Duration::from_millis(300), || title() == then) || {
                let window = b.window();
                window.dispatch_ui_key_text(b.child(), code, key).unwrap();
                false
            }
        });
        assert!(done, "{} in place of {then}", title());
        Ok(())
    };
    picker(36, "\r", "Shares browser")?;
    let shared = share::shared();
    let [shared] = shared[..] else {
        panic!("{shared:?} are shared")
    };
    let token = format!(r#"{{"token":"{}"}}"#, format_id(call));

    // Another tab takes its place, then it comes back, from the capsule over the tab: the page's track goes on.
    send("createTab", &format!(r#"{{"url":"{url}other"}}"#))?;
    super::loaded(b, app, "/other", "Call");
    for tab in [b.active().unwrap(), shared] {
        let instead = format!(
            r#"{{"token":"{}","tabId":"{}"}}"#,
            format_id(call),
            format_id(tab)
        );
        send("shareTabInstead", &instead)?;
        assert_eq!(share::shared(), [tab]);
        app.run_until(Duration::from_millis(300), || false);
        assert_eq!(title(), "Shares browser", "the switch ended the track");
    }
    send("closeTab", "null")?;
    send("switchTab", &format!(r#"{{"id":"{}"}}"#, format_id(call)))?;
    send("stopTabShare", &token)?;
    assert!(app.run_until(WAIT, || title() == "Ended"), "{}", title());
    assert_eq!(share::shared(), []);

    picker(53, "\u{1b}", "NotAllowedError")?;
    send("closeTab", "null")?;
    Ok(())
}
