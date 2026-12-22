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
    let shared = b.active().unwrap();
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

    // The first request of the run is number 1. An answer that comes before it is left aside.
    click()?;
    let choice = format!(
        r#"{{"requestId":"1","choice":"tab","tabId":"{}"}}"#,
        format_id(shared)
    );
    let shares = app.run_until(WAIT, || {
        send("tabShare.resolve", &choice).unwrap();
        title() == "Shares browser"
    });
    assert!(shares, "{}", title());
    assert_eq!(share::shared(), [shared]);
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

    // A picker closed without a choice refuses the page.
    click()?;
    let refused = app.run_until(WAIT, || {
        let none = r#"{"requestId":"2","choice":"cancel"}"#;
        send("tabShare.resolve", none).unwrap();
        title() == "NotAllowedError"
    });
    assert!(refused, "{}", title());
    send("closeTab", "null")?;
    Ok(())
}
