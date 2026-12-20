//! A single Stitch window. The interface owns the layout of its named surfaces.
mod addons;
mod surfaces;
use lilo_core::{
    chrome,
    handler::{Core, session::apply_zoom, tabs::parse_id, ui},
    page,
};
use lilo_store::history::site_host;
use lilo_store::tabs::{Field, Id, Section, SpaceProps, Tab};
use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use stitch_sdk::window::{
    ChildId, META, MenuAction, MenuItem, Rect, SHIFT, Shortcut, TitlebarStyle, Window, WindowApp,
    WindowConfig, WindowEvent, standard_menu_bar,
};
use stitch_sdk::{
    Context, EngineConfig, EngineHandle, Navigate, OwnedProfile, ProfileConfig, ProfileHandle,
    ScriptedPage, Size, ViewHandle,
    json::{self, Value},
};
use surfaces::Surface;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const WINDOW: u64 = 1;
const SPACE: Id = 1;
const ADDRESS: &[u8] = br#"{"event":"openCommandBar","selectAll":true}"#;

struct Host {
    core: Core,
    window: Window,
    child: ChildId,
    profile: OwnedProfile,
    _engine: EngineHandle,
    page: Surface,
    glance: Surface,
    peek: Surface,
    extension: Surface,
    addons: addons::Catalog,
    ready: Cell<bool>,
    closed: Cell<bool>,
    on_ready: Cell<Option<Box<dyn FnOnce()>>>,
}

pub struct Browser<'a> {
    host: Rc<Host>,
    _page: ScriptedPage<'a>,
}

impl std::fmt::Debug for Browser<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Browser")
            .field("shown", &self.host.page.view())
            .finish_non_exhaustive()
    }
}

fn menus(app: &WindowApp) -> Result<()> {
    let mut bar = standard_menu_bar("Lilo", false);
    if let Some(MenuItem::Submenu { items, .. }) = bar.get_mut(1) {
        for item in &mut *items {
            if let MenuItem::Item {
                action: MenuAction::CloseWindow,
                shortcut: Some(key),
                ..
            } = item
            {
                key.modifiers |= SHIFT;
            }
        }
        let commands = [
            ("New Tab", "createTab", "t"),
            ("Close Tab", "closeTab", "w"),
            ("Open Location", "address", "l"),
            ("Zoom In", "zoomIn", "="),
            ("Zoom Out", "zoomOut", "-"),
            ("Actual Size", "zoomReset", "0"),
            ("Reload", "reload", "r"),
            ("Back", "goBack", "["),
            ("Forward", "goForward", "]"),
        ];
        items.splice(
            0..0,
            commands.map(|(title, id, key)| {
                MenuItem::new(
                    title,
                    MenuAction::Command(id.into()),
                    Some(Shortcut {
                        key: key.into(),
                        modifiers: META,
                    }),
                )
            }),
        );
    }
    app.set_menu_bar(&bar)?;
    Ok(())
}

