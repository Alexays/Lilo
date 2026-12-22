//! Stands for the system and the web around Lilo for the whole journey: it keeps what Lilo hands over, answers what it
//! asks, and sends Lilo's own requests to a loopback server.
use super::{Browser, Result, Value, WAIT, WindowApp, json};
use crate::restore::probe;
use lilo_core::{
    chrome,
    outside::{self, Choose, Menu, Outside, Store},
};
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    collections::{BTreeMap, VecDeque},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Mutex,
    time::Duration,
};
use stitch_sdk::{
    Context, ScriptedPage, ViewHandle,
    app::UiPageHandle,
    window::{
        ActivationPolicy, Calendar, CalendarAccess, DrawnCursor, FileDialogOptions, KeepAwake,
        KeyEvent, LoginItem, MenuAction, MenuIcon, MenuItem, Notification, NotificationAnswer,
        Power, Rect, SearchItem, Shortcut, StatusItem, Window,
    },
};

type Done = Box<dyn FnOnce(bool)>;
/// The call, what it names and its bytes.
pub type Did = (&'static str, String, Vec<u8>);
/// The page of a cursor, and where it is unless it goes.
pub type Drawn = (ViewHandle, Option<(f64, f64)>);

/// The secrets, by service and account.
static SECRETS: Mutex<BTreeMap<(String, String), Vec<u8>>> = Mutex::new(BTreeMap::new());
/// How many times a secret was read.
static READS: Mutex<u32> = Mutex::new(0);

thread_local! {
    static AROUND: Rc<Around> = Rc::default();
}

#[derive(Default)]
pub struct Around {
    pub did: RefCell<Vec<Did>>,
    /// The title and text of each notification.
    pub notified: RefCell<Vec<(String, String)>>,
    /// The id of the last one, those taken back, and what hears the answers.
    last_notice: RefCell<String>,
    pub withdrawn: RefCell<Vec<String>>,
    answers: RefCell<Option<outside::Heard>>,
    /// What Spotlight is told.
    pub indexed: RefCell<Vec<String>>,
    pub cursors: RefCell<Vec<Drawn>>,
    /// What the user answers to the questions to come: none refuses.
    pub picks: RefCell<VecDeque<Option<String>>>,
    /// The start of the server Lilo's own requests go to.
    pub web: RefCell<String>,
    /// The key packages from there are signed with, where the server stands for the store.
    pub key: RefCell<String>,
    default_browser: Cell<bool>,
    pub idle: Cell<Duration>,
    pub power: Cell<Power>,
    /// Where the daemon a closed lid needs stands, and whether each hold asked for it.
    pub daemon: Cell<Option<LoginItem>>,
    pub lids: RefCell<Vec<bool>>,
    /// Whether the user refused the calendars before.
    pub refused: Cell<bool>,
    /// What hears the item last put in the menu bar, and each place Lilo took: in the Dock or not.
    pub status: RefCell<Option<Choose>>,
    pub docked: RefCell<Vec<bool>>,
}

fn key(service: &str, account: &str) -> (String, String) {
    (service.to_owned(), account.to_owned())
}

/// Answers from the main loop, as the system does.
fn later(done: Done, answer: bool) -> stitch_sdk::Result<()> {
    WindowApp::after(Duration::ZERO, move || done(answer))
}

impl Outside for Around {
    fn copy(&self, items: &[(String, Vec<u8>, String)]) -> stitch_sdk::Result<()> {
        for (kind, bytes, _) in items {
            self.note("copy", kind, bytes);
        }
        Ok(())
    }
    fn save_file(&self, options: &FileDialogOptions) -> stitch_sdk::Result<Option<PathBuf>> {
        self.note("save", options.default_name.clone().unwrap(), &[]);
        Ok(self.answer().map(PathBuf::from))
    }
    fn open_file(&self, _: &FileDialogOptions) -> stitch_sdk::Result<Vec<PathBuf>> {
        let picked = self.answer().unwrap_or_default();
        Ok(picked.lines().map(PathBuf::from).collect())
    }
    fn confirm(&self, title: &str, text: &str, ok: &str, no: &str) -> stitch_sdk::Result<bool> {
        let whole = format!("{title}|{text}|{ok}|{no}");
        self.note("confirm", text, whole.as_bytes());
        Ok(self.answer().is_some())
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
        let picked = self.answer().map(|pick| {
            let at = titles.iter().position(|title| *title == pick);
            commands[at.unwrap_or_else(|| panic!("no {pick} in {titles:?}"))].clone()
        });
        Ok(picked)
    }
    fn open_path(&self, path: &Path) -> stitch_sdk::Result<bool> {
        self.file("open", path);
        Ok(true)
    }
    fn reveal(&self, path: &Path) -> stitch_sdk::Result<()> {
        self.file("reveal", path);
        Ok(())
    }
    fn quick_look(&self, _: &Window, path: PathBuf) -> stitch_sdk::Result<()> {
        self.file("quick look", &path);
        Ok(())
    }
    fn drag_file(&self, _: &Window, path: PathBuf) -> stitch_sdk::Result<()> {
        self.file("drag", &path);
        Ok(())
    }
    fn share_url(&self, _: &Window, url: String, _: Rect) -> stitch_sdk::Result<()> {
        self.note("share", url, &[]);
        Ok(())
    }
    fn print_pdf(&self, _: &Window, pdf: &[u8]) -> stitch_sdk::Result<()> {
        self.note("print", "", pdf);
        Ok(())
    }
    fn show_certificate(&self, _: &Window, chain: &[&[u8]], host: &str) -> stitch_sdk::Result<()> {
        self.note("certificate", host, chain[0]);
        Ok(())
    }
    fn sample_color(&self, done: Box<dyn FnOnce(Option<[u8; 3]>)>) -> stitch_sdk::Result<()> {
        done(self.answer().map(|_| [1, 127, 255]));
        Ok(())
    }
    fn paste(&self) -> stitch_sdk::Result<Vec<(String, Vec<u8>, String)>> {
        let text = self.answer().unwrap_or_default();
        Ok(vec![("text/plain".into(), text.into(), String::new())])
    }
    fn alert(&self, title: &str, _: &str) -> stitch_sdk::Result<()> {
        self.note("alert", title, &[]);
        Ok(())
    }
    fn notify(&self, told: &Notification<'_>) -> stitch_sdk::Result<()> {
        self.last_notice.replace(told.id.to_owned());
        let told = (told.title.to_owned(), told.body.to_owned());
        self.notified.borrow_mut().push(told);
        Ok(())
    }
    fn hear_answers(&self, heard: outside::Heard) -> stitch_sdk::Result<()> {
        self.answers.replace(Some(heard));
        Ok(())
    }
    fn withdraw(&self, id: &str) -> stitch_sdk::Result<()> {
        self.withdrawn.borrow_mut().push(id.to_owned());
        Ok(())
    }
    fn native_hosts(&self) -> Vec<PathBuf> {
        Vec::new()
    }
    fn address<'a>(&self, url: &'a str) -> Cow<'a, str> {
        // A request nobody expects ends on this machine.
        let web = self.web.borrow();
        let web = if web.is_empty() {
            "http://127.0.0.1:9/"
        } else {
            &web
        };
        Cow::Owned(format!("{web}{url}"))
    }
    fn store_key(&self) -> String {
        self.key.borrow().clone()
    }
    fn draw_cursor(
        &self,
        view: &ViewHandle,
        cursor: Option<&DrawnCursor<'_>>,
    ) -> stitch_sdk::Result<()> {
        let at = cursor.map(|cursor| (cursor.x, cursor.y));
        self.cursors.borrow_mut().push((*view, at));
        Ok(())
    }
    fn idle_time(&self) -> Duration {
        self.idle.get()
    }
    fn stay_awake(&self, reason: &str, lid: Option<Box<dyn FnMut(bool)>>) -> KeepAwake {
        self.lids.borrow_mut().push(lid.is_some());
        KeepAwake::new(reason, false)
    }
    fn power(&self) -> Power {
        self.power.get()
    }
    fn lid_daemon(&self) -> stitch_sdk::Result<LoginItem> {
        self.daemon.get().ok_or(stitch_sdk::Error::Unsupported)
    }
    fn set_lid_daemon(&self, on: bool) -> stitch_sdk::Result<LoginItem> {
        let daemon = if on { LoginItem::On } else { LoginItem::Off };
        self.daemon.set(Some(daemon));
        Ok(daemon)
    }
    fn calendar_access(&self) -> CalendarAccess {
        if self.refused.get() {
            CalendarAccess::Refused
        } else {
            CalendarAccess::NotAsked
        }
    }
    fn authorize_calendar(
        &self,
        done: Box<dyn FnOnce(Option<Calendar>)>,
    ) -> stitch_sdk::Result<()> {
        self.note("calendars", "", &[]);
        self.refused.set(true);
        WindowApp::after(Duration::ZERO, || done(None))
    }
    fn show_status(&self, _: &MenuIcon, _: Menu, choose: Choose) -> stitch_sdk::Result<StatusItem> {
        self.status.replace(Some(choose));
        Err(stitch_sdk::Error::Unsupported)
    }
    fn set_activation_policy(&self, _: &WindowApp, policy: ActivationPolicy) {
        let docked = matches!(policy, ActivationPolicy::Regular);
        self.docked.borrow_mut().push(docked);
    }
    fn start_drag(&self, _: &Window) -> stitch_sdk::Result<()> {
        self.note("drag", "", &[]);
        Ok(())
    }
    fn zoom(&self, _: &Window) {
        self.note("zoom", "", &[]);
    }
    fn open_url(&self, url: &str) -> stitch_sdk::Result<bool> {
        self.note("open", url, &[]);
        Ok(true)
    }
    fn is_default_browser(&self) -> bool {
        self.default_browser.get()
    }
    fn make_default_browser(&self, done: Done) -> stitch_sdk::Result<()> {
        let answer = self.answer().is_some();
        self.default_browser.set(answer);
        later(done, answer)
    }
    fn has_biometrics(&self) -> bool {
        true
    }
    fn authenticate(&self, reason: &str, done: Done) -> stitch_sdk::Result<()> {
        self.note("authenticate", reason, &[]);
        later(done, self.answer().is_some())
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
        let told = [&[group.to_owned()], &*added, &*gone].concat().join("|");
        self.indexed.borrow_mut().push(told);
        later(done, true)
    }
    fn clear_index(&self, group: &str, done: Done) -> stitch_sdk::Result<()> {
        self.indexed.borrow_mut().push(format!("clear {group}"));
        later(done, true)
    }
}

