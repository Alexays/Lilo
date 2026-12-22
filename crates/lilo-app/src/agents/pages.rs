//! The pages agents see: each tab's own, reached over its DevTools protocol, and the blank ones their programs run in.
use super::{App, Id, on_main, post};
use lilo_core::{
    agents::{
        ToolError,
        page::{Go, Page, State, Surface},
    },
    chrome,
    handler::Core,
    outside::outside,
    page::{self, Hosted},
};
use lilo_store::tabs::Field;
use std::{
    cell::RefCell,
    collections::HashMap,
    sync::{Arc, LazyLock, Weak},
};
use stitch_sdk::PageStateExt as _;
use stitch_sdk::{
    InspectorSession, Navigate, ViewConfig, ViewHandle, ViewState, ViewVisibility,
    window::{DrawnCursor, MenuIcon},
};

/// What a page no window shows lays out in.
const VIEWPORT: (f32, f32) = (1280., 800.);

/// An arrow that a mascot trails, 96 pixels high for the 24 points Stitch draws, with the arrow's tip at `TIP`.
static CURSOR: LazyLock<MenuIcon> =
    LazyLock::new(|| MenuIcon::Png(include_bytes!("cursor.png").to_vec()));
const TIP: (f64, f64) = (0.9, 0.7);
/// The interface's `--agents`.
const VIOLET: [u8; 3] = [0x6A, 0x56, 0xEE];

struct Seen {
    view: ViewHandle,
    page: Weak<Page>,
    /// Holds a tab's session between two calls; a blank page goes with the program that runs in it.
    _kept: Option<Arc<Page>>,
    /// None once the page ended.
    inspector: Option<InspectorSession>,
    /// A page of the agent's own, in no tab.
    _own: Option<Hosted>,
    /// Where the agent's mouse is, once it used it.
    mouse: Option<(f64, f64)>,
}

impl Seen {
    fn close(&self) {
        if let Some(page) = self.page.upgrade() {
            page.close();
        }
    }
}

#[derive(Default)]
pub(crate) struct Pages(RefCell<HashMap<Id, Seen>>);

impl Pages {
    pub fn forget(&self, id: Id) {
        let gone = self.0.borrow_mut().remove(&id);
        if let Some(gone) = gone {
            gone.close();
            if gone.mouse.is_some() {
                let _ = outside().draw_cursor(&gone.view, None);
            }
            let _ = gone.view.set_zoom(0.);
        }
    }

    pub fn clear(&self) {
        for (_, gone) in self.0.take() {
            gone.close();
        }
    }

    /// The session on `view`, the page of `id`; one on a page that went leaves what its agent set to the next.
    pub fn open(
        &self,
        id: Id,
        view: ViewHandle,
        own: Option<Hosted>,
    ) -> stitch_sdk::Result<Arc<Page>> {
        let known = self
            .0
            .borrow()
            .get(&id)
            .filter(|seen| seen.view == view)
            .and_then(|seen| seen.page.upgrade());
        if let Some(page) = known {
            return Ok(page);
        }
        let before = self.0.borrow_mut().remove(&id);
        let last = before.as_ref().and_then(|seen| seen.page.upgrade());
        let surface = Shown {
            id,
            blank: own.is_some(),
        };
        let page = Page::open(Box::new(surface), last.as_deref());
        if let Some(before) = before {
            before.close();
        }
        let receiver = Arc::downgrade(&page);
        let inspector = view.open_inspector(move |message| {
            if let Some(page) = receiver.upgrade() {
                page.receive(message);
            }
        })?;
        let seen = Seen {
            view,
            page: Arc::downgrade(&page),
            _kept: own.is_none().then(|| Arc::clone(&page)),
            inspector: Some(inspector),
            _own: own,
            mouse: None,
        };
        self.0.borrow_mut().insert(id, seen);
        page.start();
        Ok(page)
    }

    fn send(&self, id: Id, message: &str) {
        let mut pages = self.0.borrow_mut();
        let Some(seen) = pages.get_mut(&id) else {
            return;
        };
        let sent = seen
            .inspector
            .as_ref()
            .map(|inspector| inspector.send(message));
        if !matches!(sent, Some(Ok(()))) {
            seen.inspector = None;
            let page = seen.page.upgrade();
            drop(pages);
            if let Some(page) = page {
                page.close();
            }
        }
    }

    fn view(&self, id: Id) -> Option<ViewHandle> {
        self.0.borrow().get(&id).map(|seen| seen.view)
    }
}

/// The page of a tab, or a blank one, from an agent's threads.
struct Shown {
    id: Id,
    blank: bool,
}

impl Drop for Shown {
    fn drop(&mut self) {
        if self.blank {
            let id = self.id;
            post(move |app| app.agents.pages.forget(id));
        }
    }
}

impl Surface for Shown {
    fn send(&self, message: String) {
        let id = self.id;
        post(move |app| app.agents.pages.send(id, &message));
    }

