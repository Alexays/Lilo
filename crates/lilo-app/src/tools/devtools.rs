//! Chromium's DevTools front end on a page, in a window of its own: a private session serves its files, and it talks to
//! the page over a loopback socket Stitch opens for that origin alone.
use crate::{Host, Result, ScriptedPage, addons, scripts, windows::App};
use lilo_core::extensions::{self, DevToolsPanel};
use std::{
    cell::{Cell, RefCell},
    path::{Component, Path},
    rc::{Rc, Weak},
};
use stitch_sdk::{
    AppRequest, AppResponse, Navigate, OwnedProfile, OwnedView, ProfileHandle, Size, ViewConfig,
    ViewHandle, ViewKind, ViewState, ViewVisibility,
    json::Value,
    window::{ChildId, Rect, Window, WindowApp, WindowConfig, WindowEvent},
};

/// The height of the bar that names the panels of extensions.
const BAR: f64 = 28.;

pub(crate) struct DevTools {
    page: ViewHandle,
    /// The profile and the number extensions know the page by.
    inspected: (ProfileHandle, i32),
    /// The front end's address, before the panel it opens on.
    address: String,
    front: OwnedView,
    _session: OwnedProfile,
    window: Rc<Window>,
    /// The front end, or the panel shown in its place.
    content: Cell<ChildId>,
    /// The id of that panel.
    shown: RefCell<Option<String>>,
    /// Each panel, with its page once it was shown.
    panels: RefCell<Vec<(DevToolsPanel, Option<OwnedView>)>>,
    bar: RefCell<Option<(ScriptedPage<'static>, ChildId)>>,
}

impl Drop for DevTools {
    fn drop(&mut self) {
        let _ = self.page.stop_devtools();
        let (profile, tab) = self.inspected;
        extensions::devtools_close(profile.raw(), tab);
    }
}

impl DevTools {
    /// Where the front end or a panel goes.
    fn place(&self) -> Rect {
        let (width, height) = self.window.content_size();
        let top = if self.bar.borrow().is_some() { BAR } else { 0. };
        Rect::new(0., top, width, (height - top).max(1.))
    }

    fn lay_out(&self) -> Result<()> {
        let place = self.place();
        if let Some((_, bar)) = &*self.bar.borrow() {
            self.window
                .set_child_frame(*bar, Rect::new(0., 0., place.width, BAR))?;
        }
        Ok(self.window.set_child_frame(self.content.get(), place)?)
    }

    #[expect(clippy::cast_possible_truncation, reason = "window geometry in points")]
    fn view_state(&self, panel: bool, visibility: ViewVisibility) -> ViewState {
        let place = self.place();
        let scale = self.window.backing_scale() as f32;
        let mut state = ViewState::new(place.width as f32, place.height as f32, scale);
        state.visibility = visibility;
        state.tab = panel.then(|| extensions::inspecting(self.inspected.1));
        state
    }

    /// The page on screen, and whether it is a panel's.
    fn on_screen(&self) -> (ViewHandle, bool) {
        let shown = self.shown.borrow();
        let panels = self.panels.borrow();
        panels
            .iter()
            .find(|(panel, _)| Some(&panel.id) == shown.as_ref())
            .and_then(|(_, view)| Some((view.as_ref()?.handle(), true)))
            .unwrap_or_else(|| (self.front.handle(), false))
    }

    fn tell(&self, event: &str) {
        let shown = self.shown.borrow();
        let panels = self.panels.borrow();
        let mut panels = panels.iter().map(|(panel, _)| panel);
        if let Some(panel) = panels.find(|panel| Some(&panel.id) == shown.as_ref()) {
            let event = format!("devtools.panels.panel.{}.{event}", panel.id);
            extensions::send_event(self.inspected.0.raw(), &panel.extension, &event, "[]");
        }
    }

