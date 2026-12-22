//! Stitch windows over shared profiles. The interface owns the layout of its named surfaces.
mod addons;
mod address;
mod agents;
mod blocker;
mod browsing;
mod changes;
mod context;
mod controls;
mod conversations;
mod diagnostics;
mod downloads;
mod filters;
mod folder;
mod history;
mod icons;
mod imports;
mod intents;
mod links;
mod little;
mod locks;
mod meetings;
mod menus;
mod onboarding;
mod overlays;
mod package;
mod pages;
mod press;
mod processes;
mod profiles;
mod quit;
mod saved;
mod screen_time;
mod scripts;
mod served;
mod setups;
mod share;
mod shortcuts;
mod sleep;
mod spaces;
mod spelling;
mod spotlight;
mod status;
mod surfaces;
mod system;
mod tabs;
mod terminal;
mod tools;
mod transfer;
mod updates;
mod usage;
mod windows;
mod words;
use lilo_core::outside::outside;
use lilo_core::{
    chrome,
    handler::{
        Core,
        tabs::{Reopened, ids, parse_id},
        ui,
    },
    page,
};
use lilo_store::import::host;
use lilo_store::tabs::{Field, Id};
use page::web_url;
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::time::SystemTime;
use stitch_sdk::window::{
    CalendarEvent, ChildId, ContextMenuRequest, Intent, IntentValue, ItemState, KeyEvent,
    MenuAction, MenuItem, Quit, ScriptCall, ScriptValue, UsagePage, Window, WindowApp, WindowEvent,
};
use stitch_sdk::{
    Context, EngineConfig, EngineHandle, OwnedProfile, ProfileConfig, ProfileHandle, ScriptedPage,
    ViewHandle,
    json::{self, Value},
};
use surfaces::Surface;
use windows::App;

pub use package::Package;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const GLANCE_ENDED: &[u8] = br#"{"event":"tabGlanceEnded"}"#;

/// One window.
struct Host {
    app: Rc<App>,
    /// Names the window in the stores and the chrome.
    id: u64,
    profile: RefCell<Rc<profiles::Profile>>,
    window: Window,
    child: ChildId,
    /// Keeps the interface alive.
    _page: ScriptedPage<'static>,
    panes: surfaces::Panes,
    glance: Surface,
    glanced: Cell<Option<Id>>,
    folder: folder::Confirmation,
    peek: Surface,
    extension: Surface,
    /// The terminal whose changes the Peek last showed, their page's name and view.
    changes: Cell<Option<(Id, Id, ViewHandle)>>,
    addons: addons::Listed,
    shell_open: Cell<bool>,
    ready: Cell<bool>,
    closed: Cell<bool>,
    recent: tabs::Recent,
    early: pages::Early,
    tools: tools::Tools,
    controls: controls::Controls,
    /// The profile, and its private space if one is shown, whose downloads and permissions the chrome lists.
    listed: Cell<(Id, Option<Id>)>,
}

/// The running app, driven through its front window.
pub struct Browser {
    app: Rc<App>,
}

/// The front window as it was asked for.
pub struct Front(Rc<Host>);

impl std::ops::Deref for Front {
    type Target = Window;
    fn deref(&self) -> &Window {
        &self.0.window
    }
}

impl std::fmt::Debug for Front {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Front").field(&self.0.id).finish()
    }
}

impl std::fmt::Debug for Browser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Browser")
            .field("shown", &self.view())
            .finish_non_exhaustive()
    }
}

