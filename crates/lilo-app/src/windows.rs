//! The app: the open windows, the profiles they share, and which of them has a tab on screen.
use super::{
    Cell, ChildId, Context, Host, Id, Package, Path, Rc, RefCell, Result, ScriptedPage, Surface,
    Value, Window, WindowApp, addons,
    agents::Agents,
    chrome,
    controls::Controls,
    conversations::{self, Conversations},
    diagnostics::Diagnostics,
    filters, folder,
    imports::Imports,
    json,
    little::Little,
    meetings::Meetings,
    menus,
    onboarding::Launch,
    page, pages, press,
    profiles::{Key, Profile, Profiles},
    quit::Keys,
    screen_time, scripts,
    setups::Watched,
    share,
    shortcuts::Shortcuts,
    spelling,
    spotlight::Spotlight,
    status::Status,
    surfaces, system, tabs,
    terminal::{self, Terminals},
    tools,
    updates::Updates,
    usage::Usage,
    words,
};
use lilo_core::{
    handler::{Opening, app::AppCore},
    outside::outside,
};
use lilo_store::app;
use std::{
    rc::Weak,
    sync::Arc,
    time::{Duration, Instant},
};
use stitch_sdk::{
    Size,
    window::{HotKey, Rect, TitlebarStyle, WindowConfig, WindowEvent},
};

pub(super) type Create = fn(&WindowConfig) -> stitch_sdk::Result<Window>;

/// How far a new window opens from the one it comes from.
const CASCADE: f64 = 24.;

pub(super) struct App {
    /// Held until exit, so that two Lilos never write one folder.
    _lock: std::fs::File,
    pub context: &'static Context,
    pub(super) create: Create,
    pub package: Package,
    runtime: Weak<WindowApp>,
    pub profiles: Profiles,
    pub shortcuts: RefCell<Shortcuts>,
    pub addons: addons::Shared,
    pub lists: filters::Lists,
    /// The last used comes last.
    windows: RefCell<Vec<Rc<Host>>>,
    /// Saved windows waiting behind one-time WebKit → Stitch migration.
    deferred_windows: RefCell<Vec<(u64, app::Window)>>,
    pub littles: RefCell<Vec<Rc<Little>>>,
    /// Whether a window painted its interface, which work that can wait lets go first.
    pub started: Cell<bool>,
    pub closed: Cell<bool>,
    /// Whether a rest follows shortly, and when the next one falls due.
    pub rests_soon: Cell<bool>,
    pub rests_at: Cell<Option<i64>>,
    pub diagnostics: Diagnostics,
    pub launch: Launch,
    pub imports: Imports,
    pub agents: Agents,
    pub conversations: Conversations,
    pub devtools: RefCell<Vec<Rc<tools::DevTools>>>,
    pub terminals: Terminals,
    pub updates: RefCell<Updates>,
    /// The tabs that run out of sight for the page that shares them.
    pub sharing: RefCell<Vec<Id>>,
    pub usage: Usage,
    pub hot_key: RefCell<Option<HotKey>>,
    pub keys: RefCell<Option<system::Keys>>,
    /// The quit shortcut, while it has to be held.
    pub hold: Cell<Keys>,
    /// The file of the icon shown, empty for the package's own.
    pub icon: RefCell<String>,
    pub status: Status,
    pub devices: Watched,
    pub meetings: Meetings,
    pub spotlight: Spotlight,
    /// When the folders left open may lock.
    pub guard: Cell<Option<Instant>>,
}

/// A frame as the folder keeps it: `{{x, y}, {width, height}}`.
pub(super) fn parse_frame(text: &str) -> Option<Rect> {
    let mut numbers = text
        .split([',', '{', '}'])
        .filter_map(|part| part.trim().parse::<f64>().ok());
    let mut next = || numbers.next();
    Some(Rect::new(next()?, next()?, next()?, next()?))
}

pub(super) fn frame_text(f: Rect) -> String {
    format!("{{{{{}, {}}}, {{{}, {}}}}}", f.x, f.y, f.width, f.height)
}