impl Around {
    /// In the system's place from now on.
    pub fn install() -> Rc<Self> {
        let around = AROUND.with(Rc::clone);
        outside::replace(Rc::<Self>::clone(&around));
        around
    }

    /// Forgets the calls, the answers left over and the server.
    pub fn reset(&self) {
        self.did.take();
        self.notified.take();
        self.picks.take();
        self.withdrawn.take();
        self.idle.take();
        self.web.take();
        self.key.take();
    }

    pub fn answers(&self, answer: NotificationAnswer<'_>) {
        let id = self.last_notice.borrow().clone();
        let mut answers = self.answers.take().expect("Lilo hears the answers");
        answers(&id, answer);
        self.answers.replace(Some(answers));
    }

    fn note(&self, call: &'static str, what: impl Into<String>, bytes: &[u8]) {
        let did = (call, what.into(), bytes.to_vec());
        self.did.borrow_mut().push(did);
    }

    fn file(&self, call: &'static str, path: &Path) {
        self.note(call, path.to_str().unwrap(), &[]);
    }

    fn answer(&self) -> Option<String> {
        let answer = self.picks.borrow_mut().pop_front();
        answer.unwrap_or_else(|| panic!("nobody answers {:?}", self.did.borrow().last()))
    }

    /// What the user picks in the next panel.
    pub fn pick(&self, answer: Option<&str>) {
        let answer = answer.map(str::to_owned);
        self.picks.borrow_mut().push_back(answer);
    }

    /// Whether the user agrees to the next question.
    pub fn say(&self, agrees: bool) {
        self.pick(agrees.then_some(""));
    }

    /// Forgets the calls so far, and returns the bytes those of `call` gave, or else what they named.
    pub fn did(&self, call: &str) -> Vec<String> {
        let did = self.did.take().into_iter().filter(|did| did.0 == call);
        did.map(|(_, what, bytes)| {
            if bytes.is_empty() {
                what
            } else {
                String::from_utf8_lossy(&bytes).into_owned()
            }
        })
        .collect()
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
