//! Stands for the system around Lilo for the whole journey: it keeps what Lilo hands over and answers what it asks.
use super::{Browser, Result, Value, WAIT, WindowApp, json};
use crate::restore::probe;
use lilo_core::{
    chrome,
    outside::{self, Outside, Store},
};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, VecDeque},
    path::PathBuf,
    rc::Rc,
    sync::Mutex,
    time::Duration,
};
use stitch_sdk::{
    Context, ScriptedPage,
    app::UiPageHandle,
    window::{FileDialogOptions, KeyEvent, SearchItem, Shortcut, Window},
};

type Done = Box<dyn FnOnce(bool)>;

/// The secrets, by service and account.
static SECRETS: Mutex<BTreeMap<(String, String), Vec<u8>>> = Mutex::new(BTreeMap::new());
/// How many times a secret was read.
static READS: Mutex<u32> = Mutex::new(0);

#[derive(Default)]
pub struct Around {
    did: RefCell<Vec<(&'static str, String)>>,
    /// What the user answers to the next question.
    says: Cell<Option<bool>>,
    folders: RefCell<VecDeque<PathBuf>>,
    default_browser: Cell<bool>,
    pub idle: Cell<Duration>,
}

fn key(service: &str, account: &str) -> (String, String) {
    (service.to_owned(), account.to_owned())
}

/// Answers from the main loop, as the system does.
fn later(done: Done, answer: bool) -> stitch_sdk::Result<()> {
    WindowApp::after(Duration::ZERO, move || done(answer))
}

impl Outside for Around {
    fn idle_time(&self) -> Duration {
        self.idle.get()
    }
    fn alert(&self, title: &str, _: &str) -> stitch_sdk::Result<()> {
        self.note("alert", title);
        Ok(())
    }
    fn copy(&self, items: &[(String, Vec<u8>, String)]) -> stitch_sdk::Result<()> {
        for (_, bytes, _) in items {
            self.note("copy", String::from_utf8_lossy(bytes));
        }
        Ok(())
    }
    fn open_file(&self, _: &FileDialogOptions) -> stitch_sdk::Result<Vec<PathBuf>> {
        Ok(self.folders.borrow_mut().pop_front().into_iter().collect())
    }
    fn confirm(&self, title: &str, text: &str, ok: &str, no: &str) -> stitch_sdk::Result<bool> {
        self.note("confirm", format!("{title}|{text}|{ok}|{no}"));
        Ok(self.answer())
    }
    fn start_drag(&self, _: &Window) -> stitch_sdk::Result<()> {
        self.note("drag", "");
        Ok(())
    }
    fn zoom(&self, _: &Window) {
        self.note("zoom", "");
    }
    fn open_url(&self, url: &str) -> stitch_sdk::Result<bool> {
        self.note("open", url);
        Ok(true)
    }
    fn is_default_browser(&self) -> bool {
        self.default_browser.get()
    }
    fn make_default_browser(&self, done: Done) -> stitch_sdk::Result<()> {
        let answer = self.answer();
        self.default_browser.set(answer);
        later(done, answer)
    }
    fn has_biometrics(&self) -> bool {
        true
    }
    fn authenticate(&self, reason: &str, done: Done) -> stitch_sdk::Result<()> {
        self.note("authenticate", reason);
        later(done, self.answer())
    }
    fn secrets(&self) -> Store {
        Store {
            read: |service, account| {
                let secret = SECRETS.lock().unwrap().get(&key(service, account)).cloned();
                *READS.lock().unwrap() += 1;
                Ok(secret)
            },
            write: |service, account, secret| {
                let secret = secret.to_vec();
                SECRETS
                    .lock()
                    .unwrap()
                    .insert(key(service, account), secret);
                Ok(())
            },
            remove: |service, account| {
                let removed = SECRETS.lock().unwrap().remove(&key(service, account));
                Ok(removed.is_some())
            },
        }
    }
    fn index(
        &self,
        group: &str,
        add: Vec<SearchItem>,
        remove: Vec<String>,
        done: Done,
    ) -> stitch_sdk::Result<()> {
        let added: Vec<_> = add
            .iter()
            .map(|item| format!("+{} {}", item.url, item.title))
            .collect();
        let gone: Vec<_> = remove.iter().map(|url| format!("-{url}")).collect();
        self.note(
            "index",
            [&[group.to_owned()], &*added, &*gone].concat().join("|"),
        );
        later(done, true)
    }
    fn clear_index(&self, group: &str, done: Done) -> stitch_sdk::Result<()> {
        self.note("clear", group);
        later(done, true)
    }
}

impl Around {
    pub fn install() -> Rc<Self> {
        let around = Rc::new(Self::default());
        outside::replace(Rc::<Self>::clone(&around));
        around
    }

    fn note(&self, call: &'static str, what: impl Into<String>) {
        self.did.borrow_mut().push((call, what.into()));
    }

    fn answer(&self) -> bool {
        let answer = self.says.take();
        answer.unwrap_or_else(|| panic!("nobody answers {:?}", self.did.borrow().last()))
    }