    /// Shows the panel `id`, or the front end.
    fn show(&self, id: Option<&str>) -> Result<()> {
        if self.shown.borrow().as_deref() == id {
            return Ok(());
        }
        if let Some((panel, view)) = (self.panels.borrow_mut().iter_mut())
            .find(|(panel, view)| view.is_none() && Some(&*panel.id) == id)
        {
            let state = self.view_state(true, ViewVisibility::Visible);
            let config =
                ViewConfig::new(self.inspected.0, &panel.url, state).kind(ViewKind::DevTools);
            *view = Some(ViewHandle::create_with(&config, |_| {})?);
        }
        self.tell("onHidden");
        let (old, panel) = self.on_screen();
        self.window.unmount(self.content.get())?;
        old.set_state(self.view_state(panel, ViewVisibility::Hidden))?;
        self.shown.replace(id.map(ToOwned::to_owned));
        let (new, panel) = self.on_screen();
        new.set_state(self.view_state(panel, ViewVisibility::Visible))?;
        self.content
            .set(self.window.mount_view(&new, self.place())?);
        self.tell("onShown");
        Ok(())
    }

    /// Follows the panels extensions add and take back.
    fn follow_panels(self: &Rc<Self>, app: &App) -> Result<()> {
        let (profile, tab) = self.inspected;
        let (now, asked) = extensions::devtools_panels(profile.raw(), tab);
        let known = |id: &str| now.iter().any(|panel| panel.id == id);
        let gone = (self.shown.borrow().as_deref()).is_some_and(|shown| !known(shown));
        if gone {
            self.show(None)?;
        }
        let changed = !(self.panels.borrow().iter())
            .map(|(panel, _)| panel)
            .eq(&now);
        if changed {
            let mut old = self.panels.take();
            let mut keep = |panel: &DevToolsPanel| {
                let same = old.iter_mut().find(|(known, _)| known == panel);
                same.and_then(|(_, view)| view.take())
            };
            let panels = now.into_iter().map(|panel| (keep(&panel), panel));
            let panels = panels.map(|(view, panel)| (panel, view)).collect();
            self.panels.replace(panels);
            self.follow_bar(app)?;
        }
        if asked.is_some() {
            self.show(asked.as_deref())?;
        }
        if changed || asked.is_some() {
            self.name_panels()?;
        }
        Ok(())
    }

    /// The bar is there as long as there are panels.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "window geometry in points"
    )]
    fn follow_bar(self: &Rc<Self>, app: &App) -> Result<()> {
        let wanted = !self.panels.borrow().is_empty();
        if wanted == self.bar.borrow().is_some() {
            return Ok(());
        }
        if !wanted {
            if let Some((_, child)) = &*self.bar.borrow() {
                self.window.unmount(*child)?;
            }
            self.bar.take();
            return self.lay_out();
        }
        let (width, _) = self.window.content_size();
        let size = Size {
            width: width as u32,
            height: BAR as u32,
            scale: self.window.backing_scale() as f32,
            insets: [0.0; 4],
        };
        let page = app.context.load_script_file(
            &app.package.resource("build/chrome-ui"),
            "panels.html",
            &["core"],
            &[],
            size,
        )?;
        let place = Rect::new(0., 0., width, BAR);
        let child = self.window.mount_ui_page(&page.ui_handle(), place)?;
        self.bar.replace(Some((page, child)));
        let weak = Rc::downgrade(self);
        self.window.on_ui_page_message(child, move |ui| {
            let mut chosen = None;
            let _ = ui.drain_messages(|_, at| chosen = at.parse::<usize>().ok());
            if let Some((tools, at)) = weak.upgrade().zip(chosen) {
                tools.choose(at).unwrap_or_else(Host::alert);
            }
        })?;
        self.lay_out()
    }

    /// Shows what the bar has at `at`: the front end first, then each panel.
    fn choose(&self, at: usize) -> Result<()> {
        let id = at.checked_sub(1).and_then(|at| {
            let panels = self.panels.borrow();
            panels.get(at).map(|(panel, _)| panel.id.clone())
        });
        self.show(id.as_deref())
    }

    fn name_panels(&self) -> Result<()> {
        let bar = self.bar.borrow();
        let Some((page, child)) = &*bar else {
            return Ok(());
        };
        let shown = self.shown.borrow();
        let panels = self.panels.borrow();
        let mut titles = vec![Value::String("DevTools".into())];
        titles.extend((panels.iter()).map(|(panel, _)| Value::String(panel.title.as_str().into())));
        let at = panels
            .iter()
            .position(|(panel, _)| Some(&panel.id) == shown.as_ref());
        let at = at.map_or(0, |at| at + 1);
        let titles = Value::Array(titles);
        let json = format!(r#"{{"titles":{titles},"shown":{at}}}"#);
        page.ui_handle().call_global(0, "show", &json)?;
        Ok(self.window.request_child_frame(*child)?)
    }
}

