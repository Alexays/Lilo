//! Stands for the system and the web around Lilo: it keeps what Lilo hands over, answers its panels from a list, and
//! sends Lilo's own requests to a loopback server. Beside it, what the interface hears.
use super::{Browser, Result, Value, WAIT, WindowApp, json};
use crate::restore::probe::{self, Watch};
use lilo_core::outside::{self, Outside};
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::VecDeque,
    io::{Read as _, Write as _},
    net::TcpListener,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};
use stitch_sdk::{
    Context,
    window::{FileDialogOptions, MenuAction, MenuItem, NotificationButton, Rect, Window},
};

#[derive(Default)]
struct State {
    /// The call, what it names and its bytes.
    did: Vec<(&'static str, String, Vec<u8>)>,
    /// The title and text of each notification.
    notified: Vec<(String, String)>,
    /// What the user picks in the panels to come: none gives the panel up.
    picks: VecDeque<Option<String>>,
    /// The start of the server Lilo's own requests go to.
    web: String,
    /// The key packages from there are signed with, where the server stands for the store.
    key: String,
}

struct Stand(RefCell<State>);

impl Stand {
    fn note(&self, call: &'static str, what: impl Into<String>, bytes: &[u8]) {
        let did = (call, what.into(), bytes.to_vec());
        self.0.borrow_mut().did.push(did);
    }

    fn file(&self, call: &'static str, path: &Path) {
        self.note(call, path.to_str().unwrap(), &[]);
    }

    fn pick(&self) -> Option<String> {
        let pick = self.0.borrow_mut().picks.pop_front();
        pick.expect("a panel nobody answers")
    }
}

type Done = stitch_sdk::Result<()>;

impl Outside for Stand {
    fn copy(&self, items: &[(String, Vec<u8>, String)]) -> Done {
        for (kind, bytes, _) in items {
            self.note("copy", kind, bytes);
        }
        Ok(())
    }
    fn save_file(&self, options: &FileDialogOptions) -> stitch_sdk::Result<Option<PathBuf>> {
        self.note("save", options.default_name.clone().unwrap(), &[]);
        Ok(self.pick().map(PathBuf::from))
    }
    fn open_file(&self, _: &FileDialogOptions) -> stitch_sdk::Result<Vec<PathBuf>> {
        let picked = self.pick().unwrap_or_default();
        Ok(picked.lines().map(PathBuf::from).collect())
    }
    fn confirm(&self, _: &str, text: &str, _: &str, _: &str) -> stitch_sdk::Result<bool> {
        self.note("confirm", text, &[]);
        Ok(self.pick().is_some())
    }
    /// Picks an item by its title, of those that can be picked.
    fn popup_menu(
        &self,
        _: &Window,
        items: &[MenuItem],
        _: f64,
        _: f64,
    ) -> stitch_sdk::Result<Option<String>> {
        let mut titles = Vec::new();
        let mut commands = Vec::new();
        for item in items {
            if let MenuItem::Item {
                title,
                action: MenuAction::Command(command),
                enabled: true,
                ..
            } = item
            {
                titles.push(title.as_str());
                commands.push(command);
            }
        }
        self.note("menu", titles.join("|"), &[]);
        let picked = self.pick().map(|pick| {
            let at = titles.iter().position(|title| *title == pick);
            commands[at.unwrap_or_else(|| panic!("no {pick} in {titles:?}"))].clone()
        });
        Ok(picked)
    }
    fn open_path(&self, path: &Path) -> stitch_sdk::Result<bool> {
        self.file("open", path);
        Ok(true)
    }
    fn reveal(&self, path: &Path) -> Done {
        self.file("reveal", path);
        Ok(())
    }
    fn quick_look(&self, _: &Window, path: PathBuf) -> Done {
        self.file("quick look", &path);
        Ok(())
    }
    fn drag_file(&self, _: &Window, path: PathBuf) -> Done {
        self.file("drag", &path);
        Ok(())
    }
    fn share_url(&self, _: &Window, url: String, _: Rect) -> Done {
        self.note("share", url, &[]);
        Ok(())
    }
    fn print_pdf(&self, _: &Window, pdf: &[u8]) -> Done {
        self.note("print", "", pdf);
        Ok(())
    }
    fn show_certificate(&self, _: &Window, chain: &[&[u8]], host: &str) -> Done {
        self.note("certificate", host, chain[0]);
        Ok(())
    }
    fn sample_color(&self, done: Box<dyn FnOnce(Option<[u8; 3]>)>) -> Done {
        done(self.pick().map(|_| [1, 127, 255]));
        Ok(())
    }
    fn paste(&self) -> stitch_sdk::Result<Vec<(String, Vec<u8>, String)>> {
        let text = self.pick().unwrap_or_default();
        Ok(vec![("text/plain".into(), text.into(), String::new())])
    }
    fn alert(&self, title: &str, _: &str) -> Done {
        self.note("alert", title, &[]);
        Ok(())
    }
    fn notify(
        &self,
        _: &str,
        title: &str,
        body: &str,
        _: bool,
        _: &[NotificationButton<'_>],
    ) -> Done {
        let told = (title.to_owned(), body.to_owned());
        self.0.borrow_mut().notified.push(told);
        Ok(())
    }
    fn address<'a>(&self, url: &'a str) -> Cow<'a, str> {
        Cow::Owned(format!("{}{url}", self.0.borrow().web))
    }
    fn store_key(&self) -> String {
        self.0.borrow().key.clone()
    }
}

