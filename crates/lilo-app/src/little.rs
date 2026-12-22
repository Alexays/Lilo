//! Little windows: one page in a small window of its own, in no space until it opens in one. As Peek's, the page has no
//! tab: Open in Space makes it one's.
use super::{
    App, Cell, ChildId, Field, Host, Id, Rc, RefCell, Result, ScriptedPage, Value, ViewHandle,
    Window, WindowApp, chrome,
    history::reload,
    json,
    links::opens,
    page, parse_id,
    profiles::Profile,
    surfaces::detached,
    tabs::plain,
    ui,
    windows::{frame_text, parse_frame},
    words::say,
};
use lilo_core::handler::{Core, tabs::format_id};
use lilo_store::tabs::Tab;
use std::{io::Write as _, sync::Arc, time::Duration};
use stitch_sdk::{
    Navigate, PageState, ViewConfig,
    window::{Clipboard, ItemState, Rect, TitlebarStyle, WindowConfig, WindowEvent},
};

/// Little windows are numbered past every browser window, which count from 1.
const FIRST: u64 = 1 << 32;
/// The setting that keeps the frame of the last page's window.
const FRAME: &str = "littleWindowFrame";
const START: (f64, f64) = (512., 380.);
const PAGE: (f64, f64) = (900., 640.);
/// The menus' commands it takes while it has the focus.
const COMMANDS: &[&str] = &[
    "closeTab",
    "closeWindow",
    "address",
    "reload",
    "copyPageURL",
    "openPeek",
];

pub(super) struct Little {
    app: Rc<App>,
    id: u64,
    window: Window,
    child: ChildId,
    /// Keeps the interface alive.
    _interface: ScriptedPage<'static>,
    /// None on the start card.
    page: RefCell<Option<page::Hosted>>,
    profile: Rc<Profile>,
    /// "Open in" names it, and the closed page reopens there.
    space: Id,
    /// The spaces of every `littleState`.
    spaces: String,
    focused: Cell<bool>,
}