impl App {
    fn close_devtools(&self, over: impl Fn(&DevTools) -> bool) {
        let closed: Vec<_> = self
            .devtools
            .borrow_mut()
            .extract_if(.., |tools| over(tools))
            .collect();
        drop(closed);
    }

    /// The front ends that are open.
    pub(crate) fn devtools_views(&self) -> Vec<ViewHandle> {
        let open = self.devtools.borrow();
        open.iter().map(|tools| tools.front.handle()).collect()
    }

    /// The bar of the first that has one, and the panel it shows.
    pub(crate) fn devtools_panel(&self) -> Option<(Rc<Window>, ChildId, Option<ViewHandle>)> {
        let open = self.devtools.borrow();
        open.iter().find_map(|tools| {
            let child = tools.bar.borrow().as_ref()?.1;
            let (view, panel) = tools.on_screen();
            Some((Rc::clone(&tools.window), child, panel.then_some(view)))
        })
    }

    /// Closes those of pages that are gone.
    pub(crate) fn settle_devtools(&self) {
        self.close_devtools(|tools| tools.page.state().is_err());
    }

    pub(crate) fn follow_panels(&self) {
        let open = self.devtools.borrow().clone();
        for tools in open {
            tools.follow_panels(self).unwrap_or_else(Host::alert);
        }
    }
}

/// The file of the front end at `path`, which holds a query.
fn file(root: &Path, request: &AppRequest) -> AppResponse {
    let path = request.path.split('?').next().unwrap_or_default();
    // Stitch opens an application at its index alone.
    let path = match path.trim_start_matches('/') {
        "index.html" => "devtools_app.html",
        path => path,
    };
    let path = Path::new(path);
    let inside = path
        .components()
        .all(|part| matches!(part, Component::Normal(_)));
    let body = inside
        .then(|| std::fs::read(root.join(path)).ok())
        .flatten();
    let kind = match path.extension().and_then(|kind| kind.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("avif") => "image/avif",
        Some("wasm") => "application/wasm",
        _ => "application/octet-stream",
    };
    AppResponse {
        status: if body.is_some() { 200 } else { 404 },
        content_type: kind.to_owned(),
        headers: Vec::new(),
        body: body.unwrap_or_default(),
    }
}

/// The front end's own address from the one Chrome's has, for the same socket.
fn address(origin: &str, served: &str) -> Option<String> {
    let socket = served
        .split(['?', '&'])
        .find(|part| part.starts_with("ws="))?;
    Some(format!("{origin}/index.html?{socket}"))
}