impl App {
    pub fn open(
        runtime: &Rc<WindowApp>,
        context: &'static Context,
        dir: &Path,
        create: Create,
        key: Key,
        webkit: Option<std::path::PathBuf>,
    ) -> Result<Rc<Self>> {
        let package = Package::open()?;
        let diagnostics = Diagnostics::new();
        std::fs::create_dir_all(dir)?;
        let lock = std::fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("Lilo.lock"))?;
        lock.try_lock()
            .map_err(|_| format!("{} is in use by another Lilo", dir.display()))?;
        let home = AppCore::open(dir)?;
        home.move_in()?;
        let profiles = Profiles::open(Arc::new(home), key, webkit)?;
        let settings = Arc::clone(&profiles.home.settings);
        profiles.home.launched();
        settings.get("locale", words::speak);
        spelling::start(&settings);
        let launch = Launch::new(&profiles.home);
        let app = Rc::new(Self {
            _lock: lock,
            context,
            create,
            package,
            runtime: Rc::downgrade(runtime),
            profiles,
            shortcuts: RefCell::new(Shortcuts::open(settings)),
            addons: addons::Shared::default(),
            lists: filters::Lists::default(),
            windows: RefCell::default(),
            deferred_windows: RefCell::default(),
            littles: RefCell::default(),
            started: Cell::default(),
            closed: Cell::default(),
            rests_soon: Cell::default(),
            rests_at: Cell::default(),
            diagnostics,
            launch,
            imports: Imports::new(),
            agents: Agents::default(),
            conversations: Conversations::default(),
            devtools: RefCell::default(),
            terminals: Terminals::default(),
            updates: RefCell::default(),
            sharing: RefCell::default(),
            usage: Usage::default(),
            hot_key: RefCell::default(),
            keys: RefCell::default(),
            hold: Cell::default(),
            icon: RefCell::default(),
            status: Status::default(),
            devices: Watched::default(),
            meetings: Meetings::default(),
            spotlight: Spotlight::default(),
            guard: Cell::default(),
        });
        addons::listen(&app);
        tools::listen();
        addons::hear_downloads();
        terminal::listen(&app);
        press::listen();
        share::listen();
        screen_time::listen();
        app.listen(runtime)?;
        app.show_theme();
        if app.holds_lid() {
            app.follow_lid()?;
        }
        let mut saved = Vec::new();
        for (number, window) in app.profiles.home.index().windows() {
            saved.push((number, window.clone()));
        }
        let mut saved = saved.into_iter();
        let (number, frame, opening) = saved
            .next()
            .map_or((1, None, Opening::Last), |(number, w)| {
                (number, parse_frame(&w.frame), Self::reopening(&w))
            });
        app.add_window(number, opening, frame)?;
        app.follow_agents().unwrap_or_else(Host::alert);
        app.follow_conversations();
        if saved.len() > 0 {
            if app.profiles.migration_pending() {
                *app.deferred_windows.borrow_mut() = saved.collect();
            } else {
                // The first window is on screen before the others start.
                let weak = Rc::downgrade(&app);
                WindowApp::after(Duration::ZERO, move || {
                    if let Some(app) = weak.upgrade().filter(|app| !app.closed.get()) {
                        app.reopen(saved).unwrap_or_else(Host::alert);
                    }
                })?;
            }
        }
        Ok(app)
    }

    /// Resumes web sessions, extensions, filter lists, and secondary windows once WebKit migration finishes or is skipped.
    pub(super) fn resume_after_migration(self: &Rc<Self>) -> Result<()> {
        if self.started.get() {
            let shown: Vec<_> = self.windows().into_iter().map(|w| w.profile()).collect();
            for profile in &shown {
                self.profiles.sync_addons(profile, true);
                self.index_bookmarks(profile.core.profile_id());
            }
            self.recheck_extension_updates()?;
        }
        if self.lists.kept.get() {
            self.keep_lists()?;
        }
        let deferred = self.deferred_windows.take();
        if !deferred.is_empty() {
            self.reopen(deferred.into_iter())?;
        }
        for window in self.windows() {
            window.list_addons();
            window.show()?;
            window.soon(Host::warm_origins)?;
        }
        self.settle()
    }

    fn reopening(window: &app::Window) -> Opening {
        window.space.map_or(Opening::Last, Opening::Space)
    }

    /// Opens the other windows of the last session behind the front one.
    fn reopen(self: &Rc<Self>, saved: impl Iterator<Item = (u64, app::Window)>) -> Result<()> {
        let front = self.front();
        let mut result = Ok(());
        for (number, window) in saved {
            let frame = parse_frame(&window.frame);
            let opened = self.add_window(number, Self::reopening(&window), frame);
            result = result.and(opened);
        }
        if let Some(front) = front {
            self.bring_forward(&front);
            front.window.focus();
        }
        result
    }

    fn listen(self: &Rc<Self>, runtime: &WindowApp) -> Result<()> {
        self.set_menu_bar(runtime)?;
        let app = Rc::downgrade(self);
        runtime.on_menu_open(move |menu| {
            let front = app.upgrade().and_then(|app| app.front());
            front.map_or_else(Vec::new, |host| host.fill(menu))
        });
        let app = Rc::downgrade(self);
        runtime.on_menu_state(move |command| {
            let app = app.upgrade()?;
            app.focused_little(command)
                .map(|little| little.item_state(command))
                .or_else(|| app.front()?.item_state(command))
        });
        let app = Rc::downgrade(self);
        runtime.on_menu_command(move |command| {
            if let Some(app) = app.upgrade() {
                app.choose(command);
            }
        });
        system::follow(runtime);
        let app = Rc::downgrade(self);
        runtime.on_away(move |away| {
            let Some(app) = app.upgrade() else { return };
            app.note_away(away);
            if away {
                app.lock_folders().unwrap_or_else(Host::alert);
            }
        });
        self.follow_intents(runtime);
        self.hear_keys(None);
        let app = Rc::downgrade(self);
        runtime.on_keys(Some(Box::new(move |event| {
            app.upgrade().is_some_and(|app| app.press(event))
        })));
        self.hear_anywhere();
        let app = Rc::downgrade(self);
        // Opening a window here would run inside the callback the system waits on.
        runtime.on_open_urls(move |urls| {
            let app = Weak::clone(&app);
            let opened = WindowApp::after(Duration::ZERO, move || {
                for url in urls {
                    if let Some(app) = app.upgrade().filter(|app| !app.closed.get()) {
                        app.open_link(&url).unwrap_or_else(Host::alert);
                    }
                }
            });
            opened.unwrap_or_else(Host::alert);
        });
        let weak = Rc::downgrade(self);
        runtime.on_reopen(move |_| {
            if let Some(app) = weak.upgrade().filter(|app| app.in_background()) {
                app.show_lilo();
            }
            true
        });
        let weak = Rc::downgrade(self);
        runtime.on_should_terminate(move |by| {
            weak.upgrade()
                .is_none_or(|app| app.closed.get() || app.may_quit(by))
        });
        let weak = Rc::downgrade(self);
        runtime.on_terminate(move || {
            if let Some(app) = weak.upgrade() {
                app.shutdown();
            }
        });
        Ok(())
    }

    /// Runs a menu's command in the window it is for.
    pub fn choose(&self, command: &str) {
        if let Some(little) = self.focused_little(command) {
            little
                .command(command, &Value::Null)
                .unwrap_or_else(Host::alert);
        } else if let Some(host) = self.front() {
            host.menu_command(command);
        }
    }

    pub fn runtime(&self) -> Option<Rc<WindowApp>> {
        self.runtime.upgrade()
    }

    /// System Settings names the items by their titles: the shortcuts it gives are known once the bar is set, which then
    /// goes without the keys they replace.
    fn set_menu_bar(&self, runtime: &WindowApp) -> Result<()> {
        let mut shortcuts = self.shortcuts.borrow_mut();
        runtime.set_menu_bar(&menus::bar(&shortcuts))?;
        if shortcuts.follow_system(runtime.user_shortcuts()) {
            runtime.set_menu_bar(&menus::bar(&shortcuts))?;
        }
        Ok(())
    }

    /// The menus and the interface's hints follow a change of language or shortcuts.
    pub fn refresh_menus(self: &Rc<Self>) -> Result<()> {
        self.profiles.home.settings.get("locale", words::speak);
        self.shortcuts.borrow_mut().name();
        if let Some(runtime) = self.runtime() {
            self.set_menu_bar(&runtime)?;
        }
        chrome::broadcast(&self.shortcuts.borrow().hints());
        if let Some(host) = self.conversations.host() {
            host.speak(words::say);
        }
        self.hear_anywhere();
        self.extension_keys()
    }

    /// The window the user last worked in.
    pub fn front(&self) -> Option<Rc<Host>> {
        self.windows.borrow().last().cloned()
    }

    pub fn windows(&self) -> Vec<Rc<Host>> {
        self.windows.borrow().clone()
    }

    pub fn window_ids(&self) -> Vec<u64> {
        self.windows
            .borrow()
            .iter()
            .map(|window| window.id)
            .collect()
    }

    /// The windows on `space`.
    pub fn showing(&self, space: Id) -> Vec<Rc<Host>> {
        let mut windows = self.windows();
        windows.retain(|window| window.space() == Some(space));
        windows
    }

    fn bring_forward(&self, window: &Rc<Host>) {
        let mut windows = self.windows.borrow_mut();
        if let Some(at) = windows.iter().position(|known| Rc::ptr_eq(known, window)) {
            windows[at..].rotate_left(1);
        }
    }

    /// Opens a window in front, near the last used one without a `frame`.
    pub fn open_window(self: &Rc<Self>, opening: Opening, frame: Option<Rect>) -> Result<()> {
        let frame = frame.or_else(|| {
            let mut frame = self.front()?.window.frame();
            frame.x += CASCADE;
            frame.y -= CASCADE;
            Some(frame)
        });
        let mut taken: Vec<u64> = self.windows().iter().map(|window| window.id).collect();
        let index = self.profiles.home.index();
        taken.extend(index.windows().map(|(number, _)| number));
        drop(index);
        let mut id = 1;
        while taken.contains(&id) {
            id += 1;
        }
        self.add_window(id, opening, frame)
    }

    /// Mounts the interface over the whole of `window`; `boot` runs before it.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "Stitch returns positive window dimensions in points"
    )]
    pub fn interface(
        &self,
        window: &Window,
        boot: &str,
    ) -> Result<(ScriptedPage<'static>, ChildId)> {
        let (width, height) = window.content_size();
        let size = Size {
            width: width as u32,
            height: height as u32,
            scale: window.backing_scale() as f32,
            insets: [0.0; 4],
        };
        let page = self.context.load_script_file_with(
            &self.package.resource("build/chrome-ui"),
            "index.html",
            &["lilo", "core"],
            &[("boot.js", boot)],
            size,
            conversations::local_image,
        )?;
        let child = window.mount_ui_page(&page.ui_handle(), Rect::new(0., 0., width, height))?;
        Ok((page, child))
    }

    fn add_window(self: &Rc<Self>, id: u64, opening: Opening, frame: Option<Rect>) -> Result<()> {
        let home = &self.profiles.home;
        let owner = match opening {
            Opening::Last => None,
            Opening::Space(space) | Opening::Blank(space) | Opening::Tab(space, _) => {
                home.space_profile(space)
            }
        };
        let profile = self.profiles.load(
            owner.unwrap_or_else(|| home.first_profile()),
            self.started.get(),
        )?;
        let initial = profile.core.open_window(id, opening)?;
        let hints = String::from_utf8(self.shortcuts.borrow().hints())?;
        let boot = format!(
            r#"window.__liloBootstrapEvents=[{{"biometricsAvailable":{},{},{hints}];"#,
            outside().has_biometrics(),
            initial.trim_start_matches('{'),
        );
        let window = (self.create)(&WindowConfig {
            title: "Lilo".into(),
            titlebar: TitlebarStyle::Hidden,
            frame,
            ..WindowConfig::default()
        })?;
        let (page, child) = self.interface(&window, &boot)?;
        let ui = page.ui_handle();
        let listed = Cell::new((profile.core.profile_id(), None));
        let host = Rc::new(Host {
            app: Rc::clone(self),
            id,
            profile: RefCell::new(profile),
            window,
            child,
            _page: page,
            panes: surfaces::Panes::default(),
            glance: Surface::new("glance"),
            glanced: Cell::default(),
            folder: folder::Confirmation::default(),
            peek: Surface::new("peek"),
            extension: Surface::new("extension"),
            changes: Cell::default(),
            addons: addons::Listed::default(),
            shell_open: Cell::default(),
            ready: Cell::default(),
            closed: Cell::default(),
            recent: tabs::Recent::default(),
            early: pages::Early::default(),
            tools: tools::Tools::default(),
            controls: Controls::default(),
            listed,
        });
        chrome::attach(id, ui);
        self.windows.borrow_mut().push(Rc::clone(&host));
        host.listen()?;
        host.align_controls();
        host.window.focus();
        host.drain(ui);
        host.window.request_child_frame(child)?;
        host.record();
        if matches!(opening, Opening::Tab(..)) {
            host.claim()?;
        }
        host.show()
    }

    /// Shows in every window what a change made in one of them left behind, and drops what it no longer has.
    pub fn settle(&self) -> Result<()> {
        self.mark_agents();
        self.release(&[])
    }

    /// Settles, and ends the pages of tabs that are gone: before placing the rest, as a page may be another profile's.
    pub fn release(&self, tabs: &[Id]) -> Result<()> {
        let mut result = Ok(());
        let windows = self.windows();
        for window in &windows {
            if window.panes.stale(window) {
                let shown = window.show();
                result = result.and(shown);
            }
        }
        if !tabs.is_empty() {
            for window in &windows {
                if window.glanced.get().is_some_and(|id| tabs.contains(&id)) {
                    let ended = window.end_glance();
                    result = result.and(ended);
                }
            }
            tabs.iter().copied().for_each(page::detach);
        }
        drop(windows);
        self.place_tabs();
        self.tell_activity();
        self.settle_devtools();
        let ended = self.end_terminals();
        self.prune_conversations();
        result.and(ended)
    }

    /// Closing the last window quits, which keeps it for the next launch, unless Lilo stays for agents.
    fn close(self: &Rc<Self>, id: u64) -> Result<()> {
        if self.closed.get() {
            return Ok(());
        }
        let mut windows = self.windows.borrow_mut();
        let Some(at) = windows.iter().position(|window| window.id == id) else {
            return Ok(());
        };
        if windows.len() == 1 {
            let last = Rc::clone(&windows[at]);
            drop(windows);
            if self.stays_for_agents() {
                self.enter_background(&last);
                return Ok(());
            }
            self.quit();
            return Ok(());
        }
        let host = windows.remove(at);
        drop(windows);
        self.conversations.leave(id);
        host.leave();
        self.profiles.home.index().remove_window(id);
        let shown = host.profile();
        let mut result = Ok(());
        for profile in self.profiles.opened() {
            let closed = profile
                .core
                .close_window(id, Rc::ptr_eq(&profile, &shown))
                .map_err(Into::into);
            result = result.and(closed);
        }
        let settled = self.settle();
        result.and(settled)
    }

    /// Saves everything and ends every page, once.
    pub fn shutdown(&self) {
        if self.closed.replace(true) {
            return;
        }
        self.stop_agents();
        self.end_conversations();
        self.quit_updates();
        self.addons.orders.take();
        drop(self.littles.take());
        drop(self.hot_key.take());
        self.end_status();
        self.devtools.take();
        let windows = self.windows.take();
        for window in &windows {
            window.record();
            window.leave();
        }
        self.close_terminals();
        self.profiles.home.quit();
        if let Err(error) = self.profiles.close() {
            Host::alert(error);
        }
        drop(windows);
        self.clear_on_quit().unwrap_or_else(Host::alert);
        Launch::end(&self.profiles.home);
        lilo_store::drain();
        self.wait_for_update();
    }
}

