//! A single Stitch window. The interface owns the layout of its named surfaces.
mod addons;
mod address;
mod folder;
mod history;
mod menus;
mod overlays;
mod saved;
mod spaces;
mod surfaces;
mod transfer;
use lilo_core::{
    chrome,
    handler::{
        Core,
        tabs::{ids, parse_id},
        ui,
    },
    page,
};
use lilo_store::import::host;
use lilo_store::tabs::{Field, Id};
use page::web_url;
use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use stitch_sdk::window::{
    ChildId, MenuAction, MenuItem, Rect, TitlebarStyle, Window, WindowApp, WindowConfig,
    WindowEvent,
};
use stitch_sdk::{
    Context, EngineConfig, EngineHandle, OwnedProfile, ProfileConfig, ProfileHandle, ScriptedPage,
    Size, ViewHandle, ViewKind,
    json::{self, Value},
};
use surfaces::Surface;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const WINDOW: u64 = 1;
const GLANCE_ENDED: &[u8] = br#"{"event":"tabGlanceEnded"}"#;

struct Host {
    core: Arc<Core>,
    window: Window,
    child: ChildId,
    profile: OwnedProfile,
    _engine: EngineHandle,
    panes: surfaces::Panes,
    glance: Surface,
    glanced: Cell<Option<Id>>,
    folder: folder::Confirmation,
    peek: Surface,
    extension: Surface,
    addons: Arc<Mutex<addons::Catalog>>,
    shell_open: Cell<bool>,
    ready: Cell<bool>,
    closed: Cell<bool>,
}

pub struct Browser<'a> {
    host: Rc<Host>,
    _page: ScriptedPage<'a>,
}

impl std::fmt::Debug for Browser<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Browser")
            .field("shown", &self.host.page().view())
            .finish_non_exhaustive()
    }
}