    /// The user's next answer.
    pub fn say(&self, answer: bool) {
        self.says.set(Some(answer));
    }

    /// The folder chosen in the next panel; without one the panel is cancelled.
    pub fn choose(&self, folder: PathBuf) {
        self.folders.borrow_mut().push_back(folder);
    }

    /// Forgets the calls so far, and returns what those of `call` named.
    pub fn did(&self, call: &str) -> Vec<String> {
        let did = self.did.take().into_iter();
        did.filter(|did| did.0 == call).map(|did| did.1).collect()
    }

    /// The accounts and secrets of a service.
    pub fn secrets(service: &str) -> Vec<(String, Vec<u8>)> {
        let secrets = SECRETS.lock().unwrap();
        let own = secrets.iter().filter(|(key, _)| key.0 == service);
        let own = own
            .map(|(key, secret)| (key.1.clone(), secret.clone()))
            .collect();
        drop(secrets);
        own
    }

    pub fn reads() -> u32 {
        *READS.lock().unwrap()
    }
}

/// Hears a window beside its interface, which gets each event as the test waits.
pub struct Heard<'a> {
    app: &'a WindowApp,
    window: u64,
    page: RefCell<ScriptedPage<'a>>,
    interface: UiPageHandle,
    events: RefCell<VecDeque<Value<'static>>>,
}

impl Drop for Heard<'_> {
    fn drop(&mut self) {
        self.drain();
        chrome::redirect(self.window, self.interface);
    }
}

impl<'a> Heard<'a> {
    pub fn new(app: &'a WindowApp, context: &'a Context, window: u64) -> Result<Self> {
        let page = probe::open(context)?;
        let interface = chrome::redirect(window, page.ui_handle()).ok_or("no such window")?;
        Ok(Self {
            app,
            window,
            page: RefCell::new(page),
            interface,
            events: RefCell::default(),
        })
    }

    pub fn drain(&self) {
        let mut events = self.events.borrow_mut();
        let start = events.len();
        let page = &mut self.page.borrow_mut();
        probe::drain(page, |event| events.push_back(event.clone().into_owned())).unwrap();
        for event in events.range(start..) {
            // A Little window can be gone with its interface.
            let _ = self
                .interface
                .call_global(0, "__lilo.receive", &event.to_string());
        }
    }

    pub fn wait(&self, what: &str, mut done: impl FnMut() -> bool) {
        wait(self.app, what, || {
            self.drain();
            done()
        });
    }

    /// Waits for the event `name` that `holds`, and forgets those before it.
    pub fn hears(&self, name: &str, holds: impl Fn(&Value<'_>) -> bool) -> Value<'static> {
        let mut found = None;
        let mut passed = Vec::new();
        self.app.run_until(WAIT, || {
            self.drain();
            while found.is_none()
                && let Some(event) = self.events.borrow_mut().pop_front()
            {
                if text(&event, "event") == name && holds(&event) {
                    found = Some(event);
                } else {
                    passed.push(event.to_string().chars().take(300).collect::<String>());
                }
            }
            found.is_some()
        });
        found.unwrap_or_else(|| panic!("no {name}, only {passed:#?}"))
    }

    /// The names of the events that came since.
    pub fn rest(&self) -> Vec<String> {
        self.app.run_until(Duration::from_millis(400), || {
            self.drain();
            false
        });
        let events = self.events.take();
        events.iter().map(|e| text(e, "event").to_owned()).collect()
    }
}

pub fn run(b: &Browser, action: &str, payload: &str) -> Result<()> {
    b.command(action, &json::parse(payload)?)
}

/// Writes a setting as the interface does.
pub fn set(b: &Browser, key: &str, value: &str) {
    let mut raw = br#"{"action":"setSetting","payload":{"key":"#.to_vec();
    json::string(&mut raw, key);
    raw.extend_from_slice(br#","value":"#);
    json::string(&mut raw, value);
    raw.extend_from_slice(b"}}");
    b.post("core", std::str::from_utf8(&raw).unwrap());
}

pub fn text<'a>(event: &'a Value<'_>, key: &str) -> &'a str {
    event.get(key).and_then(Value::as_str).unwrap_or_default()
}

pub fn on(event: &Value<'_>, key: &str) -> bool {
    event.get(key).is_some_and(Value::truthy)
}

pub fn wait(app: &WindowApp, what: &str, done: impl FnMut() -> bool) {
    assert!(app.run_until(WAIT, done), "{what}");
}

/// Types in the interface's field with the focus: `\t` and `\r` are the keys.
pub fn type_in(b: &Browser, typed: &str) -> Result<()> {
    for letter in typed.chars() {
        let code = match letter {
            '\t' => 48,
            '\r' => 36,
            '\u{1b}' => 53,
            _ => 0,
        };
        let text = letter.to_string();
        b.window().dispatch_ui_key_text(b.child(), code, &text)?;
    }
    Ok(())
}

pub fn press(key: &str, modifiers: u8) -> KeyEvent {
    KeyEvent::Down(Shortcut {
        key: key.into(),
        modifiers,
        page_first: false,
    })
}