impl Browser {
    /// Opens the folder `dir`. `key` answers the one a profile's session is sealed under, and `webkit` is where a Lilo on
    /// WebKit kept what its pages and extensions stored.
    pub fn open(
        runtime: &Rc<WindowApp>,
        context: &'static Context,
        dir: &Path,
        create: windows::Create,
        key: impl Fn(&Path) -> std::io::Result<[u8; 32]> + 'static,
        webkit: Option<std::path::PathBuf>,
    ) -> Result<Self> {
        let app = App::open(runtime, context, dir, create, Box::new(key), webkit)?;
        Ok(Self { app })
    }
    /// Fetches the content blocker's lists when they are old, from now on.
    pub fn keep_filter_lists(&self) -> Result<()> {
        self.app.keep_lists()
    }
    fn front(&self) -> Rc<Host> {
        self.app.front().expect("a window is open")
    }
    pub fn ready(&self) -> bool {
        self.front().ready.get()
    }
    pub fn active(&self) -> Option<Id> {
        self.front().active()
    }
    pub fn view(&self) -> Option<ViewHandle> {
        self.front().page().view()
    }
    pub fn peek(&self) -> Option<ViewHandle> {
        self.front().peek.view()
    }
    pub fn window(&self) -> Front {
        Front(self.front())
    }
    pub fn windows(&self) -> usize {
        self.app.windows().len()
    }
    pub fn child(&self) -> ChildId {
        self.front().child
    }
    pub fn post(&self, channel: &str, message: &str) {
        self.front().message(channel, message);
    }
    pub fn command(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        self.front().run(action, payload)
    }
    /// Looks for other browsers in `home`, not in the user's folder.
    pub fn import_from(&self, home: &Path) {
        home.clone_into(&mut self.app.imports.home.borrow_mut());
    }
    /// The event that shows a downloaded update, its version `null` without one.
    pub fn update_ready(&self) -> String {
        self.app.update_ready()
    }
    /// The front end of each open DevTools window.
    pub fn devtools(&self) -> Vec<ViewHandle> {
        self.app.devtools_views()
    }
    /// The bar DevTools has for the panels of extensions, and the page of the one it shows.
    pub fn devtools_panel(&self) -> Option<(Rc<Window>, ChildId, Option<ViewHandle>)> {
        self.app.devtools_panel()
    }
    /// Chooses an item of the menu bar, by its command.
    pub fn choose(&self, command: &str) {
        self.app.choose(command);
    }
    /// Whether Lilo ends when it is asked to.
    pub fn may_quit(&self, by: Quit) -> bool {
        self.app.may_quit(by)
    }
    /// Whether the app takes a key, as when the system hands it one before the menus.
    pub fn press(&self, event: &KeyEvent) -> bool {
        self.app.press(event)
    }
    /// Tells the front window what the system tells it.
    pub fn window_event(&self, event: WindowEvent) {
        self.front().window_event(event);
    }
    /// Each pane on screen, with the page Screen Time counts there.
    pub fn usage(&self) -> Vec<(&'static str, Option<UsagePage>)> {
        self.front().usage()
    }
    /// Covers the page of a pane, as a limit of the user does.
    pub fn block(&self, pane: &str) -> Result<()> {
        self.front().silence(pane)
    }
    /// Shows the card of `events` as if the calendars had them.
    pub fn meet(&self, events: &[CalendarEvent]) {
        self.app.show_events(events, SystemTime::now());
    }
    /// Answers a script about the front window.
    pub fn script(&self, call: &ScriptCall<'_>) -> std::result::Result<ScriptValue, String> {
        self.front().script(call)
    }
    /// Answers an action of Shortcuts, or the Focus filter.
    pub fn intent(&self, intent: &Intent) -> Result<IntentValue> {
        self.app.intent(intent)
    }
    /// Opens a link another app hands over.
    pub fn open_link(&self, url: &str) -> Result<()> {
        self.app.open_link(url)
    }
    /// The page of each Little window, `None` while it shows its command bar.
    pub fn littles(&self) -> Vec<Option<ViewHandle>> {
        self.app.little_views()
    }
    /// Sends the last Little window a message as its interface would.
    pub fn post_little(&self, message: &str) {
        self.app.post_little(message);
    }
    pub fn menu(&self, menu: &str) -> Vec<MenuItem> {
        self.front().fill(menu)
    }
    /// The menu of a press on the shown page, and what choosing in it does.
    pub fn page_menu(&self, on: &ContextMenuRequest) -> Vec<MenuItem> {
        self.front().page_menu(on)
    }
    pub fn choose_on_page(&self, on: &ContextMenuRequest, command: &str) -> Result<()> {
        let view = self.view().ok_or("no page")?;
        self.front().page_command(view, on, command)
    }
    pub fn context_menu(&self, action: &str, payload: &Value<'_>) -> Vec<MenuItem> {
        self.front().context_menu(action, payload)
    }
    pub fn menu_state(&self, command: &str) -> Option<ItemState> {
        self.front().item_state(command)
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        self.app.shutdown();
    }
}

