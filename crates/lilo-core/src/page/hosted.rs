use super::Navigation;
use crate::handler::{Core, media, session::Checkpoint, tabs::format_id};
use lilo_store::{import::host, tabs::Id};
use std::{
    cell::Cell,
    sync::{Arc, OnceLock},
};
use stitch_embed::{
    STITCH_CHANGED_ACTIVITY, STITCH_CHANGED_BLOCKED, STITCH_CHANGED_ERROR, STITCH_CHANGED_FIND,
    STITCH_CHANGED_HISTORY, STITCH_CHANGED_HOVERED_LINK, STITCH_CHANGED_LOADING,
    STITCH_CHANGED_TITLE, STITCH_CHANGED_URL, STITCH_DISPOSITION_BACKGROUND_TAB,
    STITCH_DISPOSITION_SAVE_TO_DISK, STITCH_EVENT_NEW_VIEW,
};
use stitch_sdk::{HostEvent, OwnedView, PageState, ReplyHandle, ViewConfig, ViewHandle, json};

const METADATA: u32 = STITCH_CHANGED_ERROR
    | STITCH_CHANGED_HISTORY
    | STITCH_CHANGED_LOADING
    | STITCH_CHANGED_TITLE
    | STITCH_CHANGED_URL;
/// What the interface follows beside them.
const OTHERS: u32 = STITCH_CHANGED_ACTIVITY
    | STITCH_CHANGED_BLOCKED
    | STITCH_CHANGED_FIND
    | STITCH_CHANGED_HOVERED_LINK;

/// The interface names the site by its host: no list of public suffixes is at hand.
fn responsiveness(tab: Id, responsive: bool, url: &str) -> Vec<u8> {
    let host = host(url).unwrap_or_default();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let id = format_id(tab);
    let mut out = format!(
        r#"{{"event":"pageResponsivenessChanged","tabId":"{id}","responsive":{responsive}"#
    )
    .into_bytes();
    for key in [r#","host":"#, r#","site":"#] {
        out.extend_from_slice(key.as_bytes());
        json::string(&mut out, host);
    }
    out.push(b'}');
    out
}

/// Sees the page's address, title and load change until a tab adopts it.
pub type Watch = Box<dyn FnMut(&Core, &PageState) + Send>;

/// Where a page asks for another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Front,
    Behind,
    /// A file, for its address.
    Disk,
}

/// A page's request for another; dropping it refuses it.
#[derive(Debug)]
pub struct Asked {
    pub view: ViewHandle,
    pub tab: Option<Id>,
    pub url: String,
    pub place: Place,
    /// Whether the user's own action asks.
    pub user: bool,
    /// Opens the page that answers (`ViewConfig::opener`).
    pub reply: ReplyHandle,
}

thread_local! {
    static OPEN: Cell<fn(Asked)> = const { Cell::new(drop) };
}

/// Hands `open` each page this thread's pages ask for.
pub fn on_open(open: fn(Asked)) {
    OPEN.set(open);
}

fn asked(view: ViewHandle, tab: Option<Id>, event: HostEvent) -> Option<Asked> {
    // A sandboxed document's popup comes without its address.
    if !super::web_url(&event.url) && event.disposition != STITCH_DISPOSITION_SAVE_TO_DISK {
        return None;
    }
    Some(Asked {
        view,
        tab,
        place: match event.disposition {
            STITCH_DISPOSITION_BACKGROUND_TAB => Place::Behind,
            STITCH_DISPOSITION_SAVE_TO_DISK => Place::Disk,
            _ => Place::Front,
        },
        user: event.user_gesture,
        reply: event.reply?,
        url: event.url,
    })
}

#[derive(Debug)]
pub struct Hosted {
    view: OwnedView,
    // Peek can acquire a tab after creation without replacing the document.
    pub(super) tab: Arc<OnceLock<Id>>,
    pub(super) own: bool,
}

impl Hosted {
    /// A page of the app's own, which holds `keep` until it ends.
    pub fn own(config: &ViewConfig<'_>, keep: impl Send + 'static) -> stitch_sdk::Result<Self> {
        let view = ViewHandle::create_with(config, move |event| {
            let _ = &keep;
            let page = ViewHandle::from_raw(event.view);
            if event.changed & STITCH_CHANGED_FIND != 0
                && let Ok(state) = page.state()
            {
                crate::chrome::find::changed(page, &state, event.changed);
            }
        })?;
        let tab = Arc::new(OnceLock::new());
        let own = true;
        Ok(Self { view, tab, own })
    }

    pub fn new(core: &Arc<Core>, config: &ViewConfig<'_>) -> stitch_sdk::Result<Self> {
        Self::watched(core, config, None)
    }

