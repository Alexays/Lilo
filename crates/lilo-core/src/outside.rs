//! What Lilo asks of the system around it: its panels, its clipboard, other apps and the web beyond the tabs.
use std::{
    borrow::Cow,
    cell::RefCell,
    io,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};
use stitch_sdk::{
    Result, ViewHandle, native_messaging,
    window::{
        ActivationPolicy, Calendar, CalendarAccess, Clipboard, Dialog, DrawnCursor,
        FileDialogOptions, KeepAwake, LoginItem, MenuIcon, MenuItem, Notification,
        NotificationAnswer, Notifications, Power, Rect, SearchIndex, SearchItem, Secrets,
        ShareItem, Shell, StatusItem, Window, WindowApp,
    },
};

/// The system's store of secrets, which any thread can reach: each has a service and an account.
#[derive(Clone, Copy, Debug)]
pub struct Store {
    pub read: fn(&str, &str) -> io::Result<Option<Vec<u8>>>,
    pub write: fn(&str, &str, &[u8]) -> io::Result<()>,
    pub remove: fn(&str, &str) -> io::Result<bool>,
}

/// The menu of an item of the menu bar as it opens, and what hears the command chosen there.
pub type Menu = Box<dyn Fn() -> Vec<MenuItem>>;
pub type Choose = Box<dyn FnMut(&str)>;

