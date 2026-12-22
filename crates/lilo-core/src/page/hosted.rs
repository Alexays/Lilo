use super::Navigation;
use crate::chrome::permission;
use crate::handler::{Core, media, session::Checkpoint, tabs::format_id};
use lilo_store::{import::host, tabs::Id};
use std::{
    cell::Cell,
    path::PathBuf,
    sync::{Arc, OnceLock},
};
use stitch_embed::{
    STITCH_CHANGED_ACTIVITY, STITCH_CHANGED_BLOCKED, STITCH_CHANGED_ERROR, STITCH_CHANGED_FIND,
    STITCH_CHANGED_HISTORY, STITCH_CHANGED_HOVERED_LINK, STITCH_CHANGED_LOADING,
    STITCH_CHANGED_TITLE, STITCH_CHANGED_URL, STITCH_DISPOSITION_BACKGROUND_TAB,
    STITCH_DISPOSITION_CURRENT_TAB, STITCH_DISPOSITION_NEW_WINDOW, STITCH_DISPOSITION_POPUP,
    STITCH_DISPOSITION_SAVE_TO_DISK, STITCH_EVENT_CLOSE, STITCH_EVENT_NEW_VIEW,
    STITCH_EVENT_PAGE_ASK, STITCH_PAGE_ASK_CLOSE,
};
use stitch_sdk::{
    HostEvent, OwnedProfile, OwnedView, PageState, ReplyHandle, ViewConfig, ViewHandle, ViewState,
    json,
};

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

/// Where a page in no tab belongs: its window, which shows its prompts, and that window's space when it is private.
#[derive(Clone, Copy, Debug)]
pub struct Owner {
    pub window: u64,
    pub private: Option<Id>,
}

/// Where a page asks for another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Front,
    Behind,
    /// Over the page that asks: for a Shift-click, or a link that leaves the site of a pinned or bookmarked tab.
    Peek,
    /// A window of its own, which `window.open` asks for with a size.
    Popup,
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
    /// The width and height a popup asks for its page, 0 for a side it leaves out.
    pub size: [u32; 2],
    /// Opens the page that answers (`ViewConfig::opener`).
    pub reply: ReplyHandle,
}

thread_local! {
    static OPEN: Cell<fn(Asked)> = const { Cell::new(drop) };
    static CLOSE: Cell<fn(ViewHandle, Option<Id>)> = const { Cell::new(|_, _| ()) };
    static ADDRESS: Cell<fn(Id)> = const { Cell::new(|_| ()) };
}

/// Hands `open` each page this thread's pages ask for.
pub fn on_open(open: fn(Asked)) {
    OPEN.set(open);
}

/// Hands `close` each of this thread's pages that a script closes, with its tab.
pub fn on_close(close: fn(ViewHandle, Option<Id>)) {
    CLOSE.set(close);
}

/// Hands `address` each of this thread's tabs that goes to another address.
pub fn on_address(address: fn(Id)) {
    ADDRESS.set(address);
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
            STITCH_DISPOSITION_NEW_WINDOW => Place::Peek,
            // `ViewRequests::links_out`.
            STITCH_DISPOSITION_CURRENT_TAB if event.name.is_empty() => Place::Peek,
            STITCH_DISPOSITION_POPUP => Place::Popup,
            STITCH_DISPOSITION_SAVE_TO_DISK => Place::Disk,
            _ => Place::Front,
        },
        user: event.user_gesture,
        size: event.requested_size(),
        reply: event.reply?,
        url: event.url,
    })
}

#[derive(Debug)]
pub struct Hosted {
    view: OwnedView,
    // Peek can acquire a tab after creation without replacing the document.
    pub(super) tab: Arc<OnceLock<Id>>,
    /// The profile of a page of the app's own, which ends after it.
    pub(super) own: Option<OwnedProfile>,
    /// What it was made with.
    pub(super) state: ViewState,
}

impl Hosted {
    /// A page of the app's own, alone in `profile`, which hands `dropped` the files dropped on it.
    pub fn own(
        config: &ViewConfig<'_>,
        profile: OwnedProfile,
        dropped: impl Fn(Vec<PathBuf>) + Send + 'static,
    ) -> stitch_sdk::Result<Self> {
        let view = ViewHandle::create_with(config, move |event| {
            for event in &event.events {
                let files = event.dropped_files();
                if !files.is_empty() {
                    dropped(files);
                }
            }
            let page = ViewHandle::from_raw(event.view);
            if event.changed & STITCH_CHANGED_FIND != 0
                && let Ok(state) = page.state()
            {
                crate::chrome::find::changed(page, &state, event.changed);
            }
        })?;
        let tab = Arc::new(OnceLock::new());
        Ok(Self {
            view,
            tab,
            own: Some(profile),
            state: config.state,
        })
    }

    pub fn new(core: &Arc<Core>, config: &ViewConfig<'_>) -> stitch_sdk::Result<Self> {
        Self::owned(core, config, None, None)
    }

    /// `owner` answers for the page until a tab adopts it. Without one, the page is out of sight and gets no answer.
    pub fn owned(
        core: &Arc<Core>,
        config: &ViewConfig<'_>,
        owner: Option<Owner>,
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
            let of_window = |event: &mut HostEvent| {
                matches!(
                    event.kind,
                    STITCH_EVENT_NEW_VIEW | STITCH_EVENT_PAGE_ASK | STITCH_EVENT_CLOSE
                )
            };
            for event in event.events.extract_if(.., of_window) {
                let tab = target.get().copied();
                match event.kind {
                    STITCH_EVENT_CLOSE => CLOSE.get()(view, tab),
                    // The page can still refuse to leave.
                    STITCH_EVENT_PAGE_ASK if event.id == u64::from(STITCH_PAGE_ASK_CLOSE) => {
                        let _ = view.close();
                    }
                    STITCH_EVENT_PAGE_ASK => {}
                    _ => {
                        if let Some(asked) = asked(view, tab, event) {
                            OPEN.get()(asked);
                        }
                    }
                }
            }
            if (event.changed & METADATA != 0 || !event.events.is_empty())
                && target.get().is_none()
                && let Some(owner) = owner
                && let Some(core) = core.upgrade()
                && let Ok(state) = view.state()
            {
                let place = (owner.window, owner.private);
                core.download_events(place.1, &mut event.events);
                permission::receive(&core, None, Some(place), view, &state, &mut event.events);
                if event.changed & METADATA != 0
                    && let Some(watch) = &mut watch
                {
                    watch(&core, &state);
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
                permission::receive(&core, Some(id), None, page.view, &state, &mut event.events);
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
                if event.changed & STITCH_CHANGED_URL != 0 {
                    ADDRESS.get()(id);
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
        Ok(Self {
            view,
            tab,
            own: None,
            state: config.state,
        })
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
        permission::cancel(self.handle(), None);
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
