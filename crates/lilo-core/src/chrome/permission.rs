use super::{WINDOWS, send};
use crate::handler::{Core, tabs::format_id};
use lilo_store::tabs::Id;
use std::cell::Cell;
use stitch_embed::{STITCH_EVENT_PERMISSION, StitchStatus};
use stitch_sdk::{
    Decision, HostEvent, PageState, ProfileHandle, ReplyHandle, ViewHandle,
    json::{self, Value},
};

thread_local! { static NEXT: Cell<u64> = const { Cell::new(1) }; }

pub(super) struct Prompt {
    id: u64,
    profile: u64,
    view: ViewHandle,
    document: u64,
    origin: String,
    kind: &'static str,
    reply: ReplyHandle,
}

const fn decision(allow: bool) -> Decision {
    if allow {
        Decision::Allow
    } else {
        Decision::Deny
    }
}

const KINDS: &[(&str, &str)] = &[
    ("geolocation", "location"),
    ("notifications", "notifications"),
    ("camera", "camera"),
    ("microphone", "microphone"),
    ("clipboard-read", "clipboard"),
];

fn kind(name: &str) -> Option<&'static str> {
    KINDS
        .iter()
        .find_map(|&(engine, ui)| (engine == name).then_some(ui))
}

pub(crate) fn changed(profile: u64, origin: &str, kind: &str, allow: Option<bool>) {
    if profile == 0 {
        return;
    }
    let Some(&(name, _)) = KINDS.iter().find(|(_, ui)| *ui == kind) else {
        return;
    };
    dismiss(|p| p.profile == profile && p.origin == origin && p.kind == kind);
    let _ = ProfileHandle::from_raw(profile).update_permission(
        origin,
        name,
        allow.map_or(Decision::Default, decision),
    );
}

pub(crate) fn cancel(view: ViewHandle, current: Option<u64>) {
    dismiss(|p| p.view == view && Some(p.document) != current);
}

fn dismiss(matches: impl Fn(&Prompt) -> bool) {
    let _ = WINDOWS.try_with(|windows| {
        for window in windows.borrow_mut().values_mut() {
            window.prompts.retain(|p| {
                if !matches(p) {
                    return true;
                }
                super::deliver(
                    window.page,
                    &format!(
                        r#"{{"event":"permissionRequestClosed","requestId":"{}"}}"#,
                        p.id
                    ),
                );
                false
            });
        }
    });
}

pub(crate) fn receive(
    core: &Core,
    tab: Id,
    view: ViewHandle,
    state: &PageState,
    events: &mut [HostEvent],
) {
    let document = state.paint_timing().navigation_start_ns;
    cancel(view, Some(document));
    for event in events
        .iter_mut()
        .filter(|e| e.kind == STITCH_EVENT_PERMISSION)
    {
        let Some(reply) = event.reply.take() else {
            continue;
        };
        let Some(kind) = kind(&event.name) else {
            continue;
        };
        let window = core.with_tabs(|tabs| {
            let space = tabs.node(tab)?.space;
            if tabs.space(space)?.props.private {
                return None;
            }
            tabs.shown()
                .find_map(|(window, shown)| (shown == space).then_some(window))
        });
        let Some(window) = window else { continue };
        // The engine supplies the serialized top-level origin, including nonstandard ports.
        let origin = std::mem::take(&mut event.text);
        if !origin.starts_with("https://") && !origin.starts_with("http://") {
            continue;
        }
        if !event.url.is_empty() && event.url != origin {
            continue;
        }
        let stored = core.permission(&origin, kind);
        // A query has an empty URL. Only a request can ask the user.
        if event.url.is_empty() || stored.is_some() {
            let _ = reply.answer(stored.map_or(Decision::Default, decision), "", "");
            continue;
        }
        let id = NEXT.with(|next| next.replace(next.get() + 1));
        let tab = format_id(tab);
        let mut msg = format!(r#"{{"event":"permissionRequest","requestId":"{id}","tabId":"{tab}","type":"{kind}","origin":"#).into_bytes();
        json::string(&mut msg, &origin);
        msg.push(b'}');
        WINDOWS.with_borrow_mut(|windows| {
            if let Some(window) = windows.get_mut(&window) {
                window.prompts.push(Prompt {
                    id,
                    profile: core.permission_profile(),
                    view,
                    document,
                    origin,
                    kind,
                    reply,
                });
            }
        });
        send(window, &msg);
    }
}

pub fn respond(core: &Core, window: u64, view: Option<ViewHandle>, payload: &Value<'_>) {
    let (Some(Value::Bool(granted)), Some(id)) = (
        payload.get("granted"),
        payload
            .get("requestId")
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<u64>().ok()),
    ) else {
        return;
    };
    let pending = WINDOWS.with_borrow_mut(|windows| {
        let prompts = &mut windows.get_mut(&window)?.prompts;
        let at = prompts
            .iter()
            .position(|p| p.id == id && Some(p.view) == view)?;
        Some(prompts.swap_remove(at))
    });
    let Some(p) = pending else { return };
    if !p
        .view
        .state()
        .is_ok_and(|s| s.paint_timing().navigation_start_ns == p.document)
    {
        return;
    }
    if p.reply.answer(decision(*granted), "", "") == StitchStatus::Ok
        && matches!(payload.get("remember"), None | Some(Value::Bool(true)))
    {
        core.remember_permission(&p.origin, p.kind, *granted);
    }
}

#[test]
fn prompts_only_cover_the_access_described_by_the_drawer() {
    assert_eq!(kind("geolocation"), Some("location"));
    assert_eq!(kind("clipboard-read"), Some("clipboard"));
    assert_eq!(kind("clipboard-write"), None);
    assert_eq!(kind("midi"), None);
}