impl Host {
    pub(super) fn profile(&self) -> Rc<Profile> {
        Rc::clone(&self.profile.borrow())
    }

    pub(super) fn space(&self) -> Option<Id> {
        self.core().with_tabs(|tabs| tabs.shown_space(self.id))
    }

    fn listen(self: &Rc<Self>) -> Result<()> {
        let weak = Rc::downgrade(self);
        self.window.on_ui_page_message(self.child, move |ui| {
            if let Some(host) = weak.upgrade() {
                host.drain(ui);
            }
        })?;
        let weak = Rc::downgrade(self);
        self.window.on_event(move |event| {
            if let Some(host) = weak.upgrade() {
                host.window_event(event);
            }
        });
        let weak = Rc::downgrade(self);
        self.window.on_script(move |call| {
            let host = weak.upgrade();
            host.map_or_else(|| scripts::nothing(&call), |host| host.script(&call))
        })?;
        self.follow_limits();
        Ok(())
    }

    /// A menu's command: an event for the interface, messages as it would send them, one a line, or an action alone.
    pub(super) fn menu_command(&self, command: &str) {
        if command.starts_with(r#"{"event":"#) {
            return self.ask(command.as_bytes()).unwrap_or_else(Self::alert);
        }
        if command.starts_with('{') {
            return command.lines().for_each(|line| self.message("core", line));
        }
        let mut message = Vec::from(*br#"{"action":"#);
        json::string(&mut message, command);
        message.push(b'}');
        if let Ok(message) = str::from_utf8(&message) {
            self.message("core", message);
        }
    }

    pub(super) fn window_event(self: &Rc<Self>, event: WindowEvent) {
        let notify = |event: &str, key: &str, value: bool| {
            let msg = format!(r#"{{"event":"{event}","{key}":{value}}}"#);
            chrome::send(self.id, msg.as_bytes());
        };
        match event {
            WindowEvent::Resize { width, height } => {
                let frame = Rect::new(0., 0., width, height);
                let _ = self.window.set_child_frame(self.child, frame);
            }
            WindowEvent::Focus(focused) => {
                self.app.terminals.away.set(!focused);
                if focused {
                    self.app.bring_forward(self);
                    self.app.leave_background();
                    self.recheck_imports();
                    self.recheck_updates();
                    (self.app.recheck_extension_updates()).unwrap_or_else(Self::alert);
                    self.read_wallpaper().unwrap_or_else(Self::alert);
                    self.app.place_tabs();
                    if self.app.started.get() {
                        self.app.show_icon();
                    }
                    self.app.extension_keys().unwrap_or_else(Self::alert);
                    if self.app.holds_lid() {
                        terminal::awake::tell_lid();
                    }
                } else {
                    self.app.end_hold();
                }
                self.record();
                notify("windowFocusChanged", "focused", focused);
            }
            WindowEvent::Fullscreen(full) => {
                notify("windowFullscreenChanged", "isFullscreen", full);
                self.align_controls();
            }
            WindowEvent::CloseRequested => self.close().unwrap_or_else(Self::alert),
        }
    }

    /// Closes the window once the event or message that asks for it is handled: both run inside it.
    pub(super) fn close(&self) -> Result<()> {
        let (app, id) = (Rc::downgrade(&self.app), self.id);
        WindowApp::after(Duration::ZERO, move || {
            if let Some(app) = app.upgrade() {
                app.close(id).unwrap_or_else(Self::alert);
            }
        })?;
        Ok(())
    }

    /// Keeps where the window is and its space for the next launch.
    pub(super) fn record(&self) {
        if self.closed.get() {
            return;
        }
        let space = self.space();
        let mut index = self.app.profiles.home.index();
        let known = index.windows().find(|&(id, _)| id == self.id);
        let known = known.filter(|_| self.window.is_fullscreen());
        let frame = known.map(|(_, window)| window.frame.clone());
        let frame = frame.unwrap_or_else(|| frame_text(self.window.frame()).into());
        index.put_window(self.id, app::Window { frame, space });
        drop(index);
    }

    /// Takes the window off screen with what only it has.
    fn leave(&self) {
        if self.closed.replace(true) {
            return;
        }
        chrome::detach(self.id);
        chrome::display(self.id, None);
        let _ = self.window.unmount(self.child);
        self.peek.clear();
        self.extension.clear();
        self.early.clear();
        self.window.hide();
    }

    /// Takes the tab this window selects, and its split, from the windows with one of them on screen.
    pub(super) fn claim(&self) -> Result<()> {
        for window in self.app.windows() {
            if window.id != self.id && window.panes.shares(self) {
                window.panes.mount(&window, false)?;
            }
        }
        Ok(())
    }

    pub(super) fn single_window(&self) -> bool {
        let settings = &self.core().settings;
        settings.get("singleWindow", |value| value == Some("true"))
    }

    pub(super) fn new_window(&self) -> Result<()> {
        match self.space() {
            Some(space) if !self.single_window() => {
                self.app.open_window(Opening::Blank(space), None)
            }
            _ => self.new_tab("", false),
        }
    }

    /// The new window takes `id` where it was dropped; this one selects the tab used before it.
    pub(super) fn move_to_new_window(&self, id: Id, payload: &Value<'_>) -> Result<()> {
        let Some(space) = self.core().tab_space(self.id, id) else {
            return Ok(());
        };
        if self.single_window() {
            return Ok(());
        }
        let at = |key| payload.get(key).and_then(Value::as_f64);
        let frame = at("screenX").zip(at("screenY")).and_then(|(x, y)| {
            let frame = self.window.frame();
            // The tab's row in the new sidebar comes under the pointer.
            let dropped = Rect::new(x - 40., y - 20., frame.width, frame.height);
            WindowApp::flip(dropped).ok()
        });
        self.core().step_aside(self.id, id)?;
        self.show()?;
        self.app.open_window(Opening::Tab(space, id), frame)
    }
}

#[test]
fn a_saved_frame_reads_as_the_app_and_appkit_write_it() {
    let frame = Rect::new(-12.5, 40., 1280., 800.);
    assert_eq!(parse_frame("{{-12.5, 40}, {1280, 800}}"), Some(frame));
    assert_eq!(parse_frame(""), None);
    assert_eq!(parse_frame("{{1, 2}, {3}}"), None);
}