/// Takes the errors shown to the user, for who has no one to close an alert.
pub static ALERT: std::sync::OnceLock<fn(&str)> = std::sync::OnceLock::new();

impl Host {
    fn active(&self) -> Option<Id> {
        self.core()
            .with_tabs(|tabs| tabs.active(self.id, tabs.shown_space(self.id)?))
    }
    fn drain(&self, ui: stitch_sdk::app::UiPageHandle) {
        let _ = ui.drain_input(
            |view| self.pane_focused(view),
            |channel, raw| self.message(channel, raw),
        );
    }

    fn message(&self, channel: &str, raw: &str) {
        // An edited capture comes as its image.
        let most = if raw.starts_with(r#"{"action":"screenshot."#) {
            256
        } else {
            1
        };
        if self.closed.get() || raw.len() > most * 1024 * 1024 {
            return;
        }
        let Ok(msg) = json::parse(raw) else { return };
        let Some(action) = msg.get("action").and_then(Value::as_str) else {
            return;
        };
        if ui::handles(action, channel == "core") {
            if action == "updateSpace" {
                self.rehome_space(msg.get("payload").unwrap_or(&Value::Null))
                    .unwrap_or_else(Self::alert);
            }
            // What every window shows follows an edit made in one.
            let shared = matches!(
                action,
                "setSetting" | "toggleSidebar" | "toggleToolbar" | "updateSpace" | "moveSpace"
            );
            if action == "toggleSidebar" && self.controls.locked.get() {
                return;
            }
            let setting = action == "setSetting";
            let payload = msg.get("payload");
            let key = payload.and_then(|p| p.get("key")).and_then(Value::as_str);
            let restyles = action == "updateSpace"
                || setting && key.is_some_and(|key| key.starts_with("terminal"));
            let menus = setting && matches!(key, Some("locale" | "showDevelopMenu"));
            let lists = setting && key.is_some_and(|key| filters::CHOICES.contains(&key));
            let rules = setting && key.is_some_and(|key| filters::RULES.contains(&key));
            let agents = setting && key == Some("agentControlEnabled");
            let talks = setting && key == Some("agentsEnabled");
            let hot_key = setting && key == Some("littleWindowHotKey");
            let icon = setting && matches!(key, Some("appIcon" | "seasonalAppIcon"));
            let theme = setting && key == Some("theme");
            let lid = setting && key == Some("terminalLidClosed");
            let devices = setting && key == Some(setups::ENABLED);
            let meetings = setting && key == Some(meetings::ENABLED);
            let guards = setting && key == Some("folderAutoLockMinutes");
            let rests = action == "updateSpace" || setting && key == Some("lifecyclePreset");
            let reply = self.core().dispatch(Some(self.id), Ok(msg));
            if reply.starts_with(br#"{"event":"#) {
                if shared {
                    self.app.windows().iter().for_each(|w| w.align_controls());
                    chrome::broadcast(&reply);
                } else {
                    chrome::send(self.id, &reply);
                }
            }
            if restyles {
                self.app.restyle_terminals();
                self.app.keep_awake().unwrap_or_else(Self::alert);
                self.refresh_changes();
            }
            if rests {
                self.app.rest_soon().unwrap_or_else(Self::alert);
            }
            if lists || rules {
                self.app.filters_changed(lists).unwrap_or_else(Self::alert);
            }
            if agents {
                self.app.follow_agents().unwrap_or_else(Self::alert);
            }
            if talks {
                self.app.follow_conversations();
            }
            if menus {
                self.app.refresh_menus().unwrap_or_else(Self::alert);
            }
            if hot_key {
                self.app.hear_anywhere();
            }
            if icon {
                self.app.show_icon();
            }
            if theme {
                self.app.show_theme();
            }
            if lid {
                self.app.follow_lid().unwrap_or_else(Self::alert);
            }
            if devices {
                self.app.follow_devices();
            }
            if meetings {
                self.app.follow_meetings(true);
            }
            if guards {
                self.app.guard_folders().unwrap_or_else(Self::alert);
            }
            self.app.settle().unwrap_or_else(Self::alert);
        } else {
            self.run(action, msg.get("payload").unwrap_or(&Value::Null))
                .unwrap_or_else(Self::alert);
        }
    }

