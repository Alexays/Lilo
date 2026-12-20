//! A single Stitch window. The interface owns the layout of its named surfaces.
use lilo_core::{
    chrome,
    handler::{
        Core,
        tabs::{SIDEBAR_ACTIONS, parse_id},
    },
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
    ScriptedPage, Size, ViewConfig, ViewHandle, ViewState, ViewVisibility,
    json::{self, Value},
};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const WINDOW: u64 = 1;
const SPACE: Id = 1;
const ADDRESS: &[u8] = br#"{"event":"openCommandBar","selectAll":true}"#;

struct Surface {
    name: &'static str,
    shown: Cell<Option<Id>>,
}

impl Surface {
    const fn new(name: &'static str) -> Self {
        Self {
            name,
            shown: Cell::new(None),
        }
    }

    fn view(&self) -> Option<ViewHandle> {
        page::view(self.shown.get()?)
    }
}

struct Host {
    core: Core,
    window: Window,
    child: ChildId,
    profile: OwnedProfile,
    _engine: EngineHandle,
    page: Surface,
    glance: Surface,
    ready: Cell<bool>,
    on_ready: Cell<Option<Box<dyn FnOnce()>>>,
}

pub struct Browser<'a> {
    host: Rc<Host>,
    _page: ScriptedPage<'a>,
}

impl std::fmt::Debug for Browser<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Browser")
            .field("shown", &self.host.page.shown)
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
        let helpers = std::env::var_os("LILO_HELPERS")
            .map(std::path::PathBuf::from)
            .unwrap_or(
                std::env::current_exe()?
                    .parent()
                    .ok_or("no binary directory")?
                    .to_owned(),
            );
        let engine = EngineHandle::create(&EngineConfig::new(
            &helpers.join("stitch-helper"),
            &helpers.join("stitch-media"),
            &helpers.join("stitch-rtc"),
            &helpers.join("stitch-gpu"),
        ))?;
        let profile = ProfileHandle::create(
            &engine,
            &ProfileConfig {
                directory: None,
                options: stitch_sdk::ProfileOptions::default(),
                cookie_key: &[],
                languages: &["en-US"],
            },
        )?
        .0;
        core.attach_stitch_profile(profile.handle().raw());
        let host = Rc::new(Host {
            core,
            window,
            child,
            profile,
            _engine: engine,

            page: Surface::new("page"),
            glance: Surface::new("glance"),
            ready: Cell::default(),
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
            WindowEvent::Focus(focused) if weak.strong_count() > 0 => {
                chrome::send(
                    WINDOW,
                    if focused {
                        br#"{"event":"windowFocusChanged","focused":true}"#
                    } else {
                        br#"{"event":"windowFocusChanged","focused":false}"#
                    },
                );
            }
            WindowEvent::CloseRequested => {
                if let Some(app) = application.upgrade() {
                    app.stop();
                }
            }
            WindowEvent::Focus(_) | WindowEvent::Fullscreen(_) => {}
        });
        menus(app)?;
        let weak = Rc::downgrade(&host);
        app.on_menu_command(move |action| {
            if let Some(host) = weak.upgrade() {
                host.dispatch(action, &Value::Null);
            }
        });
        app.on_terminate(|| lilo_store::drain());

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
        chrome::attach(WINDOW, 0);
        let host = &self.host;
        let _ = host.window.unmount(host.child);
        for view in page::drain() {
            let _ = view.destroy_for_window_close();
        }
        host.window.hide();
        lilo_store::drain();
    }
}

impl Host {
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
            if core
                && action != "switchTab"
                && (SIDEBAR_ACTIONS.contains(&action)
                    || matches!(
                        action,
                        "searchHistory"
                            | "getRecentHistory"
                            | "deleteHistoryEntry"
                            | "loadHistoryPage"
                            | "loadHistoryDiff"
                            | "closeHistoryPage"
                            | "deleteHistoryRows"
                            | "deleteHistorySite"
                    ))
            {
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
            "focusPage" if self.page.shown.get().is_some() => {
                self.window.focus_embedded(self.child, self.page.name)?;
            }
            "address" => {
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
                self.core.edit_tabs(|tabs, now| {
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
                    )
                })?;
                if !background {
                    self.show()?;
                    if url.is_empty() {
                        self.command("address", &Value::Null)?;
                    }
                }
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
                if self.glance.shown.get().is_none() {
                    Self::end_glance();
                }
            }
            "hideTabGlance" => self.bind(&self.glance, None)?,
            "switchTab" => {
                if let Some(id) = id().filter(|id| Some(*id) != self.active()) {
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
                    if self.glance.shown.get() == Some(id) {
                        self.bind(&self.glance, None)?;
                        Self::end_glance();
                    }
                    if let Some(view) = page::detach(id) {
                        view.destroy()?;
                    }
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
                if let Some(view) = self.page.view() {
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

    fn end_glance() {
        chrome::send(WINDOW, br#"{"event":"tabGlanceEnded"}"#);
    }

    fn show(&self) -> Result<()> {
        let active = self.active();
        self.bind(&self.page, active)?;
        // Stitch transfers an existing handle between names in one embed call.
        if active.is_some() && self.glance.shown.get() == active {
            self.glance.shown.set(None);
            Self::end_glance();
        }
        Ok(())
    }

    #[expect(clippy::cast_possible_truncation, reason = "window geometry in points")]
    fn bind(&self, slot: &Surface, active: Option<Id>) -> Result<()> {
        if active == slot.shown.get() {
            return Ok(());
        }
        let (width, height) = self.window.content_size();
        let mut state = ViewState::new(
            width as f32,
            height as f32,
            self.window.backing_scale() as f32,
        );
        let old = slot.view();

        let mut next = active.and_then(|id| page::view(id).map(|view| (id, view)));
        if next.is_none()
            && let Some(id) = active
        {
            let url = self.core.with_tabs(|tabs| {
                tabs.node(id)?
                    .tab()?
                    .get(Field::Url)
                    .filter(|url| !url.is_empty())
                    .map(str::to_owned)
            });
            if let Some(url) = url {
                let view =
                    ViewHandle::create(&ViewConfig::new(self.profile.handle(), &url, state))?;
                page::attach(id, view);
                if let Some(zoom) = self.core.zoom(&site_host(&url), None) {
                    apply_zoom(view, zoom)?;
                }
                next = Some((id, view));
            }
        }
        if let Some((_, view)) = next {
            self.window.embed_view(self.child, slot.name, &view)?;
        } else if old.is_some() {
            self.window.unembed_view(self.child, slot.name)?;
        }
        slot.shown.set(next.map(|(id, _)| id));
        if let Some(view) = old {
            state.visibility = ViewVisibility::Frozen;
            view.set_state(state)?;
        }
        Ok(())
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "Stitch takes a bounded f32 scale"
)]
fn apply_zoom(view: ViewHandle, factor: f64) -> stitch_sdk::Result<()> {
    view.set_zoom(factor.clamp(0.25, 5.) as f32)
}
