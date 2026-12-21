use super::{Browser, Result, ScriptedPage, WindowApp, answer, ask, field, loaded, probe};
use crate::payload;
use stitch_sdk::json::{self, Value};

/// The decisions of the last list the chrome received.
fn decisions(page: &mut ScriptedPage<'_>) -> Result<Option<Vec<String>>> {
    let mut last = None;
    probe::drain(page, |msg| {
        if let Some(items) = msg.get("permissions").and_then(Value::as_array) {
            let decision = |item| field(item, "decision").unwrap().to_owned();
            last = Some(items.iter().map(decision).collect());
        }
    })?;
    Ok(last)
}

/// Starts with no decision for the site in the regular profile.
pub(super) fn check(
    b: &Browser<'_>,
    app: &WindowApp,
    page: &mut ScriptedPage<'_>,
    url: &str,
) -> Result<()> {
    let origin = url.trim_end_matches('/');
    let decide = |allow: bool| -> Result<()> {
        let body = format!(r#"{{"origin":"{origin}","type":"notifications","allow":{allow}}}"#);
        b.command("setSitePermission", &json::parse(&body)?)
    };
    let open = |title: &str| -> Result<()> {
        let body = format!(r#"{{"url":"{url}private"}}"#);
        b.command("createTab", &json::parse(&body)?)?;
        loaded(b, app, "/private", title);
        Ok(())
    };
    let space = || -> Result<_> {
        let body = json::parse(br#"{"name":"Temporary","isPrivate":true}"#)?;
        b.command("createSpace", &body)?;
        Ok(b.private_space().unwrap())
    };
    decide(true)?;
    let first = space()?;
    assert_eq!(decisions(page)?, Some(vec![]));
    open("prompt")?;
    let id = ask(b, app, page, origin)?;
    answer(b, &id, false, true)?;
    loaded(b, app, "/private", "answer:denied");
    open("denied")?;
    b.command("getSitePermissions", &Value::Null)?;
    assert_eq!(decisions(page)?, Some(vec!["deny".into()]));
    b.command("deleteSpace", &payload("id", first))?;
    assert_eq!(decisions(page)?, Some(vec!["allow".into()]));
    open("granted")?;
    decide(false)?;
    let second = space()?;
    open("denied")?;
    b.command("deleteSpace", &payload("id", second))?;
    let revoke = format!(r#"{{"id":"notifications {origin}"}}"#);
    b.command("revokeSitePermission", &json::parse(&revoke)?)
}
