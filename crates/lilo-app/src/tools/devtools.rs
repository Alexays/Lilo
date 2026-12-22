//! Chromium's DevTools front end on a page, in a window of its own: a private session serves its files, and it talks to
//! the page over a loopback socket Stitch opens for that origin alone.
use crate::{Host, Result, addons, scripts, windows::App};
use std::{
    path::{Component, Path},
    rc::Rc,
};
use stitch_sdk::{
    AppRequest, AppResponse, Navigate, OwnedProfile, OwnedView, ViewConfig, ViewHandle, ViewState,
    window::{Rect, Window, WindowApp, WindowConfig, WindowEvent},
};

pub(crate) struct DevTools {
    page: ViewHandle,
    /// The front end's address, before the panel it opens on.
    address: String,
    view: OwnedView,
    _session: OwnedProfile,
    window: Rc<Window>,
}

impl Drop for DevTools {
    fn drop(&mut self) {
        let _ = self.page.stop_devtools();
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

    pub(crate) fn devtools_views(&self) -> Vec<ViewHandle> {
        let open = self.devtools.borrow();
        open.iter().map(|tools| tools.view.handle()).collect()
    }

    /// Closes those of pages that are gone.
    pub(crate) fn settle_devtools(&self) {
        self.close_devtools(|tools| tools.page.state().is_err());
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
    pub(super) fn inspect(&self, panel: &str) -> Result<()> {
        let Some(page) = self.navigation_target() else {
            return Ok(());
        };
        let open = &self.app.devtools;
        if let Some(tools) = open.borrow().iter().find(|tools| tools.page == page) {
            let url = format!("{}&panel={panel}", tools.address);
            tools.view.handle().navigate(Navigate::Load {
                url: &url,
                replace: true,
            })?;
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
        let child = window.mount_view(&view.handle(), Rect::new(0., 0., width, height))?;
        window.on_script(|call| scripts::nothing(&call))?;
        let shown = Rc::downgrade(&window);
        window.on_event(move |event| match event {
            WindowEvent::Resize { width, height } => {
                if let Some(window) = shown.upgrade() {
                    let _ = window.set_child_frame(child, Rect::new(0., 0., width, height));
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
        window.focus();
        open.borrow_mut().push(DevTools {
            page,
            address,
            view,
            _session: session,
            window,
        });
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
