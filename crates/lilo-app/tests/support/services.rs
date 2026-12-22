use super::{Browser, Result, Value, WAIT, WindowApp, desk::Desk, fixture, json, loaded};
use crate::restore::probe;
use lilo_core::handler::tabs::format_id;
use std::{
    cell::RefCell,
    time::{Duration, SystemTime},
};
use stitch_sdk::{
    Context,
    window::{CalendarEvent, ScriptCall, ScriptValue, ScriptVerb},
};

type Hears<'a> = &'a dyn Fn(&str, &dyn Fn(&Value<'_>) -> bool);

fn text(value: &str) -> ScriptValue {
    ScriptValue::Text(value.into())
}

/// What a script lists, opens, moves and closes. A private space shows it nothing.
fn scripts(b: &Browser, app: &WindowApp, hears: Hears<'_>) -> Result<()> {
    let ask = |item: Option<&str>, verb| b.script(&ScriptCall { item, verb });
    let tabs = || match ask(None, ScriptVerb::Get("scriptTabs")) {
        Ok(ScriptValue::Items(tabs)) => tabs,
        other => panic!("{other:?}"),
    };
    let url = fixture::serve(b"<!doctype html><title>Scripted</title>")?;
    let before = tabs();
    let first = format_id(b.active().unwrap());
    let place = before.iter().position(|tab| *tab == first).unwrap() + 1;

    let properties = vec![("scriptURL".to_owned(), text(&url))];
    let made = ask(None, ScriptVerb::Make("scriptTabs", properties))?;
    let ScriptValue::Item { id, .. } = made else {
        panic!("{made:?}");
    };
    assert_eq!(id, format_id(b.active().unwrap()));
    assert_eq!(tabs().len(), before.len() + 1);
    loaded(b, app, "/", "Scripted");
    let tab = |key| ask(Some(&id), ScriptVerb::Get(key));
    assert_eq!(tab("uniqueID")?, text(&id));
    assert_eq!(tab("scriptURL")?, text(&url));
    assert_eq!(tab("scriptTitle")?, text("Scripted"));
    assert_eq!(tab("scriptLoading")?, ScriptValue::Bool(false));
    let next = text(&format!("{url}next"));
    ask(Some(&id), ScriptVerb::Set("scriptURL", next))?;
    loaded(b, app, "/next", "Scripted");
    for (verb, path) in [
        ("go back", "/"),
        ("go forward", "/next"),
        ("reload", "/next"),
    ] {
        ask(Some(&id), ScriptVerb::Run(verb, Vec::new()))?;
        loaded(b, app, path, "Scripted");
    }
    let refused = ScriptVerb::Set("scriptURL", text("javascript:alert(1)"));
    assert!(ask(Some(&id), refused).is_err());

    let place = ScriptValue::Number(f64::from(u32::try_from(place)?));
    ask(None, ScriptVerb::Set("scriptActiveTabIndex", place.clone()))?;
    assert_eq!(format_id(b.active().unwrap()), first);
    assert_eq!(ask(None, ScriptVerb::Get("scriptActiveTabIndex"))?, place);
    ask(Some(&id), ScriptVerb::Run("close", Vec::new()))?;
    assert_eq!(tabs(), before);
    assert!(ask(Some(&id), ScriptVerb::Get("scriptURL")).is_err());

    b.choose("newPrivateSpace");
    assert_eq!(tabs(), Vec::<String>::new());
    assert!(ask(Some(&first), ScriptVerb::Get("scriptURL")).is_err());
    assert_eq!(ask(None, ScriptVerb::Get("scriptSpaceName"))?, text(""));
    let space = RefCell::new(String::new());
    hears("spaceCreated", &|e| {
        let id = e.get("id").and_then(Value::as_str).unwrap();
        id.clone_into(&mut space.borrow_mut());
        true
    });
    for (action, id) in [("deleteSpace", &*space.borrow()), ("switchTab", &first)] {
        b.command(action, &json::parse(&format!(r#"{{"id":"{id}"}}"#))?)?;
    }
    assert_eq!(tabs(), before);
    Ok(())
}

/// Turned on, the card asks for the calendars; refused, it goes back off, and the next time shows where to allow them.
fn refused_calendars(b: &Browser, app: &WindowApp, hears: Hears<'_>) {
    let desk = Desk::take(b, app);
    for (call, names) in [("calendars", ""), ("open", "Privacy_Calendars")] {
        desk.set("meetingCard", "true");
        let (what, _) = desk.takes(call);
        assert!(what.ends_with(names), "{what}");
        hears("settingsLoaded", &|e| {
            let card = e.get("settings").and_then(|all| all.get("meetingCard"));
            card.and_then(Value::as_str) == Some("false")
        });
    }
}

/// Closed with agents let in, the last window leaves the Dock but not the machine, and comes back from the menu bar.
fn background(b: &Browser, app: &WindowApp) -> Result<()> {
    let desk = Desk::take(b, app);
    desk.set("agentControlEnabled", "true");
    desk.set("agentBackgroundHost", "true");
    desk.docked();
    let (tab, windows) = (b.active(), b.windows());
    desk.run("closeWindow", "null")?;
    assert!(app.run_until(WAIT, || desk.docked() == [false]));
    desk.choose_status("showLilo");
    assert!(app.run_until(WAIT, || desk.docked() == [true]));
    assert_eq!((b.active(), b.windows()), (tab, windows));
    desk.set("agentBackgroundHost", "false");
    desk.set("agentControlEnabled", "false");
    Ok(())
}

/// Scripts, the card of a meeting and the devices of a desk, on invented events and with both settings off: neither the
/// calendars nor the devices of this machine are read.
pub fn exercise(b: &Browser, app: &WindowApp) -> Result<()> {
    let context = Context::new()?;
    let observer = RefCell::new(probe::watch(&context)?);
    let hears = |name: &str, holds: &dyn Fn(&Value<'_>) -> bool| {
        probe::wait(app, &mut observer.borrow_mut(), name, holds);
    };
    scripts(b, app, &hears)?;
    b.command("getDeviceSetup", &Value::Null)?;
    b.command("forgetDeviceSetup", &Value::Null)?;
    hears("deviceSetupLoaded", &|e| {
        e.get("label").and_then(Value::as_str) == Some("") && e.get("camera").is_none()
    });

    let start = SystemTime::now() + Duration::from_mins(2);
    let meeting = |name: &str, minutes| {
        let start = start + Duration::from_mins(minutes);
        CalendarEvent {
            id: name.into(),
            title: name.into(),
            start,
            end: start + Duration::from_mins(30),
            all_day: false,
            url: Some(format!("https://127.0.0.1:9/{name}")),
            location: None,
            notes: None,
            canceled: false,
            declined: false,
        }
    };
    let id = RefCell::new(String::new());
    let shows = |name: Option<&str>| {
        hears("meetingChanged", &|e| {
            let shown = e.get("meeting").unwrap();
            let text = |key| shown.get(key).and_then(Value::as_str);
            text("id")
                .unwrap_or_default()
                .clone_into(&mut id.borrow_mut());
            text("title") == name
        });
    };
    let answer = |action| {
        let payload = format!(r#"{{"id":"{}"}}"#, id.borrow());
        b.command(action, &json::parse(&payload)?)
    };
    b.meet(&[meeting("standup", 0), meeting("review", 1)]);
    shows(Some("standup"));
    let tab = b.active();
    answer("dismissMeeting")?;
    shows(Some("review"));
    assert_eq!(b.active(), tab, "a dismissal opens nothing");
    answer("joinMeeting")?;
    shows(None);
    assert_ne!(b.active(), tab);
    let joined = format_id(b.active().unwrap());
    let address = || {
        let verb = ScriptVerb::Get("scriptURL");
        b.script(&ScriptCall {
            item: Some(&joined),
            verb,
        })
    };
    let opened = Ok(text("https://127.0.0.1:9/review"));
    assert!(
        app.run_until(WAIT, || address() == opened),
        "{:?}",
        address()
    );
    b.command("closeTab", &Value::Null)?;
    refused_calendars(b, app, &hears);
    background(b, app)
}
