//! What a step does and checks through the stand-in of the system. Beside it, what the interface hears.
use super::{
    Browser, Result, Value, WAIT, WindowApp,
    around::{Around, Did},
    json,
};
use crate::restore::probe::{self, Watch};
use std::{
    cell::RefCell,
    io::{Read as _, Write as _},
    net::TcpListener,
    rc::Rc,
    time::Duration,
};
use stitch_sdk::{Context, window::NotificationAnswer};

/// The stand-in as a step finds it: nothing done, asked or served yet.
pub struct Desk<'a> {
    app: &'a WindowApp,
    b: &'a Browser,
    around: Rc<Around>,
    page: Option<RefCell<Watch<'a>>>,
    heard: RefCell<Vec<Value<'static>>>,
}

impl Drop for Desk<'_> {
    fn drop(&mut self) {
        self.around.reset();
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
        let around = Around::install();
        around.reset();
        Self {
            app,
            b,
            around,
            page: None,
            heard: RefCell::default(),
        }
    }

    pub fn run(&self, action: &str, payload: &str) -> Result<()> {
        self.b.command(action, &json::parse(payload)?)
    }

    /// Writes a setting as the interface does.
    pub fn set(&self, key: &str, value: &str) {
        super::around::set(self.b, key, value);
    }

    pub fn web(&self, start: &str) {
        start.clone_into(&mut self.around.web.borrow_mut());
    }

    pub fn trust(&self, key: &str) {
        key.clone_into(&mut self.around.key.borrow_mut());
    }

    /// What the user picks in the next panel.
    pub fn pick(&self, answer: Option<&str>) {
        self.around.pick(answer);
    }

    /// Whether the user agrees to the next question.
    pub fn say(&self, agrees: bool) {
        self.around.say(agrees);
    }

    /// Chooses in the item of the menu bar, once Lilo has one.
    pub fn choose_status(&self, command: &str) {
        let mut choose = self.around.status.take().expect("an item in the menu bar");
        choose(command);
    }

    /// Each time Lilo entered or left the Dock since the last time.
    pub fn docked(&self) -> Vec<bool> {
        self.around.docked.take()
    }

    /// Waits for the one `call` Lilo made: what it names and its bytes.
    pub fn takes(&self, call: &str) -> (String, Vec<u8>) {
        let (made, what, bytes) = self.made(1).remove(0);
        assert_eq!(made, call, "{what}");
        (what, bytes)
    }

    /// Waits for `count` calls, no more.
    pub fn made(&self, count: usize) -> Vec<Did> {
        let known = || self.around.did.borrow().len() >= count;
        self.app.run_until(WAIT, known);
        let did = self.around.did.take();
        assert_eq!(did.len(), count, "{:?}", calls(&did));
        did
    }

    /// The title and text of each notification since the last time.
    pub fn notified(&self) -> Vec<(String, String)> {
        self.around.notified.take()
    }

    /// The user answers the last notification.
    pub fn answers(&self, answer: NotificationAnswer<'_>) {
        self.around.answers(answer);
    }

    /// The user has not touched the machine for as long.
    pub fn leaves(&self, time: Duration) {
        self.around.idle.set(time);
    }

    /// Lilo asked the system for nothing more, and no answer is left over.
    pub fn idle(&self) {
        self.app.run_until(Duration::from_millis(400), || false);
        let did = self.around.did.borrow();
        assert!(did.is_empty(), "{:?}", calls(&did));
        let picks = self.around.picks.borrow();
        assert!(picks.is_empty(), "{picks:?}");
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

fn calls(did: &[Did]) -> Vec<String> {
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
