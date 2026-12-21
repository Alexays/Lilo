use lilo_app::Result;
use stitch_sdk::{
    app::UiPageHandle,
    json,
    window::{ChildId, Window, WindowApp},
};

pub const PROBE: &str = concat!(
    include_str!("../editor.js"),
    include_str!("links.js"),
    r#"
window.inspectRemoval = closing => {
  if (!closing) window.beforeRemoval = document.activeElement;
  requestAnimationFrame(function inspect() {
    const modal = document.querySelector("dialog[data-modal=confirm-modal]");
    if (closing ? modal : !modal) return requestAnimationFrame(inspect);
    const data = closing ? {restored: document.activeElement === window.beforeRemoval} : {
      cancel: document.activeElement === modal.querySelector("button"),
      title: document.getElementById(modal.getAttribute("aria-labelledby"))?.textContent
    };
    window.webkit.messageHandlers.probe.postMessage(data);
  });
};
"#
);

pub fn check(app: &WindowApp, win: &Window, child: ChildId, ui: UiPageHandle) -> Result<()> {
    let wait = |step: &str| {
        let mut done = false;
        win.request_child_frame(child).unwrap();
        assert!(
            app.run_until(crate::WAIT, || {
                ui.drain_messages(|channel, raw| {
                    let msg = json::parse(raw).unwrap();
                    let action = msg.get("action").and_then(json::Value::as_str);
                    assert_ne!(action, Some("reportChromeError"), "{raw}");
                    if action == Some("deleteTabFolder") {
                        assert_eq!(step, "escape");
                        let data = msg.get("payload").unwrap();
                        assert_eq!(data.get("confirmed"), Some(&json::Value::Bool(false)));
                        assert_eq!(data.get("requestId").unwrap().as_str(), Some("7"));
                        done = true;
                    } else if channel == "probe" {
                        if step == "open" {
                            assert_eq!(
                                msg.get("title").unwrap().as_str(),
                                Some("Delete Travel and its 2 tabs?")
                            );
                            assert_eq!(msg.get("cancel"), Some(&json::Value::Bool(true)));
                        } else {
                            assert_eq!(msg.get("restored"), Some(&json::Value::Bool(true)));
                        }
                        done = true;
                    }
                })
                .unwrap();
                done
            }),
            "folder confirmation stalled at {step}"
        );
    };
    ui.call_global(0, "inspectRemoval", "false")?;
    ui.call_global(0, "__lilo.receive", r#"{"event":"confirmFolderRemoval","name":"Travel","id":"folder","count":2,"requestId":"7","split":false}"#)?;
    wait("open");
    win.dispatch_ui_key_text(child, 53, "\u{1b}")?;
    wait("escape");
    ui.call_global(0, "inspectRemoval", "true")?;
    wait("closed");
    Ok(())
}
