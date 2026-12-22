//! What Lilo asks of the system around it: its panels, its clipboard, other apps and the web beyond the tabs.
use std::{
    borrow::Cow,
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
};
use stitch_sdk::{
    Result, ViewHandle,
    window::{
        Clipboard, Dialog, DrawnCursor, FileDialogOptions, MenuItem, NotificationButton,
        Notifications, Rect, ShareItem, Shell, Window,
    },
};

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
    fn alert(&self, title: &str, text: &str) -> Result<()> {
        Dialog::alert(title, text)
    }
    fn notify(
        &self,
        id: &str,
        title: &str,
        body: &str,
        sound: bool,
        buttons: &[NotificationButton<'_>],
    ) -> Result<()> {
        Notifications::post(id, title, body, sound, buttons)
    }
    /// The key of a developer, as a manifest has it, whose packages count as signed by the extension store.
    fn store_key(&self) -> String {
        String::new()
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