impl<'a> Browser<'a> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "Stitch returns positive window dimensions in points"
    )]
    pub fn open(app: &Rc<WindowApp>, context: &'a Context, dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let core = Core::open(dir, |_| {})?;
        core.edit_tabs(|tabs, _| {
            if tabs.space(SPACE).is_none() {
                tabs.put_space_props(
                    SPACE,
                    SpaceProps {
                        name: "Lilo".into(),
                        icon: "🌐".into(),
                        color: "#5865f2".into(),
                        color_mode: "fixed".into(),
                        material: "solid".into(),
                        ..SpaceProps::default()
                    },
                );
            }
            tabs.show(WINDOW, Some(SPACE));
            Ok(())
        })?;
        let initial = core.initial_state(WINDOW, SPACE)?;
        let boot = format!("window.__liloBootstrapEvents=[{initial}];");
        let window = Window::new(&WindowConfig {
            title: "Lilo".into(),
            titlebar: TitlebarStyle::Hidden,
            ..WindowConfig::default()
        })?;
        let (width, height) = window.content_size();
        let size = Size {
            width: width as u32,
            height: height as u32,
            scale: window.backing_scale() as f32,
        };
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../build/chrome-ui")
            .canonicalize()?;
        let page = context.load_script_file(
            &root,
            "index.html",
            &["lilo", "core"],
            &[("boot.js", &boot)],
            size,
        )?;
        let child = window.mount_ui_page(&page.ui_handle(), Rect::new(0., 0., width, height))?;
        let helpers = match std::env::var_os("LILO_HELPERS") {
            Some(path) => path.into(),
            None => std::env::current_exe()?.with_file_name(""),
        };
        let engine = EngineHandle::create(&EngineConfig::new(
            &helpers.join("stitch-helper"),
            &helpers.join("stitch-media"),
            &helpers.join("stitch-rtc"),
            &helpers.join("stitch-gpu"),
        ))?;
        let mut config = ProfileConfig {
            languages: &["en-US"],
            ..ProfileConfig::default()
        };
        config.options.remote = true;
        let (profile, events) = ProfileHandle::create(&engine, &config)?;
        lilo_core::extensions::register_profile(profile.handle().raw(), false, Some(&core));
        lilo_core::session::configure(&core.settings, profile.handle().raw(), vec!["en-US".into()]);
        let host = Rc::new(Host {
            core,
            window,
            child,
            profile,
            _engine: engine,

            page: Surface::new("page"),
            glance: Surface::new("glance"),
            peek: Surface::new("peek"),
            extension: Surface::new("extension"),
            addons: addons::Catalog::new(events),
            ready: Cell::default(),
            closed: Cell::default(),
            on_ready: Cell::default(),
        });
        chrome::attach(WINDOW, page.raw());
        let weak = Rc::downgrade(&host);
        host.window.on_ui_page_message(child, move |ui| {
            if let Some(host) = weak.upgrade() {
                host.drain(ui);
            }
        })?;
        let weak = Rc::downgrade(&host);
        let application = Rc::downgrade(app);
        host.window.on_event(move |event| match event {
            WindowEvent::Resize { width, height } => {
                if let Some(host) = weak.upgrade() {
                    let _ = host
                        .window
                        .set_child_frame(child, Rect::new(0., 0., width, height));
                }
            }
            WindowEvent::Focus(focused) => chrome::send(
                WINDOW,
                format!(r#"{{"event":"windowFocusChanged","focused":{focused}}}"#).as_bytes(),
            ),
            WindowEvent::Fullscreen(full) => chrome::send(
                WINDOW,
                format!(r#"{{"event":"windowFullscreenChanged","isFullscreen":{full}}}"#)
                    .as_bytes(),
            ),
            WindowEvent::CloseRequested => {
                if let Some(app) = application.upgrade() {
                    app.stop();
                }
            }
        });
        menus(app)?;
        let weak = Rc::downgrade(&host);
        app.on_menu_command(move |action| {
            if let Some(host) = weak.upgrade() {
                host.dispatch(action, &Value::Null);
            }
        });
        let weak = Rc::downgrade(&host);
        app.on_terminate(move || {
            if let Some(host) = weak.upgrade() {
                host.shutdown();
            }
        });

        host.window.focus();
        host.drain(page.ui_handle());
        host.window.request_child_frame(child)?;
        host.show()?;
        Ok(Self { host, _page: page })
    }
    pub fn on_ready(&self, f: impl FnOnce() + 'static) {
        if self.host.ready.get() {
            f();
        } else {
            self.host.on_ready.set(Some(Box::new(f)));
        }
    }
    pub fn active(&self) -> Option<Id> {
        self.host.active()
    }
    pub fn view(&self) -> Option<ViewHandle> {
        self.host.page.view()
    }
    pub fn peek(&self) -> Option<ViewHandle> {
        self.host.peek.view()
    }
    pub fn window(&self) -> &Window {
        &self.host.window
    }
    pub fn child(&self) -> ChildId {
        self.host.child
    }
    pub fn command(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        self.host.command(action, payload)
    }
}

impl Drop for Browser<'_> {
    fn drop(&mut self) {
        self.host.shutdown();
    }
}

impl Host {
    fn shutdown(&self) {
        if self.closed.replace(true) {
            return;
        }
        chrome::attach(WINDOW, 0);
        let _ = self.window.unmount(self.child);
        let _ = self.peek.destroy();
        let _ = self.extension.destroy();
        if let Err(error) = self.core.save_session() {
            let _ = stitch_sdk::window::Dialog::alert("Lilo", &error.to_string());
        }
        lilo_core::session::end(self.profile.handle().raw());
        self.window.hide();
        lilo_store::drain();
    }