    pub fn watched(
        core: &Arc<Core>,
        config: &ViewConfig<'_>,
        mut watch: Option<Watch>,
    ) -> stitch_sdk::Result<Self> {
        let core = Arc::downgrade(core);
        let tab = Arc::new(OnceLock::new());
        let target = Arc::clone(&tab);
        let restoring = !config.session_state.is_empty();
        let mut saved = None;
        let mut controls = None;
        let mut hung = false;
        let view = ViewHandle::create_with(config, move |event| {
            let view = ViewHandle::from_raw(event.view);
            if event.changed & METADATA != 0
                && target.get().is_none()
                && let Some(watch) = &mut watch
                && let Some(core) = core.upgrade()
                && let Ok(state) = view.state()
            {
                watch(&core, &state);
            }
            let opens = |event: &mut HostEvent| event.kind == STITCH_EVENT_NEW_VIEW;
            for event in event.events.extract_if(.., opens) {
                if let Some(asked) = asked(view, target.get().copied(), event) {
                    OPEN.get()(asked);
                }
            }
            let shares = crate::chrome::share::take(&mut event.events);
            if (event.changed & (METADATA | OTHERS) != 0
                || !event.events.is_empty()
                || !shares.is_empty())
                && let Some(&id) = target.get()
                && let Some(page) = super::live(id).filter(|p| p.view.raw() == event.view)
                && let Some(core) = core.upgrade()
                && let Ok(state) = page.view.state()
            {
                if let Some(number) = state.extension_tab_id() {
                    super::registry::numbered(id, Some(number));
                }
                core.view_downloads(id, &mut event.events);
                crate::chrome::permission::receive(&core, id, page.view, &state, &mut event.events);
                crate::chrome::share::receive(&core, id, page.view, &state, shares);
                crate::chrome::find::changed(page.view, &state, event.changed);
                if event.changed & STITCH_CHANGED_ACTIVITY != 0 {
                    core.page_activity(id, state.activity());
                }
                if event.changed & STITCH_CHANGED_BLOCKED != 0 {
                    core.tell_blocked(id, state.blocked_requests());
                }
                if event.changed & STITCH_CHANGED_HOVERED_LINK != 0
                    && let Some(window) = crate::chrome::displaying(id)
                {
                    let mut link = br#"{"event":"hoveredLinkChanged","href":"#.to_vec();
                    json::string(&mut link, state.hovered_link());
                    link.push(b'}');
                    crate::chrome::send(window, &link);
                }
                if event.changed & METADATA == 0 {
                    return;
                }
                if hung != state.unresponsive() {
                    hung = state.unresponsive();
                    crate::chrome::broadcast(&responsiveness(id, !hung, state.url()));
                }
                let current = Navigation::from(&state);
                if controls.as_ref() != Some(&current) {
                    core.patch_runtime(id, |out| {
                        if let Some(out) = out {
                            current.write(out, controls.as_ref());
                        }
                    });
                    controls = Some(current);
                }
                // Shutdown retries the checkpoint and reports any remaining write error.
                let next = super::registry::position(&state);
                let mode = match saved {
                    None if !restoring => Checkpoint::Initial,
                    Some(last) if last != next => Checkpoint::Navigation,
                    Some(_) if event.changed & STITCH_CHANGED_URL == 0 => Checkpoint::Metadata,
                    _ => Checkpoint::Replace,
                };
                if core
                    .checkpoint_page(id, &page, &state, mode)
                    .unwrap_or(false)
                {
                    saved = Some(next);
                }
                if event.changed & (STITCH_CHANGED_TITLE | STITCH_CHANGED_URL) != 0
                    && media::names(id)
                {
                    media::tell(None);
                }
            }
        })?;
        let own = false;
        Ok(Self { view, tab, own })
    }

    pub const fn handle(&self) -> ViewHandle {
        self.view.handle()
    }

    /// Makes a page loaded out of sight `tab`'s: what it did before had no tab to go to.
    pub fn adopt(self, core: &Arc<Core>, tab: Id) -> std::io::Result<()> {
        super::attach(tab, self);
        if let Some(page) = super::live(tab)
            && let Ok(state) = page.view.state()
        {
            core.patch_runtime(tab, |out| {
                if let Some(out) = out {
                    Navigation::from(&state).write(out, None);
                }
            });
            if state.activity() != 0 {
                core.page_activity(tab, state.activity());
            }
            core.checkpoint_page(tab, &page, &state, Checkpoint::Initial)?;
        }
        Ok(())
    }
}

impl Drop for Hosted {
    fn drop(&mut self) {
        crate::chrome::permission::cancel(self.handle(), None);
        crate::chrome::share::cancel(self.handle(), None);
        if let Some(&tab) = self.tab.get() {
            media::ended(tab);
        }
    }
}

#[test]
fn a_hang_names_its_page_without_its_path() {
    let event = responsiveness(
        1,
        false,
        "https://user@WWW.example.com:8443/private?token=1",
    );
    let event = String::from_utf8(event).unwrap();
    assert_eq!(
        event,
        r#"{"event":"pageResponsivenessChanged","tabId":"00000000-0000-0000-0000-000000000001","responsive":false,"host":"example.com","site":"example.com"}"#
    );
}
