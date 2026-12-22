//! Screen shares: what a page that asks for one is offered, what the user picks and which page shares what. A page names
//! nothing itself, and one whose asking is never answered is refused.
use super::{displaying, send};
use crate::{
    handler::{
        Core, media,
        tabs::{format_id, parse_id},
    },
    page,
};
use lilo_store::{import::host, tabs::Id};
use std::{
    cell::{Cell, RefCell},
    fmt::Write as _,
};
use stitch_embed::{
    STITCH_DISPLAY_AUDIO, STITCH_DISPLAY_EXCLUDE_MONITORS, STITCH_DISPLAY_PREFER_CURRENT_TAB,
    STITCH_DISPLAY_SELF_BROWSER, STITCH_DISPLAY_SYSTEM_AUDIO, STITCH_EVENT_DISPLAY_MEDIA,
    STITCH_EVENT_FOCUS_SHARED, STITCH_EVENT_SHARE_ENDED, STITCH_SURFACE_BROWSER,
    STITCH_SURFACE_MONITOR, STITCH_SURFACE_WINDOW, StitchStatus,
};
use stitch_sdk::{
    DisplaySource, HostEvent, PageState, ReplyHandle, ViewHandle,
    json::{self, Value},
};

/// The tabs offered first.
const SUGGESTED: usize = 4;
/// Whether the sound goes with a screen, as last chosen.
const SOUND: &str = "tabShareSystemAudio";

/// The page that shares or asks to: its tab, its view and its document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sharer {
    tab: Id,
    view: ViewHandle,
    document: u64,
}

/// A page that waits for the user's choice.
#[derive(Debug)]
pub struct Pick {
    id: u64,
    window: u64,
    page: Sharer,
    offered: Vec<Id>,
    /// `STITCH_DISPLAY_*`.
    options: u32,
    reply: ReplyHandle,
}

/// What a page shares: a source by its `STITCH_SURFACE_*` and its key there.
#[derive(Debug, PartialEq, Eq)]
struct Share {
    page: Sharer,
    surface: u32,
    key: u64,
}

/// What the app does for shares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    /// Other tabs are shared than before: they go on out of sight.
    Changed,
    /// The page lets the tab it shares come forward.
    Forward(Id),
}

thread_local! {
    static NEXT: Cell<u64> = const { Cell::new(1) };
    static PICKS: RefCell<Vec<Pick>> = RefCell::default();
    static SHARES: RefCell<Vec<Share>> = RefCell::default();
    static TELL: Cell<fn(News)> = const { Cell::new(drop) };
}

/// Hands `tell` the news of this thread's shares.
pub fn on_news(tell: fn(News)) {
    TELL.set(tell);
}

/// Takes the events that are for `receive`: the engine shares the whole screen for one left to it.
pub(crate) fn take(events: &mut Vec<HostEvent>) -> Vec<HostEvent> {
    let ours = |event: &mut HostEvent| {
        matches!(
            event.kind,
            STITCH_EVENT_DISPLAY_MEDIA | STITCH_EVENT_FOCUS_SHARED | STITCH_EVENT_SHARE_ENDED
        )
    };
    events.extract_if(.., ours).collect()
}