    fn active(&self) -> Option<Id> {
        self.core.with_tabs(|tabs| tabs.active(WINDOW, SPACE))
    }
    fn drain(&self, ui: stitch_sdk::app::UiPageHandle) {
        // Stitch borrows the page registry during drain_messages. Only dispatch once
        // it has returned so handlers can embed a view or reply to the same page.
        let mut batch = Vec::new();
        let _ = ui.drain_messages(|channel, raw| {
            if raw.len() <= 1024 * 1024 {
                batch.push((channel == "core", raw.to_owned()));
            }
        });
        for (core, raw) in batch {
            let Ok(msg) = json::parse(&raw) else { continue };
            let Some(action) = msg.get("action").and_then(Value::as_str) else {
                continue;
            };
            if ui::handles(action, core) {
                if let Value::Object(mut fields) = msg {
                    fields.push(("window".into(), Value::Int(1)));
                    let reply = self.core.dispatch(Ok(Value::Object(fields)));
                    if reply.starts_with(br#"{"event":"#) {
                        chrome::send(WINDOW, &reply);
                    }
                }
            } else {
                self.dispatch(action, msg.get("payload").unwrap_or(&Value::Null));
            }
        }
    }

    fn dispatch(&self, action: &str, payload: &Value<'_>) {
        if let Err(error) = self.command(action, payload) {
            let _ = stitch_sdk::window::Dialog::alert("Lilo", &error.to_string());
        }
    }