impl<'a> Browser<'a> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "Stitch returns positive window dimensions in points"
    )]
    pub fn open(
        app: &Rc<WindowApp>,
        context: &'a Context,
        dir: &Path,
        create: fn(&WindowConfig) -> stitch_sdk::Result<Window>,
        key: fn(&Path) -> std::io::Result<[u8; 32]>,
    ) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let web = dir.join("web");
        let cookie_key = key(&web)?;
        let core = Arc::new(Core::open(dir, |_| {})?);
        let initial = core.restore_window(WINDOW)?;
        let boot = format!("window.__liloBootstrapEvents=[{initial}];");
        let window = create(&WindowConfig {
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
            directory: Some(&web),
            cookie_key: &cookie_key,
            languages: &["en-US"],
            ..ProfileConfig::default()
        };
        config.options.remote = true;
        let addons = Arc::new(Mutex::new(addons::Catalog::open(dir)?));
        let updates = Arc::clone(&addons);
        let owner = Arc::downgrade(&core);
        let profile = ProfileHandle::create_with(&engine, &config, move |mut event| {
            if let Some(core) = owner.upgrade() {
                core.download_events(WINDOW, &mut event.events);
            }
            if event.events.is_empty() {
                return;
            }
            updates
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .update(event);
        })?;
        lilo_core::extensions::register_profile(profile.raw(), false, Some(&core));
        lilo_core::session::configure(&core, profile.raw(), vec!["en-US".into()]);
        let host = Rc::new(Host {
            core,
            window,
            child,
            profile,
            _engine: engine,
            panes: surfaces::Panes::default(),
            glance: Surface::new("glance"),
            glanced: Cell::default(),
            folder: folder::Confirmation::default(),
            peek: Surface::new("peek"),
            extension: Surface::new("extension"),
            addons,
            shell_open: Cell::default(),
            ready: Cell::default(),
            closed: Cell::default(),
        });
        chrome::attach(WINDOW, page.ui_handle());
        let weak = Rc::downgrade(&host);
        host.window.on_ui_page_message(child, move |ui| {
            if let Some(host) = weak.upgrade() {
                host.drain(ui);
            }
        })?;
        let weak = Rc::downgrade(&host);
        let application = Rc::downgrade(app);
        let notify = |event: &str, key: &str, value: bool| {
            let msg = format!(r#"{{"event":"{event}","{key}":{value}}}"#);
            chrome::send(WINDOW, msg.as_bytes());
        };
        host.window.on_event(move |event| match event {
            WindowEvent::Resize { width, height } => {
                if let Some(host) = weak.upgrade() {
                    let frame = Rect::new(0., 0., width, height);
                    let _ = host.window.set_child_frame(child, frame);
                }
            }
            WindowEvent::Focus(focused) => notify("windowFocusChanged", "focused", focused),
            WindowEvent::Fullscreen(full) => {
                notify("windowFullscreenChanged", "isFullscreen", full);
            }
            WindowEvent::CloseRequested => {
                if let Some(app) = application.upgrade() {
                    app.stop();
                }
            }
        });
        app.set_menu_bar(&menus::bar())?;
        app.on_settings(|| chrome::send(WINDOW, br#"{"event":"openSettings"}"#));
        let weak = Rc::downgrade(&host);
        app.on_menu_command(move |action| {
            if let Some(host) = weak.upgrade() {
                host.command(action, &Value::Null)
                    .unwrap_or_else(Host::alert);
            }
        });
        let weak = Rc::downgrade(&host);
        app.on_terminate(move || {
            if let Some(host) = weak.upgrade() {
                host.shutdown();
            }
        });

        host.align_controls();
        host.window.focus();
        host.drain(page.ui_handle());
        host.window.request_child_frame(child)?;
        host.show()?;
        Ok(Self { host, _page: page })
    }
    pub fn ready(&self) -> bool {
        self.host.ready.get()
    }
    pub fn active(&self) -> Option<Id> {
        self.host.active()
    }
    pub fn view(&self) -> Option<ViewHandle> {
        self.host.page().view()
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
    pub fn post(&self, channel: &str, message: &str) {
        self.host.message(channel, message);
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
        chrome::detach(WINDOW);
        let _ = self.window.unmount(self.child);
        self.peek.clear();
        self.extension.clear();
        if let Err(error) = self.core.save_session() {
            let _ = stitch_sdk::window::Dialog::alert("Lilo", &error.to_string());
        }
        lilo_core::session::end(self.profile.raw());
        self.window.hide();
        lilo_store::drain();
    }

    fn active(&self) -> Option<Id> {
        self.core
            .with_tabs(|tabs| tabs.active(WINDOW, tabs.shown_space(WINDOW)?))
    }
    fn align_controls(&self) {
        let compact = ui::layout(&self.core.settings) == ("left", "tabs");
        self.window
            .set_control_position(15, if compact { 22 } else { 26 });
    }
    fn drain(&self, ui: stitch_sdk::app::UiPageHandle) {
        let _ = ui.drain_input(
            |view| self.pane_focused(view),
            |channel, raw| self.message(channel, raw),
        );
    }

    fn message(&self, channel: &str, raw: &str) {
        if self.closed.get() || raw.len() > 1024 * 1024 {
            return;
        }
        let Ok(msg) = json::parse(raw) else { return };
        let Some(action) = msg.get("action").and_then(Value::as_str) else {
            return;
        };
        if ui::handles(action, channel == "core") {
            let setting = action == "setSetting";
            let moved = action == "commitSidebarDrop" && self.panes.multiple();
            let reply = self.core.dispatch(Some(WINDOW), Ok(msg));
            if moved {
                self.panes.mount(self, true).unwrap_or_else(Self::alert);
            }
            if reply.starts_with(br#"{"event":"#) {
                if setting {
                    self.align_controls();
                }
                chrome::send(WINDOW, &reply);
            }
        } else {
            self.command(action, msg.get("payload").unwrap_or(&Value::Null))
                .unwrap_or_else(Self::alert);
        }
    }

    fn alert(error: impl std::fmt::Display) {
        let _ = stitch_sdk::window::Dialog::alert("Lilo", &error.to_string());
    }

    fn command(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let text = |key| payload.get(key).and_then(Value::as_str);
        let id = || text("id").and_then(parse_id);
        let url = text("url").unwrap_or_default().trim();
        if !url.is_empty() && !web_url(url) {
            return Ok(());
        }
        let close_extension = |next| self.dismiss(&self.extension, Self::EXTENSION_CLOSED, next);
        let close_peek = |next| self.dismiss(&self.peek, Self::PEEK_CLOSED, next);
        match action {
            "chromeVisualReady" if !self.ready.replace(true) => {
                self.addons().resume(self.profile.raw());
            }
            "pageShellChanged" => {
                self.shell_changed(payload.get("open").is_some_and(Value::truthy))?;
            }
            "chooseDownloadsFolder" => self.core.choose_downloads_folder(WINDOW)?,
            "requestDownloadsSnapshot" | "cancelDownload" | "eraseDownload" => {
                if let Some(msg) = self.core.download_command(action, payload) {
                    chrome::send(WINDOW, &msg);
                }
            }
            "permissionResponse" => {
                chrome::permission::respond(&self.core, WINDOW, self.page().view(), payload);
            }
            "getSitePermissions" | "setSitePermission" | "revokeSitePermission" => {
                chrome::send(WINDOW, &self.core.site_permissions(action, payload));
            }
            "showFindBar" => {
                self.window.focus_embedded(self.child, "")?;
                chrome::find::show(WINDOW, self.page().view())?;
            }
            "findInPage" | "findNext" | "findPrevious" | "dismissFind" => {
                chrome::find::command(WINDOW, self.page().view(), action, payload)?;
            }
            "focusPage" => self.focus(self.page())?,
            "focusPeek" => self.focus(&self.peek)?,
            "focusExtensionSurface" => self.focus(&self.extension)?,
            "getProfileStats" => chrome::send(WINDOW, &ui::profile_stats(self.addons().count())),
            "loadUnpackedExtension" => self.pick_extension()?,
            "openExtensionPopup" => {
                if let Some(id) = text("id") {
                    self.open_extension(id)?;
                }
            }
            "closeExtensionSurface" => close_extension(None)?,
            "peekURL" if !url.is_empty() => {
                if self.peek.open(self, url, ViewKind::Tab)? {
                    chrome::send(WINDOW, br#"{"event":"peekChanged","visible":true}"#);
                }
            }
            "closePeek" => close_peek(Some(self.page()))?,
            "openPeek" => self.promote_peek()?,
            "copyPageURL" => self.copy_page_url(),
            "address" => {
                close_peek(None)?;
                self.open_address()?;
            }
            "createTab" | "navigate" => {
                let destination = self.core.typed_destination(url, payload);
                let url = destination.as_deref().unwrap_or(url);
                if action == "navigate"
                    && let Some(id) = self.active()
                {
                    if !url.is_empty() {
                        self.navigate_tab(id, url)?;
                    }
                } else {
                    self.new_tab(url, payload.get("background").is_some_and(Value::truthy))?;
                }
            }
            "bookmarkTab" | "unbookmarkTab" | "unpinTab" | "setTabHomeURL" | "returnTabHome" => {
                self.saved_tab(action, id(), url)?;
            }
            "togglePinActiveTab" | "duplicateActiveTab" => {
                self.saved_tab(action, self.active(), url)?;
            }
            "showTabGlance" => {
                let target = text("tabId").and_then(parse_id).filter(|id| {
                    !self.panes.contains(*id) && self.core.tab_space(WINDOW, *id).is_some()
                });
                self.glance(target)?;
                if self.glance.view().is_none() {
                    chrome::send(WINDOW, GLANCE_ENDED);
                }
            }
            "hideTabGlance" => self.glance(None)?,
            "newSplitView" | "splitTab" | "splitURL" | "unsplitTab" | "closeSplitView"
            | "resizeSplit" => {
                if self.core.split_command(WINDOW, action, payload)? && action != "resizeSplit" {
                    self.show_tab(action == "newSplitView")?;
                }
            }
            "deleteTabFolder" => self.delete_folder(id(), payload)?,
            "moveTabToSpace" | "moveFolderToSpace" => self.transfer(action, payload)?,
            "createSpace" | "switchSpace" | "deleteSpace" | "switchToRecentTab" => {
                self.change_space(action, payload)?;
            }
            "switchTab" | "restoreClosedTab" | "openDroppedLinks" => {
                let changed = match (action, id()) {
                    ("openDroppedLinks", _) => self.core.open_dropped_links(WINDOW, payload)?,
                    ("restoreClosedTab", _) => self.core.restore_closed_tab(WINDOW)?,
                    (_, Some(id)) => self.core.switch_tab(WINDOW, id)?,
                    _ => false,
                };
                if changed {
                    self.show()?;
                }
            }
            "closeTab" if matches!(payload, Value::Null) => self.close_front()?,
            "closeTab" => self.close_tabs(id())?,
            "closeTabs" => self.close_tabs(ids(payload, "ids"))?,
            "clearUnpinnedTabs" => {
                self.release_tabs(self.core.archive_idle(WINDOW, self.glanced.get())?)?;
            }
            "loadArchivedTabs" => chrome::send(WINDOW, &self.core.archived_tabs(WINDOW)),
            "clearArchivedTabs" => self.core.clear_archive(WINDOW)?,
            "restoreArchivedTabs" => {
                if self.core.restore_archived(WINDOW, &ids(payload, "ids"))? {
                    self.show()?;
                }
            }
            "zoomIn" | "zoomOut" | "zoomReset" | "resetZoomLevel" => {
                let active = self.page().view().map(ViewHandle::state).transpose()?;
                let active = active.as_ref().and_then(|state| host(state.url()));
                let reset = action == "resetZoomLevel";
                if let Some(site) = if reset {
                    text("host")
                } else {
                    active.as_deref()
                } {
                    let delta = match action {
                        "zoomIn" => 10,
                        "zoomOut" => -10,
                        _ => 0,
                    };
                    let factor = self.core.adjust_zoom(site, delta)?;
                    if active.as_deref() == Some(site) {
                        chrome::send(
                            WINDOW,
                            format!(r#"{{"event":"zoomChanged","level":{factor}}}"#).as_bytes(),
                        );
                    }
                    if reset {
                        chrome::send(WINDOW, &self.core.zoom_levels());
                    }
                }
            }
            "getZoomLevels" => chrome::send(WINDOW, &self.core.zoom_levels()),
            _ => self.history(action, payload)?,
        }
        Ok(())
    }

    fn show_tab(&self, blank: bool) -> Result<()> {
        self.show()?;
        if blank {
            chrome::send(WINDOW, br#"{"event":"openCommandBar","selectAll":true}"#);
        }
        Ok(())
    }

    fn new_tab(&self, url: &str, background: bool) -> Result<()> {
        self.core.new_tab(WINDOW, url, background)?;
        if !background {
            self.show_tab(url.is_empty())?;
        }
        Ok(())
    }
}