    fn alert(error: impl std::fmt::Display) {
        let text = error.to_string();
        match ALERT.get() {
            Some(alert) => alert(&text),
            None => drop(stitch_sdk::window::Dialog::alert("Lilo", &text)),
        }
    }

    /// Runs a command, then lets every window catch up with what it changed.
    fn run(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let result = self.command(action, payload);
        let settled = self.app.settle();
        result.and(settled)
    }

    fn command(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let text = |key| payload.get(key).and_then(Value::as_str);
        let id = || text("id").and_then(parse_id);
        let url = text("url").unwrap_or_default().trim();
        // A row of the history can hold any address, which its menu only copies.
        if action != "showHistoryRowMenu" && !url.is_empty() && !web_url(url) {
            return Ok(());
        }
        let close_extension = |next| self.dismiss(&self.extension, Self::EXTENSION_CLOSED, next);
        let close_peek = |next| self.dismiss(&self.peek, Self::PEEK_CLOSED, next);
        match action {
            _ if self.own_page_action(action, payload)? => {}
            "chromeVisualReady" if !self.ready.replace(true) => {
                self.diagnose(action, payload)?;
                self.tell_hints();
                chrome::send(self.id, self.app.update_ready().as_bytes());
                if !self.app.started.replace(true) {
                    self.app.look_for_update(false)?;
                    for profile in self.app.profiles.opened() {
                        self.app.profiles.sync_addons(&profile, true);
                        self.app.index_bookmarks(profile.core.profile_id());
                    }
                    self.app.recheck_extension_updates()?;
                    self.app.show_icon();
                    self.app.follow_devices();
                    self.app.follow_meetings(false);
                }
                self.tell_meeting();
                self.list_addons();
            }
            "pageShellChanged" => {
                self.shell_changed(payload.get("open").is_some_and(Value::truthy))?;
            }
            // Refused once the button is up again.
            "startWindowDrag" => drop(outside().start_drag(&self.window)),
            "maximizeWindow" => outside().zoom(&self.window),
            "sidebarOverlayChanged" | "setSidebarCollapseLocked" => {
                self.sidebar_changed(action, payload);
            }
            "getAppIcons" => self.list_icons(),
            "getAppNames" | "getRunningApps" => self.name_apps(action, payload),
            "togglePerfRecording" => self.app.toggle_recording()?,
            "chooseDownloadsFolder" => self.core().choose_downloads_folder()?,
            "requestDownloadsSnapshot" | "pauseDownload" | "cancelDownload" | "eraseDownload" => {
                self.downloads(action, payload);
            }
            "openDownload"
            | "removeDownloadFile"
            | "showDownloadsFolder"
            | "retryDownload"
            | "resumeDownload"
            | "showDownloadInFinder"
            | "quickLookDownload"
            | "startDownloadDrag" => self.download_files(action, payload)?,
            "clearBrowsingData" => self.clear_browsing_data(payload),
            "allowCertificateException" | "showTabSecurityInfo" => {
                self.certificate(action, payload)?;
            }
            "getContentBlockerStatus" | "updateFilterLists" => self.filter_lists(action),
            "beginTabFolderLockSetup"
            | "setTabFolderLock"
            | "changeTabFolderPassword"
            | "removeTabFolderLock"
            | "setTabFolderBiometrics"
            | "unlockTabFolder" => self.folder_lock(action, payload)?,
            "getBrowsingDataSizes" | "getWebsiteData" => self.website_data(),
            "removeWebsiteData" => {
                if let Some(site) = text("name").filter(|name| !name.is_empty()) {
                    self.remove_website_data(site)?;
                }
            }
            "allowPopups" => {
                if let (Some(tab), Some(view)) = (self.active(), self.page().view()) {
                    let private = self.private_space();
                    self.core().allow_popups(tab, private, view.state()?.url());
                }
            }
            "permissionResponse" => {
                chrome::permission::respond(&self.core(), self.id, self.page().view(), payload);
            }
            "getSitePermissions" | "setSitePermission" | "revokeSitePermission" => {
                self.permissions(action, payload);
            }
            "showFindBar" => {
                self.window.focus_embedded(self.child, "")?;
                chrome::find::show(self.id, self.page().view())?;
            }
            "findInPage" | "findNext" | "findPrevious" | "dismissFind" => {
                chrome::find::command(self.id, self.page().view(), action, payload)?;
            }
            "focusPage" => self.focus(self.page())?,
            "focusPeek" => self.focus(&self.peek)?,
            "focusExtensionSurface" => self.focus(&self.extension)?,
            "getProfileStats" => chrome::send(
                self.id,
                &ui::profile_stats(&self.app.profiles.extension_counts()),
            ),
            "createProfile" => {
                if let Some(name) = text("name").filter(|name| !name.trim().is_empty()) {
                    let (_, event) = self.app.profiles.home.create_profile(name, text("color"));
                    chrome::broadcast(&event);
                }
            }
            "updateProfile" => {
                if let Some(event) = self.app.profiles.home.update_profile(payload) {
                    chrome::broadcast(&event);
                }
            }
            "deleteProfile" => {
                if let Some(id) = id() {
                    self.delete_profile(id, text("moveTo").and_then(parse_id))?;
                }
            }
            "closeExtensionSurface" => close_extension(None)?,
            "peekURL" if !url.is_empty() => self.open_peek(url, 0)?,
            "closePeek" => close_peek(Some(self.page()))?,
            "openPeek" => self.promote_peek()?,
            "copyPageURL" => self.copy_page_url(),
            "address" => {
                close_peek(None)?;
                self.open_address()?;
            }
            "createTab" | "navigate" => {
                let destination = self.core().typed_destination(url, payload);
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
            "bookmarkTab" | "unbookmarkTab" | "pinTab" | "unpinTab" | "setTabHomeURL"
            | "returnTabHome" => {
                self.saved_tab(action, id(), url)?;
            }
            "togglePinActiveTab" | "duplicateActiveTab" => {
                self.saved_tab(action, self.active(), url)?;
            }
            "duplicateTab" => self.saved_tab("duplicateActiveTab", id(), url)?,
            "showTabContextMenu"
            | "showFolderContextMenu"
            | "showTabStackContextMenu"
            | "showTabListMenu"
            | "showSidebarContextMenu"
            | "showHistoryRowMenu"
            | "showDownloadContextMenu" => self.show_context_menu(action, payload)?,
            "showTabGlance" => {
                let target = text("tabId").and_then(parse_id).filter(|id| {
                    chrome::displaying(*id).is_none()
                        && self
                            .app
                            .windows()
                            .iter()
                            .all(|w| w.glanced.get() != Some(*id))
                        && self.core().tab_space(self.id, *id).is_some()
                });
                self.glance(target)?;
                if self.glance.view().is_none() {
                    chrome::send(self.id, GLANCE_ENDED);
                }
            }
            "hideTabGlance" => self.glance(None)?,
            "newSplitView" | "splitTab" | "splitURL" | "unsplitTab" | "closeSplitView"
            | "resizeSplit" | "movePaneLeft" | "movePaneRight" | "movePaneUp" | "movePaneDown" => {
                if self.core().split_command(self.id, action, payload)? && action != "resizeSplit" {
                    self.show_tab(action == "newSplitView")?;
                }
            }
            "deleteTabFolder" => self.delete_folder(id(), payload)?,
            "moveTabToSpace" | "moveFolderToSpace" => self.transfer(action, payload)?,
            "createSpace" | "switchSpace" | "deleteSpace" | "switchToRecentTab" => {
                self.change_space(action, payload)?;
            }
            "switchTab" | "claimTab" => id().map_or(Ok(()), |id| self.select(id))?,
            "openDroppedLinks" => {
                if self.core().open_dropped_links(self.id, payload)? {
                    self.show()?;
                }
            }
            "restoreClosedTab" => self.reopen(None)?,
            "openFile" => self.open_files()?,
            "preloadTopHit" => self.preload(url)?,
            "prepareSpaceSwitch" => self.prepare_space(id())?,
            "reportUnresponsivePage" => self.report_hang()?,
            "lockTabFolder" => {
                if let Some(id) = id() {
                    self.app.release(&self.core().lock_folder(self.id, id)?)?;
                }
            }
            "getShortcuts"
            | "recordShortcut"
            | "setShortcut"
            | "resetShortcut"
            | "applyShortcutPreset"
            | "setControlTabOrder" => self.shortcuts(action, payload)?,
            "newWindow" => self.new_window()?,
            "newLittleWindow" => self.app.open_little(None)?,
            "requestBrowserStateSync" => self.sync_space(text("spaceId").and_then(parse_id)),
            "getProcessSnapshot" => self.list_processes()?,
            "focusProcessTab" | "reloadProcessTab" | "closeProcessTab" => {
                self.process_tab(action, text("tabId").and_then(parse_id))?;
            }
            "terminateProcess" => self.end_process(payload)?,
            "getDefaultBrowserStatus" | "setDefaultBrowser" => self.default_browser(action),
            "getPageMetrics" => self.page_metrics()?,
            "openLoginItemsSettings" => {
                outside().open_url(
                    "x-apple.systempreferences:com.apple.LoginItems-Settings.extension",
                )?;
            }
            "closeWindow" => self.close()?,
            "moveTabToNewWindow" => {
                if let Some(id) = id() {
                    self.move_to_new_window(id, payload)?;
                }
            }
            "sleepHiddenTabs" | "forceLifecycleTrim" => self.sleep_all(action)?,
            "getMediaActivity" | "controlMedia" | "muteTab" | "unmuteTab" => {
                self.media(action, id(), payload)?;
            }
            "toggleMute" => {
                if let Some(id) = self.active() {
                    let core = self.core();
                    core.mute(id, !core.sound(id).1);
                }
            }
            "closeTab" if matches!(payload, Value::Null) => self.close_front()?,
            "closeTab" => self.close_tabs(id())?,
            "closeTabs" => self.close_tabs(ids(payload, "ids"))?,
            "clearUnpinnedTabs" => {
                self.release_tabs(self.core().archive_idle(self.id, self.glanced.get())?)?;
            }
            "loadArchivedTabs" => chrome::send(self.id, &self.core().archived_tabs(self.id)),
            "clearArchivedTabs" => self.core().clear_archive(self.id)?,
            "restoreArchivedTabs" => {
                if self
                    .core()
                    .restore_archived(self.id, &ids(payload, "ids"))?
                {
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
                    // Settings lists and resets the regular profile's levels.
                    let private = self.private_space().filter(|_| !reset);
                    let factor = self.core().adjust_zoom(private, site, delta)?;
                    let event = format!(r#"{{"event":"zoomChanged","level":{factor}}}"#);
                    for window in self.app.windows() {
                        let state = window.page().view().map(ViewHandle::state).transpose()?;
                        if state.is_some_and(|s| host(s.url()).as_deref() == Some(site))
                            && private == window.private_space()
                            && window.core().profile_id() == self.core().profile_id()
                        {
                            chrome::send(window.id, event.as_bytes());
                        }
                    }
                    if reset {
                        chrome::send(self.id, &self.core().zoom_levels());
                    }
                }
            }
            "scanImportSources" | "runImport" | "closeImport" | "openFullDiskAccessSettings" => {
                self.import(action, payload)?;
            }
            "getOnboardingState"
            | "setOnboardingStep"
            | "completeOnboarding"
            | "dismissDefaultBrowserInvite" => self.onboard(action, payload),
            "requestWhatsNew" | "showWhatsNew" | "whatsNewPresented" | "dismissWhatsNew" => {
                self.whats_new(action, payload)?;
            }
            "checkForUpdates"
            | "installUpdate"
            | "dismissUpdate"
            | "setAutomaticUpdates"
            | "getUpdaterStatus" => self.update(action, payload)?,
            "ready"
            | "initialStateApplied"
            | "startupMark"
            | "reportChromeError"
            | "getStartupMetrics"
            | "copyDiagnosticsReport"
            | "reportIssue"
            | "reportBrokenPage"
            | "unlockDeveloperTools" => self.diagnose(action, payload)?,
            "getAgentActivity"
            | "agentControlResponse"
            | "getAgentClients"
            | "connectAgentClient"
            | "previewAgentClient"
            | "removeAgentClient"
            | "revealAgentClientConfig"
            | "copyAgentClientEntry"
            | "revokeAgentClient"
            | "setAgentClientPermission"
            | "getAgentActionLog"
            | "openAgentActionLog" => self.agents(action, payload)?,
            "startConversation"
            | "sendConversationPrompt"
            | "cancelConversation"
            | "answerConversation"
            | "answerConversationQuestion"
            | "setConversationMode"
            | "setConversationConfig"
            | "showConversation"
            | "restoreConversation"
            | "undoConversationFile"
            | "loadAgentCatalog"
            | "checkAgent"
            | "signInAgent"
            | "loadConversations"
            | "chooseConversationProject"
            | "searchConversationFiles"
            | "previewConversationArtifact"
            | "authenticateConversation"
            | "answerConversationSignIn"
            | "openConversationSignInTerminal"
            | "loadConversationCommands"
            | "switchConversationAgent"
            | "openConversationChanges"
            | "openConversationFile"
            | "askAgent" => self.conversation_action(action, payload)?,
            "getDeviceSetup" | "forgetDeviceSetup" => self.device_setup(action),
            "joinMeeting" | "dismissMeeting" => {
                self.answer_meeting(action, text("id").unwrap_or_default())?;
            }
            "openPasswordsApp" => {
                outside().open_url("file:///System/Applications/Passwords.app")?;
            }
            "getZoomLevels" => chrome::send(self.id, &self.core().zoom_levels()),
            _ if self.terminal_action(action, payload)? => {}
            _ if self.share_action(action, payload)? => {}
            _ if spelling::toggle(&self.app.profiles.home.settings, action) => {}
            _ if self.addon_action(action, payload)? => {}
            _ if self.blocker_action(action, payload)? => {}
            _ if self.tab_action(action, payload)? => {}
            _ if self.tool_action(action, payload)? => {}
            _ => self.history(action, payload)?,
        }
        Ok(())
    }

    fn show_tab(&self, blank: bool) -> Result<()> {
        self.show()?;
        if blank {
            chrome::send(self.id, br#"{"event":"openCommandBar","selectAll":true}"#);
        }
        Ok(())
    }

    fn new_tab(&self, url: &str, background: bool) -> Result<()> {
        let id = self.core().new_tab(self.id, url, background)?;
        if background {
            self.recent.note_background(id);
        } else {
            self.show_tab(url.is_empty())?;
        }
        Ok(())
    }
}