/// In the system's place until it is dropped.
pub struct Desk<'a> {
    app: &'a WindowApp,
    b: &'a Browser,
    stand: Rc<Stand>,
    before: Option<Rc<dyn Outside>>,
    page: Option<RefCell<Watch<'a>>>,
    heard: RefCell<Vec<Value<'static>>>,
}

impl Drop for Desk<'_> {
    fn drop(&mut self) {
        if let Some(before) = self.before.take() {
            outside::replace(before);
        }
    }
}

impl<'a> Desk<'a> {
    pub fn new(b: &'a Browser, app: &'a WindowApp, context: &'a Context) -> Result<Self> {
        let mut desk = Self::take(b, app);
        desk.page = Some(RefCell::new(probe::watch(context)?));
        Ok(desk)
    }

    /// Leaves the interface its events.
    pub fn take(b: &'a Browser, app: &'a WindowApp) -> Self {
        let stand = Rc::new(Stand(RefCell::default()));
        // A request nobody expects ends on this machine.
        "http://127.0.0.1:9/".clone_into(&mut stand.0.borrow_mut().web);
        Self {
            app,
            b,
            before: Some(outside::replace(Rc::<Stand>::clone(&stand))),
            stand,
            page: None,
            heard: RefCell::default(),
        }
    }

    pub fn run(&self, action: &str, payload: &str) -> Result<()> {
        self.b.command(action, &json::parse(payload)?)
    }

