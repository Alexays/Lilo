use super::Hosted;
use crate::handler::now_ms;
use lilo_store::tabs::{Field, Id};
use std::{cell::RefCell, collections::HashMap};
use stitch_sdk::{Navigate, PageState, ViewHandle, ViewState};

type Waiting = Vec<(Id, Box<dyn FnOnce(Option<u32>)>)>;

thread_local! {
    /// Who waits for the engine to number a page.
    static WAITING: RefCell<Waiting> = RefCell::default();
    static PAGES: RefCell<HashMap<Id, (Hosted, Live)>> = RefCell::default();
}

#[derive(Clone, Copy)]
pub(crate) struct Live {
    pub view: ViewHandle,
    before_load: Option<(u64, u32, usize)>,
    /// When the page last left the screen, or opened off it.
    left_at: i64,
    /// A page of the app's own, which no site, history or extension knows of.
    pub own: bool,
    /// What Stitch was last told of it, which it applies whole.
    state: ViewState,
}

// The last delivered state can still describe the previous document immediately
// after navigate. Same-document navigations can change history without a new paint.
pub(super) fn position(state: &PageState) -> (u64, u32, usize) {
    (
        state.paint_timing().navigation_start_ns,
        state.history_index(),
        state.history_count(),
    )
}

impl Live {
    pub fn committed<'a>(&self, state: &'a PageState) -> Option<(&'a str, &'a str)> {
        if self.own || state.loading() || self.before_load == Some(position(state)) {
            return None;
        }
        let (url, title) = state
            .history_entries()
            .get(state.history_index() as usize)?;
        (super::web_url(url) || url.starts_with("file://")).then_some((url, title))
    }
}

pub(crate) fn live(tab: Id) -> Option<Live> {
    PAGES.with_borrow(|pages| pages.get(&tab).map(|p| p.1))
}

/// The web page of `tab`.
pub fn view(tab: Id) -> Option<ViewHandle> {
    live(tab).filter(|p| !p.own).map(|p| p.view)
}

/// The page of `tab`, one of the app's own included.
pub fn any(tab: Id) -> Option<ViewHandle> {
    live(tab).map(|p| p.view)
}

pub fn attach(tab: Id, owned: Hosted) -> ViewHandle {
    let _ = owned.tab.set(tab);
    let page = Live {
        view: owned.handle(),
        before_load: None,
        left_at: now_ms(),
        own: owned.own.is_some(),
        state: owned.state,
    };
    PAGES.with_borrow_mut(|pages| pages.insert(tab, (owned, page)));
    page.view
}

/// Changes what Stitch knows of a tab's page, and tells it when that is more than its place among the tabs, which
/// `extensions::place` tells.
pub fn tell(tab: Id, change: impl FnOnce(&mut ViewState)) -> stitch_sdk::Result<()> {
    let told = PAGES.with_borrow_mut(|pages| {
        let (_, page) = pages.get_mut(&tab)?;
        let before = page.state;
        change(&mut page.state);
        let placed = ViewState {
            tab: page.state.tab,
            ..before
        };
        (page.state != placed).then_some((page.view, page.state))
    });
    told.map_or(Ok(()), |(view, state)| view.set_state(state))
}

/// Keep the request on disk without the previous document's title until commit.
pub fn load(tab: Id, url: &str) -> stitch_sdk::Result<[(Field, Option<&str>); 2]> {
    let pending = [(Field::Title, None), (Field::Url, Some(url))];
    if let Some(view) = view(tab) {
        let before = position(&view.state()?);
        view.navigate(Navigate::Load {
            url,
            replace: false,
        })?;
        PAGES.with_borrow_mut(|pages| {
            if let Some((_, page)) = pages.get_mut(&tab).filter(|(_, page)| page.view == view) {
                page.before_load = Some(before);
            }
        });
    }
    Ok(pending)
}

/// `tab` leaves the screen.
pub(crate) fn left(tab: Id) {
    PAGES.with_borrow_mut(|pages| {
        if let Some((_, page)) = pages.get_mut(&tab) {
            page.left_at = now_ms();
        }
    });
}

/// Every tab's page, in the tabs' order of creation.
pub(crate) fn views() -> Vec<(Id, ViewHandle)> {
    let mut views: Vec<_> = PAGES.with_borrow(|pages| {
        pages
            .iter()
            .map(|(&id, (_, page))| (id, page.view))
            .collect()
    });
    views.sort_unstable_by_key(|&(id, _)| id);
    views
}

/// The pages no window has on screen, with when each left it.
pub(crate) fn hidden() -> Vec<(i64, Id)> {
    PAGES.with_borrow(|pages| {
        let shown = |id| crate::chrome::displaying(id).is_some();
        let hidden = pages.iter().filter(|&(&id, _)| !shown(id));
        hidden.map(|(&id, (_, page))| (page.left_at, id)).collect()
    })
}

pub fn detach(tab: Id) {
    PAGES.with_borrow_mut(|pages| pages.remove(&tab));
    numbered(tab, None);
}

/// Gives `then` the number extensions know `tab` by, once its page has one; none when it ends first.
pub fn number(tab: Id, then: impl FnOnce(Option<u32>) + 'static) {
    let view = view(tab);
    let known = view.and_then(|view| view.state().ok()?.extension_tab_id());
    if view.is_none() || known.is_some() {
        then(known);
    } else {
        WAITING.with_borrow_mut(|waiting| waiting.push((tab, Box::new(then))));
    }
}

pub(super) fn numbered(tab: Id, number: Option<u32>) {
    let ready: Waiting =
        WAITING.with_borrow_mut(|waiting| waiting.extract_if(.., |(id, _)| *id == tab).collect());
    for (_, then) in ready {
        then(number);
    }
}

/// Takes out the pages whose tab `owns` picks.
pub(crate) fn drain(owns: impl Fn(Id) -> bool) -> Vec<(Id, (Hosted, Live))> {
    PAGES.with_borrow_mut(|pages| pages.extract_if(|&id, _| owns(id)).collect())
}

/// Every page ends before the engine does.
pub fn clear() {
    WAITING.take();
    drop(PAGES.take());
}
