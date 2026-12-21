use super::{Browser, Result, Value, WindowApp, loaded};
use crate::restore::probe;
use lilo_core::handler::tabs::format_id;
use stitch_sdk::{Context, Navigate};

pub fn check(b: &Browser<'_>, app: &WindowApp) -> Result<()> {
    let ctx = Context::new()?;
    let mut page = probe::attach(&ctx)?;
    let id = format_id(b.active().unwrap());
    let view = b.view().unwrap();
    let mut seq = 0;
    let mut expect = |fields: &[(&str, bool)]| -> Result<()> {
        let mut got = std::collections::BTreeMap::new();
        probe::drain(&mut page, |msg| {
            if msg.get("event").and_then(Value::as_str) != Some("browserStatePatch") {
                return;
            }
            seq += 1;
            assert_eq!(msg.get("stateSeq").and_then(Value::as_i64), Some(seq));
            for op in msg.get("operations").and_then(Value::as_array).unwrap() {
                let Some(tab) = op.get("tab") else { continue };
                if tab.get("id").and_then(Value::as_str) == Some(&id) {
                    for &(key, _) in fields {
                        if let Some(value) = tab.get(key) {
                            got.insert(key, value.truthy());
                        }
                    }
                }
            }
        })?;
        for &(key, value) in fields {
            assert_eq!(
                got.get(key),
                Some(&value),
                "missing or stale {key} in {got:?}"
            );
        }
        Ok(())
    };
    for (command, suffix, back) in [
        ("goForward", "/destination", true),
        ("goBack", "/entry", false),
    ] {
        b.command(command, &Value::Null)?;
        loaded(b, app, suffix, "Loaded");
        expect(&[("canGoBack", back), ("canGoForward", !back)])?;
    }
    let fragment = format!("{}#section", view.state()?.url());
    view.navigate(Navigate::Load {
        url: &fragment,
        replace: false,
    })?;
    loaded(b, app, "#section", "Loaded");
    expect(&[("canGoBack", true), ("canGoForward", false)])?;
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let waiting = format!("http://{}/waiting", listener.local_addr()?);
    view.navigate(Navigate::Load {
        url: &waiting,
        replace: false,
    })?;
    assert!(app.run_until(crate::WAIT, || view.state().is_ok_and(|s| s.loading())));
    expect(&[("isLoading", true)])?;
    b.command("stopLoading", &Value::Null)?;
    assert!(app.run_until(crate::WAIT, || view.state().is_ok_and(|s| !s.loading())));
    expect(&[("isLoading", false)])?;
    lilo_core::chrome::detach(1);
    Ok(())
}