    /// Writes a setting as the interface does.
    pub fn set(&self, key: &str, value: &str) {
        let mut raw = br#"{"action":"setSetting","payload":{"key":"#.to_vec();
        json::string(&mut raw, key);
        raw.extend_from_slice(br#","value":"#);
        json::string(&mut raw, value);
        raw.extend_from_slice(b"}}");
        self.b.post("core", std::str::from_utf8(&raw).unwrap());
    }

    pub fn web(&self, start: &str) {
        start.clone_into(&mut self.stand.0.borrow_mut().web);
    }

    pub fn trust(&self, key: &str) {
        key.clone_into(&mut self.stand.0.borrow_mut().key);
    }

    /// What the user picks in the next panel.
    pub fn pick(&self, answer: Option<&str>) {
        let answer = answer.map(str::to_owned);
        self.stand.0.borrow_mut().picks.push_back(answer);
    }

    /// Waits for the one `call` Lilo made: what it names and its bytes.
    pub fn takes(&self, call: &str) -> (String, Vec<u8>) {
        let (made, what, bytes) = self.made(1).remove(0);
        assert_eq!(made, call, "{what}");
        (what, bytes)
    }

    /// Waits for `count` calls, no more.
    pub fn made(&self, count: usize) -> Vec<(&'static str, String, Vec<u8>)> {
        let known = || self.stand.0.borrow().did.len() >= count;
        self.app.run_until(WAIT, known);
        let did = std::mem::take(&mut self.stand.0.borrow_mut().did);
        assert_eq!(did.len(), count, "{:?}", calls(&did));
        did
    }

    /// The title and text of each notification since the last time.
    pub fn notified(&self) -> Vec<(String, String)> {
        std::mem::take(&mut self.stand.0.borrow_mut().notified)
    }

    /// Lilo asked the system for nothing more, and no answer is left over.
    pub fn idle(&self) {
        self.app.run_until(Duration::from_millis(400), || false);
        let state = self.stand.0.borrow();
        assert!(state.did.is_empty(), "{:?}", calls(&state.did));
        assert!(state.picks.is_empty(), "{:?}", state.picks);
    }

    fn listen(&self) {
        let mut heard = self.heard.borrow_mut();
        let page = self.page.as_ref().expect("the interface has its events");
        probe::drain(&mut page.borrow_mut(), |event| {
            heard.push(event.clone().into_owned());
        })
        .unwrap();
    }

    /// Waits for the next event `name` that `holds`, and forgets those of its name before it.
    pub fn hears(&self, name: &str, holds: impl Fn(&Value<'_>) -> bool) -> Value<'static> {
        self.hears_within(WAIT, name, holds)
    }

    pub fn hears_within(
        &self,
        wait: Duration,
        name: &str,
        holds: impl Fn(&Value<'_>) -> bool,
    ) -> Value<'static> {
        let found = RefCell::new(None);
        self.app.run_until(wait, || {
            self.listen();
            let mut heard = self.heard.borrow_mut();
            let named = |event: &Value<'_>| text(event, "event") == name;
            if let Some(at) = heard.iter().position(|e| named(e) && holds(e)) {
                found.replace(Some(heard.remove(at)));
                let mut place = 0;
                heard.retain(|event| {
                    place += 1;
                    place > at || !named(event)
                });
            }
            found.borrow().is_some()
        });
        found.into_inner().unwrap_or_else(|| {
            let heard = self.heard.borrow();
            let same = heard.iter().filter(|event| text(event, "event") == name);
            let same: Vec<_> = same.map(ToString::to_string).collect();
            panic!("no {name}, only {same:?}")
        })
    }

    /// Forgets the events `name` heard so far.
    pub fn forget(&self, name: &str) {
        self.listen();
        self.heard
            .borrow_mut()
            .retain(|event| text(event, "event") != name);
    }

    /// Whether an event `name` came since the last forgotten or heard.
    pub fn heard(&self, name: &str) -> bool {
        self.listen();
        let heard = self.heard.borrow();
        heard.iter().any(|event| text(event, "event") == name)
    }

    /// Clicks at a part of the window's width and height.
    pub fn click(&self, x: f64, y: f64) -> Result<()> {
        let (width, height) = self.b.window().content_size();
        let window = self.b.window();
        window.dispatch_ui_mouse_click(self.b.child(), width * x, height * y)?;
        Ok(())
    }

    pub fn open(&self, url: &str, title: &str) -> Result<()> {
        self.run("createTab", &format!(r#"{{"url":"{url}"}}"#))?;
        super::loaded(self.b, self.app, url, title);
        // A click reaches only what is drawn.
        let view = self.b.view().ok_or("no page")?;
        let drawn = "requestAnimationFrame(() => requestAnimationFrame(() => window.drawn = 1))";
        super::tools::ask(self.app, view, drawn)?;
        super::tools::answers(self.app, view, "window.drawn", "1")
    }
}

fn calls(did: &[(&'static str, String, Vec<u8>)]) -> Vec<String> {
    let calls = did
        .iter()
        .map(|did| format!("{} {} ({})", did.0, did.1, did.2.len()));
    calls.collect()
}

pub fn text<'a>(event: &'a Value<'_>, key: &str) -> &'a str {
    event.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// Answers each request, given whole, with a content type and a body; none is a 404.
pub fn serve(
    answer: impl Fn(&str) -> Option<(&'static str, Vec<u8>)> + Send + Sync + 'static,
) -> Result<String> {
    let server = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/", server.local_addr()?);
    let answer = std::sync::Arc::new(answer);
    std::thread::spawn(move || {
        for mut stream in server.incoming().flatten() {
            let answer = std::sync::Arc::clone(&answer);
            // One each: a connection made ahead says nothing until it is used.
            std::thread::spawn(move || {
                let mut bytes = [0; 8192];
                let read = stream.read(&mut bytes).unwrap_or_default();
                if read == 0 {
                    return;
                }
                let request = String::from_utf8_lossy(&bytes[..read]);
                let (status, (kind, body)) = match answer(&request) {
                    Some(found) => ("200 OK", found),
                    None => ("404 Not Found", ("text/plain", Vec::new())),
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(&body);
            });
        }
    });
    Ok(url)
}