/// `space`, the others it can open in, and where the strip starts, past the window's buttons.
fn spaces(app: &App, space: Id) -> Result<String> {
    let index = app.profiles.home.index();
    let mut own = Vec::new();
    let mut others = Vec::new();
    for known in index.spaces().iter().filter(|space| !space.props.private) {
        let out = if known.id == space {
            &mut own
        } else {
            &mut others
        };
        if !out.is_empty() {
            out.push(b',');
        }
        let _ = write!(out, r#"{{"id":"{}""#, format_id(known.id));
        let props = &known.props;
        for (key, value) in [
            ("name", &props.name),
            ("icon", &props.icon),
            ("color", &props.color),
        ] {
            let _ = write!(out, r#","{key}":"#);
            json::string(out, value);
        }
        out.push(b'}');
    }
    drop(index);
    let (own, others) = (String::from_utf8(own)?, String::from_utf8(others)?);
    Ok(format!(
        r#""space":{own},"otherSpaces":[{others}],"leadingInset":78"#
    ))
}

/// `littleState` with a page's address and whether it loads, or on the start card.
fn state(spaces: &str, page: Option<(&str, bool)>) -> Vec<u8> {
    let mode = if page.is_some() { "page" } else { "start" };
    let (url, loading) = page.unwrap_or_default();
    let mut out = format!(r#"{{"event":"littleState","mode":"{mode}","url":"#).into_bytes();
    json::string(&mut out, url);
    let _ = write!(out, r#","loading":{loading},{spaces}}}"#);
    out
}

/// The start card in the upper part of `over`, where a search box is looked for. Frames start at the bottom left.
fn start_frame(over: Rect) -> Rect {
    let (width, height) = START;
    let top = over.y + over.height * 0.8;
    Rect::new(
        over.x + (over.width - width) / 2.,
        top - height,
        width,
        height,
    )
}

/// The page's window: `size` from the start card's top center.
fn page_frame(start: Rect, (width, height): (f64, f64)) -> Rect {
    let x = start.x + (start.width - width) / 2.;
    Rect::new(x, start.y + start.height - height, width, height)
}

impl App {
    /// Opens a Little window on `url`, or on its command bar.
    pub fn open_little(self: &Rc<Self>, url: Option<&str>) -> Result<()> {
        let Some(space) = self.link_space() else {
            return Ok(());
        };
        let home = &self.profiles.home;
        let Some(owner) = home.space_profile(space) else {
            return Ok(());
        };
        let profile = self.profiles.load(owner, true)?;
        let frame = if url.is_some() {
            home.settings
                .get(FRAME, |frame| frame.and_then(parse_frame))
        } else {
            self.front().map(|front| start_frame(front.window.frame()))
        };
        let window = (self.create)(&WindowConfig {
            title: say("Little Window"),
            width: PAGE.0,
            height: PAGE.1,
            min_size: Some((360., 240.)),
            titlebar: TitlebarStyle::Hidden,
            frame,
            ..WindowConfig::default()
        })?;
        window.set_control_position(15, 26);
        window.set_always_on_top(url.is_none());
        // The interface's bundle tells the two kinds of window apart by their address.
        let boot = r#"history.replaceState(null,"","?little")"#;
        let (interface, child) = self.interface(&window, boot)?;
        let ui = interface.ui_handle();
        let last = self.littles.borrow().last().map(|little| little.id);
        let little = Rc::new(Little {
            app: Rc::clone(self),
            id: last.map_or(FIRST, |id| id + 1),
            window,
            child,
            _interface: interface,
            page: RefCell::default(),
            profile,
            space,
            spaces: spaces(self, space)?,
            focused: Cell::default(),
        });
        chrome::attach(little.id, ui);
        self.littles.borrow_mut().push(Rc::clone(&little));
        little.listen()?;
        if let Some(url) = url {
            little.load(url, false)?;
        }
        little.window.focus();
        little.drain(ui);
        little.window.request_child_frame(child)?;
        Ok(())
    }

    /// The Little window with the focus, when `command` is one of its own.
    pub fn focused_little(&self, command: &str) -> Option<Rc<Little>> {
        let littles = self.littles.borrow();
        let focused = littles.iter().find(|little| little.focused.get());
        focused.filter(|_| COMMANDS.contains(&command)).cloned()
    }

    fn close_little(&self, id: u64) -> Result<()> {
        let mut littles = self.littles.borrow_mut();
        let at = littles.iter().position(|little| little.id == id);
        let little = at.map(|at| littles.remove(at));
        drop(littles);
        little.map_or(Ok(()), |little| little.keep())
    }

    /// Ends the Little windows of a profile that goes.
    pub fn close_littles(&self, profile: Id) {
        let mut littles = self.littles.borrow_mut();
        let own = |little: &mut Rc<Little>| little.profile.core.profile_id() == profile;
        let gone: Vec<_> = littles.extract_if(.., own).collect();
        drop(littles);
        drop(gone);
    }

    pub fn little_views(&self) -> Vec<Option<ViewHandle>> {
        self.littles.borrow().iter().map(|l| l.view()).collect()
    }

    pub fn post_little(&self, message: &str) {
        let last = self.littles.borrow().last().cloned();
        if let Some(little) = last {
            little.message("lilo", message);
        }
    }
}

impl Little {
    fn view(&self) -> Option<ViewHandle> {
        self.page.borrow().as_ref().map(page::Hosted::handle)
    }

    fn listen(self: &Rc<Self>) -> Result<()> {
        let weak = Rc::downgrade(self);
        self.window.on_ui_page_message(self.child, move |ui| {
            if let Some(little) = weak.upgrade() {
                little.drain(ui);
            }
        })?;
        let weak = Rc::downgrade(self);
        self.window.on_event(move |event| {
            if let Some(little) = weak.upgrade() {
                little.window_event(event).unwrap_or_else(Host::alert);
            }
        });
        Ok(())
    }

    fn drain(&self, ui: stitch_sdk::app::UiPageHandle) {
        let _ = ui.drain_input(|_| {}, |channel, raw| self.message(channel, raw));
    }

    fn window_event(&self, event: WindowEvent) -> Result<()> {
        match event {
            WindowEvent::Resize { width, height } => {
                let frame = Rect::new(0., 0., width, height);
                let _ = self.window.set_child_frame(self.child, frame);
            }
            WindowEvent::Focus(focused) => {
                // The start card goes when the user clicks away.
                if self.focused.replace(focused) && !focused {
                    if self.view().is_none() {
                        return self.close();
                    }
                    self.record();
                }
            }
            WindowEvent::CloseRequested => return self.close(),
            WindowEvent::Fullscreen(_) => {}
        }
        Ok(())
    }

    fn message(&self, channel: &str, raw: &str) {
        let Ok(msg) = json::parse(raw) else { return };
        let Some(action) = msg.get("action").and_then(Value::as_str) else {
            return;
        };
        if ui::handles(action, channel == "core") {
            let reply = self.profile.core.dispatch(Some(self.id), Ok(msg));
            if reply.starts_with(br#"{"event":"#) {
                chrome::send(self.id, &reply);
            }
        } else {
            self.command(action, msg.get("payload").unwrap_or(&Value::Null))
                .unwrap_or_else(Host::alert);
        }
    }

    pub fn command(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let text = |key| payload.get(key).and_then(Value::as_str);
        let url = text("url").unwrap_or_default().trim();
        match action {
            "littleReady" => self.tell()?,
            "littleOpenInSpace" | "openPeek" => {
                self.open_in(text("spaceId").and_then(parse_id).unwrap_or(self.space))?;
            }
            "littleCopyLink" | "copyPageURL" => {
                if let Some(view) = self.view() {
                    Clipboard::write(&plain(view.state()?.url()))?;
                }
            }
            "littleClose" | "closeTab" | "closeWindow" => self.close()?,
            "navigate" | "createTab" if opens(url) => {
                let typed = self.profile.core.typed_destination(url, payload);
                let url = typed.as_deref().unwrap_or(url);
                if action == "navigate" {
                    self.load(url, true)?;
                } else {
                    if let Some(host) = self.app.window_on(self.space)? {
                        host.new_tab(url, false)?;
                    }
                    self.close()?;
                }
            }
            "focusPage" if self.view().is_some() => {
                self.window.focus_embedded(self.child, "page")?;
            }
            "address" => {
                self.window.focus_embedded(self.child, "")?;
                let state = self.view().map(ViewHandle::state).transpose()?;
                let mut out =
                    br#"{"event":"toggleCommandBar","selectAll":true,"prefill":"#.to_vec();
                json::string(&mut out, state.as_ref().map_or("", |state| state.url()));
                out.push(b'}');
                chrome::send(self.id, &out);
            }
            "reload" => self.view().map_or(Ok(()), reload)?,
            _ => {}
        }
        Ok(())
    }

    pub fn item_state(&self, command: &str) -> ItemState {
        ItemState {
            enabled: matches!(command, "closeTab" | "closeWindow" | "address")
                || self.view().is_some(),
            checked: false,
            title: None,
        }
    }

    fn tell(&self) -> Result<()> {
        let page = self.view().map(ViewHandle::state).transpose()?;
        let page = page.as_ref().map(|page| (page.url(), page.loading()));
        chrome::send(self.id, &state(&self.spaces, page));
        Ok(())
    }

    /// Shows `url`. The start card grows into the page's window.
    fn load(&self, url: &str, card: bool) -> Result<()> {
        if let Some(view) = self.view() {
            view.navigate(Navigate::Load {
                url,
                replace: false,
            })?;
            return Ok(());
        }
        let (id, spaces) = (self.id, self.spaces.clone());
        let mut visited = String::new();
        let watch = move |core: &Core, page: &PageState| {
            let (url, loading) = (page.url(), page.loading());
            chrome::send(id, &state(&spaces, Some((url, loading))));
            if !loading && page.error_domain() == 0 && url.starts_with("http") && url != visited {
                url.clone_into(&mut visited);
                // A history that cannot be written shows when it is read.
                let _ = core.visit(url, page.title());
            }
        };
        let config = ViewConfig::new(self.profile.web.handle(), url, detached(&self.window));
        let page = page::Hosted::watched(&self.profile.core, &config, Some(Box::new(watch)))?;
        self.window.embed_view(self.child, "page", &page.handle())?;
        self.page.replace(Some(page));
        if card {
            let settings = &self.app.profiles.home.settings;
            let last = settings.get(FRAME, |frame| frame.and_then(parse_frame));
            let size = last.map_or(PAGE, |last| (last.width, last.height));
            self.window.set_always_on_top(false);
            self.window
                .set_frame(page_frame(self.window.frame(), size))?;
        }
        self.tell()?;
        self.window.focus_embedded(self.child, "page")?;
        Ok(())
    }

    /// The page becomes the active tab of `space`: the live one in a space of its profile, else its address loads there.
    fn open_in(&self, space: Id) -> Result<()> {
        let Some(view) = self.view() else {
            return Ok(());
        };
        let state = view.state()?;
        let Some(host) = self.app.window_on(space)? else {
            return Ok(());
        };
        let core = host.core();
        if Arc::ptr_eq(&core, &self.profile.core) && host.private_space().is_none() {
            let id = core.new_tab(host.id, state.url(), false)?;
            if !state.loading() {
                // Its visit is in the history: a tab with a title does not add one.
                let title = [(Field::Title, Some(state.title()))];
                core.edit_tabs(|tabs, _| tabs.update(id, &title))?;
            }
            self.window.unembed_view(self.child, "page")?;
            let page = self.page.take().expect("the page shown");
            page.adopt(&core, id)?;
            host.show()?;
        } else {
            host.new_tab(state.url(), false)?;
        }
        self.app.settle()?;
        self.close()
    }

    /// Closes once the event or message that asks for it is handled: both run inside the window.
    fn close(&self) -> Result<()> {
        let (app, id) = (Rc::downgrade(&self.app), self.id);
        WindowApp::after(Duration::ZERO, move || {
            if let Some(app) = app.upgrade() {
                app.close_little(id).unwrap_or_else(Host::alert);
            }
        })?;
        Ok(())
    }

    fn record(&self) {
        let settings = &self.app.profiles.home.settings;
        settings.set(FRAME, Some(&frame_text(self.window.frame())));
    }

    /// A page closed without a tab goes to the recently closed of its space.
    fn keep(&self) -> Result<()> {
        let Some(view) = self.view() else {
            return Ok(());
        };
        self.record();
        let state = view.state()?;
        if !opens(state.url()) {
            return Ok(());
        }
        self.profile.core.edit_tabs(|tabs, now| {
            if tabs.space(self.space).is_none() {
                return Ok(());
            }
            let mut tab = Tab::default();
            tab.set(Field::Url, Some(state.url()));
            tab.set(Field::Title, Some(state.title()));
            tabs.push_closed_page(self.space, tabs.fresh_id(), tab, now)
        })?;
        Ok(())
    }
}

impl Drop for Little {
    fn drop(&mut self) {
        chrome::detach(self.id);
        let _ = self.window.unmount(self.child);
        self.window.hide();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn little_state_tells_the_start_card_from_a_page() {
        let spaces = r#""space":{"id":"1"},"otherSpaces":[],"leadingInset":78"#;
        let read = |page| {
            let event = json::parse(&state(spaces, page)).unwrap().into_owned();
            assert_eq!(
                event.get("event").and_then(Value::as_str),
                Some("littleState")
            );
            assert!(event.get("space").is_some());
            let text = |key| event.get(key).and_then(Value::as_str).unwrap().to_owned();
            (
                text("mode"),
                text("url"),
                event.get("loading").unwrap().truthy(),
            )
        };
        assert_eq!(read(None), ("start".into(), String::new(), false));
        let url = r#"https://a.example/"q""#;
        assert_eq!(read(Some((url, true))), ("page".into(), url.into(), true));
    }

    #[test]
    fn a_little_window_grows_from_its_top_center() {
        let start = start_frame(Rect::new(100., 50., 1000., 1000.));
        assert_eq!(start, Rect::new(344., 470., 512., 380.));
        let page = page_frame(start, PAGE);
        assert_eq!(page.x + page.width / 2., start.x + start.width / 2.);
        assert_eq!(page.y + page.height, start.y + start.height);
    }
}