/// Ends what `view` waits for and shares, but for its document `current`.
pub(crate) fn cancel(view: ViewHandle, current: Option<u64>) {
    let gone = |page: &Sharer| page.view == view && Some(page.document) != current;
    let picks: Vec<Pick> = PICKS
        .try_with(|picks| {
            let gone = |pick: &mut Pick| gone(&pick.page);
            picks.borrow_mut().extract_if(.., gone).collect()
        })
        .unwrap_or_default();
    for pick in picks {
        let id = pick.id;
        let event = format!(r#"{{"event":"tabSharePickerDismissed","requestId":"{id}"}}"#);
        send(pick.window, event.as_bytes());
    }
    end(|share| gone(&share.page));
}

fn end(gone: impl Fn(&Share) -> bool) {
    let changed = SHARES.try_with(|shares| {
        let mut shares = shares.borrow_mut();
        let before = shares.len();
        shares.retain(|share| !gone(share));
        shares.len() != before
    });
    if changed == Ok(true) {
        media::tell(None);
        TELL.get()(News::Changed);
    }
}

fn shared_tab(share: &Share) -> Option<Id> {
    let mut views = page::views().into_iter();
    let shown = |&(_, view): &(Id, ViewHandle)| view.raw() == share.key;
    let tab = share.surface == STITCH_SURFACE_BROWSER;
    tab.then(|| views.find(shown)).flatten().map(|(id, _)| id)
}

/// The tabs whose page another one shares.
pub fn shared() -> Vec<Id> {
    SHARES.with_borrow(|shares| shares.iter().filter_map(shared_tab).collect())
}

/// The tab offered most likely comes first: the asking one when its page prefers it, one that plays, the last seen.
fn suggested(offered: &[(Id, bool, i64)], own: Option<Id>) -> Vec<Id> {
    let mut offered: Vec<_> = offered
        .iter()
        .map(|&(id, plays, seen)| (Some(id) == own, plays, seen, id))
        .collect();
    offered.sort_unstable_by(|a, b| b.cmp(a));
    offered.truncate(SUGGESTED);
    offered.into_iter().map(|(.., id)| id).collect()
}

fn list(ids: &[Id]) -> String {
    let ids: Vec<_> = ids
        .iter()
        .map(|&id| format!(r#""{}""#, format_id(id)))
        .collect();
    ids.join(",")
}

/// Whether the page takes the sound of a screen.
const fn hears(options: u32) -> bool {
    let wanted = STITCH_DISPLAY_AUDIO | STITCH_DISPLAY_SYSTEM_AUDIO;
    options & wanted == wanted && options & STITCH_DISPLAY_EXCLUDE_MONITORS == 0
}

fn request(id: u64, origin: &str, tabs: [&[Id]; 2], options: u32, sound: bool) -> Vec<u8> {
    let mut out = br#"{"event":"tabSharePickerRequested","requestId":""#.to_vec();
    out.extend_from_slice(format!(r#"{id}","origin":"#).as_bytes());
    json::string(&mut out, &host(origin).unwrap_or_else(|| origin.to_owned()));
    let [offered, suggested] = tabs.map(list);
    let mut rest = format!(
        r#","shareableTabIds":[{offered}],"suggestedTabIds":[{suggested}],"allowsSystem":true"#
    );
    if hears(options) {
        let _ = write!(
            rest,
            r#","audio":{{"system":"granted","systemOn":{sound}}}"#
        );
    }
    rest.push('}');
    out.extend_from_slice(rest.as_bytes());
    out
}

impl Core {
    /// The tabs `tab` may share, with whether each plays and when it was last seen: web pages of its profile that run,
    /// and those of a private space for that space alone.
    fn shareable(&self, tab: Id, options: u32) -> Vec<(Id, bool, i64)> {
        let itself = STITCH_DISPLAY_SELF_BROWSER | STITCH_DISPLAY_PREFER_CURRENT_TAB;
        let hidden = page::hidden();
        let seen = |id| {
            let left = hidden.iter().find(|(_, hidden)| *hidden == id);
            left.map_or(i64::MAX, |(left, _)| *left)
        };
        let live = page::views().into_iter().map(|(id, _)| id);
        let live = live.filter(|&id| page::view(id).is_some());
        let live = live.filter(|&id| id != tab || options & itself != 0);
        self.with_tabs(|tabs| {
            let own = tabs.node(tab).map(|node| node.space);
            let open = |space| tabs.space(space).is_some_and(|s| !s.props.private);
            let offered = live.filter(|&id| {
                let space = tabs.node(id).map(|node| node.space);
                space.is_some_and(|space| open(space) || Some(space) == own) && !tabs.locked(id)
            });
            let runtime = self.runtime();
            offered
                .map(|id| {
                    let plays = runtime.get(id).is_some_and(|r| r.is_audio_playing);
                    (id, plays, seen(id))
                })
                .collect()
        })
    }
}

pub(crate) fn receive(
    core: &Core,
    tab: Id,
    view: ViewHandle,
    state: &PageState,
    events: Vec<HostEvent>,
) {
    let document = state.paint_timing().navigation_start_ns;
    let page = Sharer {
        tab,
        view,
        document,
    };
    cancel(view, Some(document));
    for event in events {
        let (surface, key) = (event.media, event.id);
        let of_event =
            |share: &Share| share.page == page && (share.surface, share.key) == (surface, key);
        match event.kind {
            STITCH_EVENT_SHARE_ENDED => end(of_event),
            STITCH_EVENT_FOCUS_SHARED => {
                let known = SHARES.with_borrow(|shares| {
                    shares
                        .iter()
                        .find(|share| of_event(share))
                        .and_then(shared_tab)
                });
                if let Some(id) = known {
                    TELL.get()(News::Forward(id));
                }
            }
            _ => {
                // The picker lies over the page that asks: one out of sight has nothing to ask from.
                let (Some(window), Some(reply)) = (displaying(tab), event.reply) else {
                    continue;
                };
                let offered = core.shareable(tab, event.media);
                let own = event.media & STITCH_DISPLAY_PREFER_CURRENT_TAB != 0;
                let first = suggested(&offered, own.then_some(tab));
                let offered: Vec<Id> = offered.into_iter().map(|(id, ..)| id).collect();
                let id = NEXT.with(|next| next.replace(next.get() + 1));
                let sound = core.settings.get(SOUND, |on| on != Some("false"));
                let asked = request(id, &event.url, [&offered, &first], event.media, sound);
                PICKS.with_borrow_mut(|picks| {
                    picks.push(Pick {
                        id,
                        window,
                        page,
                        offered,
                        options: event.media,
                        reply,
                    });
                });
                send(window, &asked);
            }
        }
    }
}

/// Takes the user's choice for what `window` asked. A tab is shared at once; for a screen or a window, the page is left
/// with whether its sound goes too.
pub fn resolve(core: &Core, window: u64, payload: &Value<'_>) -> Option<(Pick, bool)> {
    let text = |key| payload.get(key).and_then(Value::as_str);
    let id = text("requestId")?.parse::<u64>().ok()?;
    let pick = PICKS.with_borrow_mut(|picks| {
        let known = |pick: &Pick| (pick.id, pick.window) == (id, window);
        let at = picks.iter().position(known)?;
        Some(picks.swap_remove(at))
    })?;
    match text("choice")? {
        "tab" => {
            let tab = parse_id(text("tabId")?).filter(|id| pick.offered.contains(id))?;
            let sound = pick.options & STITCH_DISPLAY_AUDIO != 0;
            pick.share(DisplaySource::Tab(page::view(tab)?.raw()), sound);
            None
        }
        "system" => {
            let sound = payload.get("audio").map(Value::truthy);
            if let Some(sound) = sound {
                core.settings
                    .set(SOUND, Some(if sound { "true" } else { "false" }));
            }
            Some((pick, sound == Some(true)))
        }
        _ => None,
    }
}

impl Pick {
    /// Whether the page leaves the screens out.
    pub const fn windows_only(&self) -> bool {
        self.options & STITCH_DISPLAY_EXCLUDE_MONITORS != 0
    }

    /// Shares `source` with the page, if it is still there.
    pub fn share(self, source: DisplaySource, sound: bool) {
        let Self {
            page,
            options,
            reply,
            ..
        } = self;
        let state = page.view.state();
        if !state.is_ok_and(|s| s.paint_timing().navigation_start_ns == page.document) {
            return;
        }
        let (surface, key, sound) = match source {
            DisplaySource::Screen(id) => {
                (STITCH_SURFACE_MONITOR, id.into(), sound && hears(options))
            }
            DisplaySource::Window(id) => (STITCH_SURFACE_WINDOW, id.into(), false),
            DisplaySource::Tab(view) => (STITCH_SURFACE_BROWSER, view, sound),
        };
        if reply.answer_display(source, sound) == StitchStatus::Ok {
            let share = Share { page, surface, key };
            SHARES.with_borrow_mut(|shares| shares.push(share));
            media::tell(None);
            TELL.get()(News::Changed);
        }
    }
}

/// Ends what the page of `tab` shares.
pub fn stop(tab: Id) -> stitch_sdk::Result<()> {
    page::view(tab).map_or(Ok(()), ViewHandle::stop_sharing)
}

/// Shares `tab` in place of what the page of `call` shares last, whose track goes on. A tab the page could not be offered
/// changes nothing.
pub fn switch(core: &Core, call: Id, tab: Id) -> stitch_sdk::Result<()> {
    let shares = SHARES.with_borrow(|shares| shares.iter().any(|share| share.page.tab == call));
    let offered = shares && core.shareable(call, 0).iter().any(|&(id, ..)| id == tab);
    let (Some(page), Some(view)) = (page::view(call), page::view(tab).filter(|_| offered)) else {
        return Ok(());
    };
    page.switch_sharing(DisplaySource::Tab(view.raw()))?;
    SHARES.with_borrow_mut(|shares| {
        if let Some(share) = shares.iter_mut().rfind(|share| share.page.tab == call) {
            (share.surface, share.key) = (STITCH_SURFACE_BROWSER, view.raw());
        }
    });
    media::tell(None);
    TELL.get()(News::Changed);
    Ok(())
}

/// Writes what `tab` shares for its call's card, as a field after others.
pub(crate) fn write(out: &mut Vec<u8>, tab: Id, title: impl Fn(Id) -> Option<String>) {
    let shared = SHARES.with_borrow(|shares| {
        let share = shares.iter().rfind(|share| share.page.tab == tab)?;
        Some((share.surface, shared_tab(share)))
    });
    let Some((surface, shared)) = shared else {
        return;
    };
    let token = format_id(tab);
    out.extend_from_slice(format!(r#","share":{{"token":"{token}""#).as_bytes());
    if let Some(shared) = shared {
        out.extend_from_slice(format!(r#","tabId":"{}","title":"#, format_id(shared)).as_bytes());
        json::string(out, &title(shared).unwrap_or_default());
    } else if surface != STITCH_SURFACE_BROWSER {
        let kind = if surface == STITCH_SURFACE_WINDOW {
            "window"
        } else {
            "monitor"
        };
        out.extend_from_slice(format!(r#","surface":"{kind}""#).as_bytes());
    }
    out.push(b'}');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picker_names_the_site_and_offers_sound_only_with_a_screen() {
        let event = |options| {
            let event = request(
                7,
                "https://meet.example:8443",
                [&[1, 2], &[2]],
                options,
                false,
            );
            String::from_utf8(event).unwrap()
        };
        let sound = STITCH_DISPLAY_AUDIO | STITCH_DISPLAY_SYSTEM_AUDIO;
        let asked = event(sound);
        let asked = json::parse(&asked).unwrap();
        let text = |key| asked.get(key).and_then(Value::as_str);
        assert_eq!(text("event"), Some("tabSharePickerRequested"));
        assert_eq!(
            (text("requestId"), text("origin")),
            (Some("7"), Some("meet.example"))
        );
        let count = |key| asked.get(key).and_then(Value::as_array).unwrap().len();
        assert_eq!((count("shareableTabIds"), count("suggestedTabIds")), (2, 1));
        let audio = asked.get("audio").unwrap();
        assert_eq!(audio.get("systemOn"), Some(&Value::Bool(false)));
        for silent in [
            0,
            STITCH_DISPLAY_AUDIO,
            sound | STITCH_DISPLAY_EXCLUDE_MONITORS,
        ] {
            assert!(!event(silent).contains("audio"), "{silent}");
        }
    }

    #[test]
    fn the_likeliest_tabs_come_first() {
        let offered = [
            (1, false, 9),
            (2, true, 1),
            (3, false, 5),
            (4, false, 7),
            (5, false, 6),
        ];
        assert_eq!(suggested(&offered, None), [2, 1, 4, 5]);
        assert_eq!(suggested(&offered, Some(3)), [3, 2, 1, 4]);
    }

    #[test]
    fn a_call_s_card_tells_what_it_shares_until_the_share_ends() {
        let view = ViewHandle::from_raw(70);
        let page = Sharer {
            tab: 1,
            view,
            document: 5,
        };
        let card = || {
            let mut out = Vec::new();
            write(&mut out, 1, |_| None);
            String::from_utf8(out).unwrap()
        };
        assert_eq!(card(), "");
        let share = |surface| {
            SHARES.with_borrow_mut(|shares| {
                shares.push(Share {
                    page,
                    surface,
                    key: 3,
                });
            });
        };
        share(STITCH_SURFACE_WINDOW);
        assert!(card().contains(r#"","surface":"window"}"#));
        share(STITCH_SURFACE_MONITOR);
        assert!(card().contains(r#""surface":"monitor"}"#));
        cancel(view, Some(5));
        assert_ne!(card(), "");
        // Its document is gone, and the share with it.
        cancel(view, Some(6));
        assert_eq!((card(), shared()), (String::new(), Vec::new()));
    }

    #[test]
    fn an_answer_without_its_request_shares_nothing() {
        let dir = std::env::temp_dir().join(format!("lilo-share-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let core = Core::open(&dir, |_| {}).unwrap();
        // The payload of `tabShare.resolve`.
        let payload = json::parse(r#"{"requestId":"1","choice":"system","audio":true}"#).unwrap();
        assert!(resolve(&core, 1, &payload).is_none());
        assert!(core.settings.get(SOUND, |on| on.is_none()));
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