impl Host {
    /// Shows DevTools on the page, at `panel`.
    #[expect(clippy::cast_possible_truncation, reason = "window geometry in points")]
    pub(crate) fn inspect(&self, panel: &str) -> Result<()> {
        let Some(page) = self.navigation_target() else {
            return Ok(());
        };
        let open = &self.app.devtools;
        if let Some(tools) = open.borrow().iter().find(|tools| tools.page == page) {
            let url = format!("{}&panel={panel}", tools.address);
            tools.front.handle().navigate(Navigate::Load {
                url: &url,
                replace: true,
            })?;
            tools.show(None)?;
            tools.name_panels()?;
            tools.window.focus();
            return Ok(());
        }
        let root = self.app.package.resource("Vendor/devtools-frontend");
        let root = root
            .canonicalize()
            .map_err(|_| "make devtools-frontend has not run")?;
        let session = self.app.profiles.tool(false)?;
        let origin = session
            .handle()
            .serve_app(move |request| file(&root, &request))?;
        let address = address(&origin, &page.serve_devtools(&origin)?).ok_or("no socket")?;
        let window = (self.app.create)(&WindowConfig {
            title: format!("DevTools - {}", page.state()?.url()),
            width: 1000.,
            height: 700.,
            frame_name: Some("DevTools".into()),
            ..WindowConfig::default()
        })?;
        let window = Rc::new(window);
        let (width, height) = window.content_size();
        let state = ViewState::new(width as f32, height as f32, window.backing_scale() as f32);
        let url = format!("{address}&panel={panel}");
        let config = ViewConfig::new(session.handle(), &url, state);
        let view = ViewHandle::create_with(&config, |_| {})?;
        let content = window.mount_view(&view.handle(), Rect::new(0., 0., width, height))?;
        window.on_script(|call| scripts::nothing(&call))?;
        let number = page.state()?.extension_tab_id();
        let number = number.and_then(|number| number.try_into().ok());
        let profile = self.session(self.private_space())?;
        let tools = Rc::new(DevTools {
            page,
            inspected: (profile, number.unwrap_or_default()),
            address,
            front: view,
            _session: session,
            window,
            content: Cell::new(content),
            shown: RefCell::default(),
            panels: RefCell::default(),
            bar: RefCell::default(),
        });
        let shown: Weak<DevTools> = Rc::downgrade(&tools);
        tools.window.on_event(move |event| match event {
            WindowEvent::Resize { .. } => {
                if let Some(tools) = shown.upgrade() {
                    let _ = tools.lay_out();
                }
            }
            // The window ends once its own event is over.
            WindowEvent::CloseRequested => WindowApp::post(move || {
                if let Some(app) = addons::app() {
                    app.close_devtools(|tools| tools.page == page);
                }
            }),
            _ => {}
        });
        tools.window.focus();
        let (profile, number) = tools.inspected;
        open.borrow_mut().push(tools);
        extensions::devtools_open(profile.raw(), number);
        Ok(())
    }

    /// Shows DevTools, then selects the element of the next click on the page.
    pub(super) fn inspect_element(&self) -> Result<()> {
        self.inspect("elements")?;
        let Some(page) = self.navigation_target() else {
            return Ok(());
        };
        page.evaluate(include_str!("pick.js"), move |point| {
            if let Some([x, y]) = point.ok().and_then(|point| super::numbers(&point)) {
                let _ = page.inspect_at(x, y);
            }
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_front_end_serves_its_own_files_only() {
        let root = std::env::temp_dir().join(format!("lilo-devtools-{}", std::process::id()));
        std::fs::create_dir_all(root.join("files/panels")).unwrap();
        std::fs::write(root.join("files/panels/a.js"), "1").unwrap();
        std::fs::write(root.join("files/devtools_app.html"), "3").unwrap();
        std::fs::write(root.join("secret"), "2").unwrap();
        let get = |path: &str| {
            let request = AppRequest {
                method: "GET".into(),
                path: path.into(),
                body: Vec::new(),
                range: None,
                if_none_match: None,
            };
            let answer = file(&root.join("files"), &request);
            (answer.status, answer.body)
        };
        assert_eq!(get("/panels/a.js?v=1"), (200, b"1".to_vec()));
        assert_eq!(get("/index.html?ws=1"), (200, b"3".to_vec()));
        for path in ["/../secret", "/panels/../../secret", "/none.js", "/"] {
            assert_eq!(get(path).0, 404, "{path}");
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_front_end_keeps_the_socket_of_chrome_s() {
        let served = "devtools://devtools/bundled/devtools_app.html?ws=127.0.0.1:9/page/ab&x=1";
        assert_eq!(
            address("https://tools.example", served).unwrap(),
            "https://tools.example/index.html?ws=127.0.0.1:9/page/ab"
        );
        assert_eq!(
            address("https://tools.example", "devtools://devtools/"),
            None
        );
    }
}
