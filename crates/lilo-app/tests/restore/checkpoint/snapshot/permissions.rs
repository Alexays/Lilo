mod private;
use super::{Browser, Result, WindowApp};
use crate::{
    WAIT,
    restore::probe,
    support::{fixture, loaded},
};
use lilo_core::handler::tabs::format_id;
use stitch_sdk::{
    Context, Navigate, ScriptedPage,
    json::{self, Value},
};

fn field<'a>(msg: &'a Value<'_>, key: &str) -> Option<&'a str> {
    msg.get(key).and_then(Value::as_str)
}

fn is_request(msg: &Value<'_>) -> bool {
    field(msg, "event") == Some("permissionRequest")
}

/// Clicks the page and returns the id of the one prompt it raises.
fn ask(
    b: &Browser<'_>,
    app: &WindowApp,
    page: &mut ScriptedPage<'_>,
    origin: &str,
) -> Result<String> {
    let tab = format_id(b.active().unwrap());
    let (w, h) = b.window().content_size();
    b.window()
        .dispatch_ui_mouse_click(b.child(), w * 0.65, h * 0.5)?;
    let mut id = None;
    assert!(
        app.run_until(WAIT, || {
            probe::drain(page, |msg| {
                if is_request(msg) {
                    assert_eq!(field(msg, "origin"), Some(origin));
                    assert_eq!(field(msg, "type"), Some("notifications"));
                    assert_eq!(field(msg, "tabId"), Some(tab.as_str()));
                    assert!(id.is_none());
                    id = field(msg, "requestId").map(str::to_owned);
                }
            })
            .unwrap();
            id.is_some()
        }),
        "missing permission prompt, page title {:?}",
        b.view().unwrap().state()?.title()
    );
    Ok(id.unwrap())
}

fn answer(b: &Browser<'_>, id: &str, grant: bool, remember: bool) -> Result<()> {
    let body = format!(r#"{{"requestId":"{id}","granted":{grant},"remember":{remember}}}"#);
    b.command("permissionResponse", &json::parse(&body)?)
}

pub fn check(b: &Browser<'_>, app: &WindowApp) -> Result<()> {
    let ctx = Context::new()?;
    let mut page = probe::attach(&ctx)?;
    let view = b.view().unwrap();
    let url = fixture::serve(
        b"<body><script>
    navigator.permissions.query({name:'notifications'}).then(s=>{
        document.title=s.state;
        if(location.pathname==='/fresh')s.onchange=()=>document.title='live:'+s.state;
    });
    onclick=()=>Notification.requestPermission().then(s=>document.title='answer:'+s);
    </script>",
    )?;
    let origin = url.trim_end_matches('/');
    let load = |path: &str| {
        view.navigate(Navigate::Load {
            url: &format!("{url}{path}"),
            replace: false,
        })
    };
    let ask = |page: &mut ScriptedPage<'_>| ask(b, app, page, origin);
    let answer = |id: &str, grant, remember| answer(b, id, grant, remember);
    load("one")?;
    loaded(b, app, "/one", "prompt");
    probe::drain(&mut page, |msg| assert!(!is_request(msg)))?;
    let old = ask(&mut page)?;
    load("two")?;
    loaded(b, app, "/two", "prompt");
    let mut closed = None;
    probe::drain(&mut page, |msg| {
        if field(msg, "event") == Some("permissionRequestClosed") {
            closed = field(msg, "requestId").map(str::to_owned);
        }
    })?;
    assert_eq!(closed.as_deref(), Some(old.as_str()));
    answer(&old, true, true)?;
    let id = ask(&mut page)?;
    answer(&id, false, false)?;
    loaded(b, app, "/two", "answer:denied");
    load("three")?;
    loaded(b, app, "/three", "prompt");
    let id = ask(&mut page)?;
    answer(&id, true, true)?;
    loaded(b, app, "/three", "answer:granted");
    answer(&id, false, true)?;
    b.command("getSitePermissions", &Value::Null)?;
    let mut saved = None;
    probe::drain(&mut page, |msg| {
        if let Some(items) = msg.get("permissions").and_then(Value::as_array) {
            assert_eq!(items.len(), 1);
            let item = &items[0];
            assert_eq!(field(item, "origin"), Some(origin));
            saved = field(item, "decision").map(str::to_owned);
        }
    })?;
    assert_eq!(saved.as_deref(), Some("allow"));
    let target = format!(r#"{{"url":"{url}fresh"}}"#);
    let next = json::parse(&target)?;
    b.command("createTab", &next)?;
    loaded(b, app, "/fresh", "granted");
    let revoke = format!(r#"{{"id":"notifications {origin}"}}"#);
    b.command("revokeSitePermission", &json::parse(&revoke)?)?;
    loaded(b, app, "/fresh", "live:prompt");
    b.command("createTab", &next)?;
    loaded(b, app, "/fresh", "prompt");
    probe::drain(&mut page, |msg| assert!(!is_request(msg)))?;
    private::check(b, app, &mut page, &url)?;
    lilo_core::chrome::detach(1);
    Ok(())
}
