use super::{Result, json};
use crate::WAIT;
use lilo_core::chrome;
use std::{
    collections::VecDeque,
    ops::{Deref, DerefMut},
    path::Path,
};
use stitch_sdk::{Context, ScriptedPage, Size, app::UiPageHandle, window::WindowApp};

/// Hears the events of an open window until it is dropped, in place of its interface.
pub struct Watch<'a> {
    page: ScriptedPage<'a>,
    interface: Option<UiPageHandle>,
    /// What came with the event last waited for, and after it.
    left: VecDeque<String>,
}

impl Watch<'_> {
    /// Waits for the event `name` that `seen` accepts, after the last one waited for.
    pub fn hear(&mut self, app: &WindowApp, name: &str, seen: impl Fn(&json::Value<'_>) -> bool) {
        let arrived = app.run_until(WAIT, || {
            let left = &mut self.left;
            drain(&mut self.page, |msg| left.push_back(msg.to_string())).unwrap();
            while let Some(raw) = left.pop_front() {
                let event = json::parse(&raw).unwrap();
                if event.get("event").and_then(json::Value::as_str) == Some(name) && seen(&event) {
                    return true;
                }
            }
            false
        });
        assert!(arrived, "no {name}");
    }
}

impl<'a> Deref for Watch<'a> {
    type Target = ScriptedPage<'a>;
    fn deref(&self) -> &Self::Target {
        &self.page
    }
}

impl DerefMut for Watch<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.page
    }
}

impl Drop for Watch<'_> {
    fn drop(&mut self) {
        if let Some(interface) = self.interface {
            chrome::redirect(1, interface);
        }
    }
}

pub fn watch(context: &Context) -> Result<Watch<'_>> {
    let page = open(context)?;
    let interface = chrome::redirect(1, page.ui_handle());
    Ok(Watch {
        page,
        interface,
        left: VecDeque::new(),
    })
}

pub fn open(context: &Context) -> Result<ScriptedPage<'_>> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/restore");
    let receive =
        "window.__lilo = {receive: e => window.webkit.messageHandlers.probe.postMessage(e)};";
    let size = Size {
        width: 1,
        height: 1,
        scale: 1.0,
        insets: [0.0; 4],
    };
    Ok(context.load_script_file(
        &dir,
        "stats.html",
        &["probe"],
        &[("probe.js", receive)],
        size,
    )?)
}

pub fn drain(page: &mut ScriptedPage<'_>, mut inspect: impl FnMut(&json::Value<'_>)) -> Result<()> {
    let ui = page.ui_handle();
    ui.call_global(0, "__lilo.receive", r#"{"event":"end"}"#)?;
    page.draw_rgba(1, &mut [0; 4], 1, 1, 4)?;
    let mut end = false;
    ui.drain_messages(|_, raw| {
        let msg = json::parse(raw).unwrap();
        assert!(!end);
        if msg.get("event").and_then(json::Value::as_str) == Some("end") {
            end = true;
        } else {
            inspect(&msg);
        }
    })?;
    assert!(end);
    Ok(())
}

/// Waits for the event `name` that `seen` accepts.
pub fn wait(
    app: &WindowApp,
    page: &mut ScriptedPage<'_>,
    name: &str,
    mut seen: impl FnMut(&json::Value<'_>) -> bool,
) {
    let mut found = false;
    let arrived = app.run_until(WAIT, || {
        drain(page, |msg| {
            found |= msg.get("event").and_then(json::Value::as_str) == Some(name) && seen(msg);
        })
        .unwrap();
        found
    });
    assert!(arrived, "no {name}");
}