/// What hears the answers to notifications.
pub type Heard = Box<dyn FnMut(&str, NotificationAnswer<'_>)>;

/// The system itself, unless `replace` puts another in its place where nobody is at the screen.
pub trait Outside {
    fn copy(&self, items: &[(String, Vec<u8>, String)]) -> Result<()> {
        Clipboard::write(items)
    }
    fn save_file(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>> {
        Dialog::save_file(options)
    }
    fn open_file(&self, options: &FileDialogOptions) -> Result<Vec<PathBuf>> {
        Dialog::open_file(options)
    }
    fn confirm(&self, title: &str, text: &str, ok: &str, cancel: &str) -> Result<bool> {
        Dialog::confirm(title, text, ok, cancel)
    }
    fn popup_menu(
        &self,
        window: &Window,
        items: &[MenuItem],
        x: f64,
        y: f64,
    ) -> Result<Option<String>> {
        window.popup_menu(items, x, y)
    }
    fn open_path(&self, path: &Path) -> Result<bool> {
        Shell::open_path(path)
    }
    fn reveal(&self, path: &Path) -> Result<()> {
        Shell::reveal(path)
    }
    fn quick_look(&self, window: &Window, path: PathBuf) -> Result<()> {
        window.quick_look(&[path])
    }
    fn drag_file(&self, window: &Window, path: PathBuf) -> Result<()> {
        window.drag_files(&[path])
    }
    fn share_url(&self, window: &Window, url: String, from: Rect) -> Result<()> {
        window.share(&[ShareItem::Url(url)], from)
    }
    fn draw_cursor(&self, view: &ViewHandle, cursor: Option<&DrawnCursor<'_>>) -> Result<()> {
        Window::draw_cursor(view, cursor)
    }
    fn print_pdf(&self, window: &Window, pdf: &[u8]) -> Result<()> {
        window.print_pdf(pdf)
    }
    fn show_certificate(&self, window: &Window, chain: &[&[u8]], host: &str) -> Result<()> {
        window.show_certificate(chain, host)
    }
    fn sample_color(&self, done: Box<dyn FnOnce(Option<[u8; 3]>)>) -> Result<()> {
        Shell::sample_screen_color(done)
    }
    /// Where a request of Lilo's own to `url` goes.
    fn address<'a>(&self, url: &'a str) -> Cow<'a, str> {
        Cow::Borrowed(url)
    }
    fn paste(&self) -> Result<Vec<(String, Vec<u8>, String)>> {
        Clipboard::read(true)
    }
    /// Since the user's last key, click or move.
    fn idle_time(&self) -> Duration {
        WindowApp::idle_time()
    }
    /// Keeps the machine awake while the answer lives, with its lid closed too when `lid` hears whether it is.
    fn stay_awake(&self, reason: &str, lid: Option<Box<dyn FnMut(bool)>>) -> KeepAwake {
        lid.and_then(|heard| KeepAwake::lid_closed(reason, heard).ok())
            .unwrap_or_else(|| KeepAwake::new(reason, false))
    }
    /// Keeps the machine awake while the answer lives, with its screen on too when `display`.
    fn keep_awake(&self, reason: &str, display: bool) -> KeepAwake {
        KeepAwake::new(reason, display)
    }
    fn power(&self) -> Power {
        WindowApp::power()
    }
    /// Where the daemon that a closed lid needs stands, an error where this build can have none.
    fn lid_daemon(&self) -> Result<LoginItem> {
        Shell::lid_daemon()
    }
    fn set_lid_daemon(&self, on: bool) -> Result<LoginItem> {
        Shell::set_lid_daemon(on)
    }
    fn calendar_access(&self) -> CalendarAccess {
        Calendar::access()
    }
    /// Asks the user for their calendars unless they answered before: none when they refuse.
    fn authorize_calendar(&self, done: Box<dyn FnOnce(Option<Calendar>)>) -> Result<()> {
        Calendar::authorize(done)
    }
    fn show_status(&self, icon: &MenuIcon, open: Menu, choose: Choose) -> Result<StatusItem> {
        StatusItem::new(Some(icon), "", open, choose)
    }
    fn set_activation_policy(&self, app: &WindowApp, policy: ActivationPolicy) {
        app.set_activation_policy(policy);
    }
    fn alert(&self, title: &str, text: &str) -> Result<()> {
        Dialog::alert(title, text)
    }
    fn notify(&self, notification: &Notification<'_>) -> Result<()> {
        Notifications::post(notification)
    }
    /// Hands `heard` the id of each notification the user answers, and how.
    fn hear_answers(&self, heard: Heard) -> Result<()> {
        Notifications::on_answer(heard)
    }
    fn withdraw(&self, id: &str) -> Result<()> {
        Notifications::withdraw(id)
    }
    /// Where the programs that extensions may speak to are registered.
    fn native_hosts(&self) -> Vec<PathBuf> {
        native_messaging::directories()
    }
    /// The key of a developer, as a manifest has it, whose packages count as signed by the extension store.
    fn store_key(&self) -> String {
        String::new()
    }
    /// Moves the window with the pointer, whose button must be down.
    fn start_drag(&self, window: &Window) -> Result<()> {
        window.start_drag()
    }
    fn zoom(&self, window: &Window) {
        window.zoom();
    }
    fn open_url(&self, url: &str) -> Result<bool> {
        Shell::open_external(url)
    }
    fn is_default_browser(&self) -> bool {
        Shell::is_default_browser()
    }
    fn make_default_browser(&self, done: Box<dyn FnOnce(bool)>) -> Result<()> {
        Shell::make_default_browser(done)
    }
    fn has_biometrics(&self) -> bool {
        Secrets::biometrics_available()
    }
    fn authenticate(&self, reason: &str, done: Box<dyn FnOnce(bool)>) -> Result<()> {
        Secrets::authenticate(reason, done)
    }
    fn secrets(&self) -> Store {
        Store {
            read: Secrets::read,
            write: Secrets::write,
            remove: Secrets::remove,
        }
    }
    fn index(
        &self,
        group: &str,
        add: Vec<SearchItem>,
        remove: Vec<String>,
        done: Box<dyn FnOnce(bool)>,
    ) -> Result<()> {
        SearchIndex::update(group, add, remove, done)
    }
    fn clear_index(&self, group: &str, done: Box<dyn FnOnce(bool)>) -> Result<()> {
        SearchIndex::clear(group, done)
    }
}

struct System;
impl Outside for System {}

thread_local! {
    static OUTSIDE: RefCell<Rc<dyn Outside>> = RefCell::new(Rc::new(System));
}

pub fn outside() -> Rc<dyn Outside> {
    OUTSIDE.with_borrow(Rc::clone)
}

/// Puts `other` in the system's place on this thread, and gives back what was there.
pub fn replace(other: Rc<dyn Outside>) -> Rc<dyn Outside> {
    OUTSIDE.replace(other)
}
