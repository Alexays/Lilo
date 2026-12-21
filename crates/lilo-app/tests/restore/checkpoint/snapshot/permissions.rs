use super::{Browser, Result, WindowApp};
use crate::{
    WAIT,
    restore::probe,
    support::{fixture, loaded},
};
use lilo_core::handler::tabs::format_id;
use stitch_sdk::{
    Context, Navigate,
    json::{self, Value},
};

pub fn check(b: &Browser<'_>, app: &WindowApp) -> Result<()> {
    let ctx = Context::new()?;
    let mut page = probe::attach(&ctx)?;
    let view = b.view().unwrap();
    let tab = format_id(b.active().unwrap());
    let url = fixture::serve(
        b"<body><script>
    navigator.permissions.query({name:'notifications'}).then(s=>document.title=s.state);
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
    let is_request =
        |msg: &Value<'_>| msg.get("event").and_then(Value::as_str) == Some("permissionRequest");
    let ask = |page: &mut stitch_sdk::ScriptedPage<'_>| -> Result<String> {
        let (w, h) = b.window().content_size();
        b.window()
            .dispatch_ui_mouse_click(b.child(), w * 0.65, h * 0.5)?;
        let mut id = None;
        assert!(
            app.run_until(WAIT, || {
                probe::drain(page, |msg| {
                    if is_request(msg) {
                        assert_eq!(msg.get("origin").and_then(Value::as_str), Some(origin));
                        assert_eq!(
                            msg.get("type").and_then(Value::as_str),
                            Some("notifications")
                        );
                        assert_eq!(msg.get("tabId").and_then(Value::as_str), Some(tab.as_str()));
                        assert!(id.is_none());
                        id = Some(msg.get("requestId").unwrap().as_str().unwrap().to_owned());
                    }
                })
                .unwrap();
                id.is_some()
            }),
            "missing permission prompt, page title {:?}",
            view.state()?.title()
        );
        Ok(id.unwrap())
    };
    let answer = |id: &str, grant: bool, remember: bool| -> Result<()> {
        let body = format!(r#"{{"requestId":"{id}","granted":{grant},"remember":{remember}}}"#);
        b.command("permissionResponse", &json::parse(&body)?)
    };
    load("one")?;
    loaded(b, app, "/one", "prompt");
    probe::drain(&mut page, |msg| assert!(!is_request(msg)))?;
    let old = ask(&mut page)?;
    load("two")?;
    loaded(b, app, "/two", "prompt");
    let mut closed = false;
    probe::drain(&mut page, |msg| {
        if msg.get("event").and_then(Value::as_str) == Some("permissionRequestClosed") {
            assert_eq!(
                msg.get("requestId").and_then(Value::as_str),
                Some(old.as_str())
            );
            closed = true;
        }
    })?;
    assert!(closed);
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
    let mut saved = false;
    probe::drain(&mut page, |msg| {
        if let Some(items) = msg.get("permissions").and_then(Value::as_array) {
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].get("origin").and_then(Value::as_str), Some(origin));
            assert_eq!(
                items[0].get("decision").and_then(Value::as_str),
                Some("allow")
            );
            saved = true;
        }
    })?;
    assert!(saved);
    let target = format!(r#"{{"url":"{url}fresh"}}"#);
    let next = json::parse(&target)?;
    b.command("createTab", &next)?;
    loaded(b, app, "/fresh", "granted");
    let revoke = format!(r#"{{"id":"notifications {origin}"}}"#);
    b.command("revokeSitePermission", &json::parse(&revoke)?)?;
    b.command("createTab", &next)?;
    loaded(b, app, "/fresh", "prompt");
    probe::drain(&mut page, |msg| assert!(!is_request(msg)))?;
    lilo_core::chrome::detach(1);
    Ok(())
}