    fn command(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        self.addons.finish();
        let text = |key| payload.get(key).and_then(Value::as_str);
        let id = || text("id").and_then(parse_id);
        let url = text("url").unwrap_or_default().trim();
        if !(url.is_empty()
            || url.starts_with("https://")
            || url.starts_with("http://")
            || url == "about:blank")
        {
            return Ok(());
        }
        match action {
            "chromeVisualReady" => {
                self.ready.set(true);
                if let Some(f) = self.on_ready.take() {
                    f();
                }
            }
            "focusPage" if self.page.view().is_some() => {
                self.window.focus_embedded(self.child, self.page.name)?;
            }
            "focusPeek" if self.peek.view().is_some() => {
                self.window.focus_embedded(self.child, self.peek.name)?;
            }
            "loadUnpackedExtension" => self.pick_extension()?,
            "openExtensionPopup" => {
                if let Some(id) = text("id") {
                    self.open_extension(id)?;
                }
            }
            "focusExtensionSurface" if self.extension.view().is_some() => self
                .window
                .focus_embedded(self.child, self.extension.name)?,
            "closeExtensionSurface" => self.close_extension()?,
            "closeTab" if matches!(payload, Value::Null) && self.extension.view().is_some() => {
                self.close_extension()?;
            }
            "peekURL" if !url.is_empty() => self.peek_url(url)?,
            "closePeek" => self.close_peek()?,
            "closeTab" if matches!(payload, Value::Null) && self.peek.view().is_some() => {
                self.close_peek()?;
            }
            "openPeek" => {
                if let Some(view) = self.peek.view() {
                    self.new_tab(view.state()?.url(), false, Some(view))?;
                }
            }
            "address" => {
                self.close_peek()?;
                if let Some(view) = self.page.view() {
                    self.window.focus_embedded(self.child, "")?;
                    let mut msg =
                        br#"{"event":"openCommandBar","selectAll":true,"prefill":"#.to_vec();
                    json::string(&mut msg, view.state()?.url());
                    msg.push(b'}');
                    chrome::send(WINDOW, &msg);
                } else {
                    chrome::send(WINDOW, ADDRESS);
                }
            }
            "createTab" | "navigate" if action == "createTab" || self.active().is_none() => {
                let background = payload.get("background").is_some_and(Value::truthy);
                self.new_tab(url, background, None)?;
            }
            "navigate" if !url.is_empty() => {
                if let Some(id) = self.active() {
                    if let Some(view) = self.page.view() {
                        view.navigate(Navigate::Load {
                            url,
                            replace: false,
                        })?;
                    }
                    self.core
                        .edit_tabs(|tabs, _| tabs.update(id, &[(Field::Url, Some(url))]))?;
                    self.show()?;
                }
            }
            "bookmarkTab" | "unbookmarkTab" | "unpinTab" => {
                if let Some(id) = id() {
                    self.core.edit_tabs(|tabs, now| match action {
                        "unpinTab" => tabs.set_pinned(id, false, now),
                        _ => tabs.set_bookmarked(id, action == "bookmarkTab", now),
                    })?;
                }
            }
            "showTabGlance" => {
                let target = text("tabId")
                    .and_then(parse_id)
                    .filter(|id| Some(*id) != self.active());
                self.bind(&self.glance, target)?;
                if self.glance.view().is_none() {
                    Self::end_glance();
                }
            }
            "hideTabGlance" => self.bind(&self.glance, None)?,
            "switchTab" => {
                if let Some(id) = id().filter(|id| Some(*id) != self.active()) {
                    self.close_peek()?;
                    self.core
                        .edit_tabs(|tabs, now| tabs.activate(WINDOW, SPACE, id, now))?;
                    self.show()?;
                }
            }
            "closeTab" => {
                if let Some(id) = if matches!(payload, Value::Null) {
                    self.active()
                } else {
                    id()
                } {
                    self.core
                        .edit_tabs(|tabs, now| tabs.close(id, true, &[], now))?;
                    self.show()?;
                    if self.glance.view().is_some() && self.glance.view() == page::view(id) {
                        self.bind(&self.glance, None)?;
                        Self::end_glance();
                    }
                    if let Some(view) = page::detach(id) {
                        view.destroy()?;
                    }
                    self.core.forget_history(SPACE, id)?;
                }
            }
            "zoomIn" | "zoomOut" | "zoomReset" => {
                if let Some(view) = self.page.view() {
                    let site = site_host(view.state()?.url());
                    let current = self.core.zoom(&site, None).unwrap_or(1.);
                    let factor = match action {
                        "zoomIn" => current + 0.1,
                        "zoomOut" => current - 0.1,
                        _ => 1.,
                    }
                    .clamp(0.25, 5.);
                    apply_zoom(view, factor)?;
                    self.core.dispatch(Ok(Value::Object(vec![
                        ("action".into(), Value::String("zoom.set".into())),
                        (
                            "payload".into(),
                            Value::Object(vec![
                                ("host".into(), Value::String(site.into())),
                                ("zoom".into(), Value::Number(factor)),
                                ("default".into(), Value::Int(1)),
                            ]),
                        ),
                    ])));
                    chrome::send(
                        WINDOW,
                        format!(r#"{{"event":"zoomChanged","level":{factor}}}"#).as_bytes(),
                    );
                }
            }
            "getZoomLevels" => {
                chrome::send(WINDOW, &self.core.handle(br#"{"action":"zoom.state"}"#));
            }
            "reload" | "goBack" | "goForward" | "stopLoading" => {
                if let Some(view) = self.peek.view().or_else(|| self.page.view()) {
                    view.navigate(match action {
                        "reload" => Navigate::Reload,
                        "goBack" => Navigate::Go(-1),
                        "goForward" => Navigate::Go(1),
                        _ => Navigate::Stop,
                    })?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn new_tab(&self, url: &str, background: bool, adopt: Option<ViewHandle>) -> Result<()> {
        if !background && adopt.is_none() {
            self.close_peek()?;
        }
        let id = self.core.edit_tabs(|tabs, now| {
            let mut tab = Tab::default();
            tab.set(Field::Url, Some(url));
            let mut id = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            while tabs.node(id).is_some() {
                id += 1;
            }
            tabs.create_tab(
                SPACE,
                id,
                tab,
                Section::Unpinned,
                (!background).then_some(WINDOW),
                now,
            )?;
            Ok(id)
        })?;
        if let Some(view) = adopt {
            page::attach(id, view);
        }
        if !background {
            self.show()?;
            if url.is_empty() && adopt.is_none() {
                self.command("address", &Value::Null)?;
            }
        }
        Ok(())
    }

    fn end_glance() {
        chrome::send(WINDOW, br#"{"event":"tabGlanceEnded"}"#);
    }
}