    fn state(&self) -> Option<State> {
        let id = self.id;
        on_main(move |app| {
            let state = app.agents.pages.view(id)?.state().ok()?;
            Some(State {
                url: state.url().to_owned(),
                title: state.title().to_owned(),
                loading: state.loading(),
                failure: state.failure().message.to_owned(),
            })
        })
        .flatten()
    }

    fn point(&self, at: (f64, f64)) {
        let id = self.id;
        post(move |app| {
            if let Some(seen) = app.agents.pages.0.borrow_mut().get_mut(&id) {
                seen.mouse = Some(at);
            }
            app.draw_cursor(id);
        });
    }

    fn go(&self, go: Go) -> Result<(), ToolError> {
        let id = self.id;
        let went = on_main(move |app| {
            let view = app
                .agents
                .pages
                .view(id)
                .ok_or_else(|| "The tab's page went away".to_owned())?;
            let went = match &go {
                Go::Back => view.navigate(Navigate::Go(-1)),
                Go::Forward => view.navigate(Navigate::Go(1)),
                Go::Reload => view.navigate(Navigate::Reload),
                Go::Load(url) => page::load(id, url).and_then(|pending| {
                    let holder = app.holder(id);
                    let kept = holder.map(|(profile, ..)| {
                        profile.core.edit_tabs(|tabs, _| tabs.update(id, &pending))
                    });
                    kept.transpose()
                        .map(|_| ())
                        .map_err(|_| stitch_sdk::Error::Invalid)
                }),
            };
            went.map_err(|error| error.to_string())
        });
        let went = went.unwrap_or_else(|| Err("Lilo is quitting".to_owned()));
        went.map_err(ToolError::new)
    }
}

impl App {
    /// Draws the cursor of the agent that drives `tab`, on screen: Stitch drops it once the tab leaves.
    pub(crate) fn draw_cursor(&self, tab: Id) {
        let pages = self.agents.pages.0.borrow();
        let seen = pages
            .get(&tab)
            .and_then(|seen| Some((seen.view, seen.mouse?)));
        drop(pages);
        if let Some((view, (x, y))) = seen.filter(|_| chrome::displaying(tab).is_some()) {
            let cursor = DrawnCursor {
                x,
                y,
                image: &CURSOR,
                hot: TIP,
                color: VIOLET,
            };
            let _ = outside().draw_cursor(&view, Some(&cursor));
        }
    }

    fn agent_view(&self) -> ViewState {
        let scale = self
            .front()
            .map_or(2., |front| front.window.backing_scale());
        #[expect(clippy::cast_possible_truncation, reason = "a screen's scale")]
        let mut state = ViewState::new(VIEWPORT.0, VIEWPORT.1, scale as f32);
        // It runs though no window shows it.
        state.visibility = ViewVisibility::Visible;
        state.requests.permission = true;
        state.requests.geolocation = true;
        state
    }

    /// The page of a tab an agent drives, and whether it was made for it. A blank tab gets a blank page, whose session
    /// lasts through the navigations to come.
    pub(super) fn agent_page(&self, core: &Arc<Core>, tab: Id) -> super::Result<(Arc<Page>, bool)> {
        let known = page::view(tab);
        let made = known.is_none();
        let view = if let Some(view) = known {
            let hidden = chrome::displaying(tab).is_none();
            page::tell(tab, |state| {
                if hidden {
                    *state = ViewState {
                        tab: state.tab,
                        ..self.agent_view()
                    };
                }
                // Before the zoom, which a later state would take back.
                state.requests.links_out = false;
            })?;
            view
        } else {
            core.edit_tabs(|tabs, _| {
                let blank = tabs
                    .node(tab)
                    .and_then(|node| node.tab()?.get(Field::Url))
                    .is_none_or(str::is_empty);
                if blank {
                    tabs.update(tab, &[(Field::Url, Some("about:blank"))])
                } else {
                    Ok(())
                }
            })?;
            let profile = self.profiles.load(core.profile_id(), true)?;
            let context =
                |private| Ok((self.profiles.session(&profile, private)?, self.agent_view()));
            core.view_for(tab, context)?.ok_or("The tab is locked")?
        };
        // An agent's coordinates are CSS pixels, whatever the site's zoom.
        view.set_zoom(1.)?;
        Ok((self.agents.pages.open(tab, view, None)?, made))
    }

    /// A blank page in no tab, gone once dropped.
    pub(super) fn blank_page(&self) -> super::Result<Arc<Page>> {
        let profile = self
            .profiles
            .load(self.profiles.home.make_agents_profile(), true)?;
        let config = ViewConfig::new(
            self.profiles.session(&profile, None)?,
            "about:blank",
            self.agent_view(),
        );
        let own = Hosted::new(&profile.core, &config)?;
        let id = profile.core.with_tabs(lilo_store::tabs::Tabs::fresh_id);
        Ok(self.agents.pages.open(id, own.handle(), Some(own))?)
    }
}
