//! An agent's session on a tab's page, over the page's own DevTools protocol. Its scripts run in an isolated world the
//! page never sees; the console and the network come from the session's events.
use super::{
    ToolError,
    value::{self, Json, ToJson as _, string},
};
use crate::object;
use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc},
    thread,
    time::{Duration, Instant},
};
use stitch_sdk::json::Value;

pub const ANSWER: Duration = Duration::from_secs(30);
const GONE: &str = "The tab's page went away";
const SCRIPT: &str = include_str!("../../../../Lilo/Agent/AgentPage.js");
/// Requests, events and console lines kept, the oldest dropped first.
const KEPT: usize = 1000;
/// How long the DOM, then the network, hold still for a page to count as settled.
const DOM_QUIET: Duration = Duration::from_millis(200);
const NETWORK_QUIET: Duration = Duration::from_millis(500);

/// Resolves true once the DOM held still for `quietMs`, false at `maxMs` or before the document completes.
const DOM_SETTLES: &str = "new Promise(resolve => {
  let quiet
  const done = settled => { observer.disconnect(); clearTimeout(quiet); clearTimeout(cap); resolve(settled) }
  const wait = () => { clearTimeout(quiet); quiet = setTimeout(() => done(document.readyState === 'complete'), quietMs) }
  const observer = new MutationObserver(wait)
  observer.observe(document, { subtree: true, childList: true, attributes: true, characterData: true })
  const cap = setTimeout(() => done(false), maxMs)
  wait()
})";

/// The first rule that takes a request held by Fetch: its index, and the file it names. The page runs the patterns, as
/// it would its own.
const MATCHES: &str = "(rules, request) => {
  const same = (value, wanted) => typeof wanted === 'string'
    ? new RegExp(wanted).test(typeof value === 'string' ? value : JSON.stringify(value) ?? '')
    : JSON.stringify(value) === JSON.stringify(wanted)
  for (const [index, rule] of rules.entries()) {
    const groups = rule.urlPattern === undefined ? [] : new RegExp(rule.urlPattern).exec(request.url)
    if (!groups) continue
    if (rule.methods && !rule.methods.some(m => m.toUpperCase() === request.method)) continue
    const body = request.postData ?? ''
    if (rule.bodyPattern !== undefined && !new RegExp(rule.bodyPattern).test(body)) continue
    if (rule.bodyJson) {
      let parsed
      try { parsed = JSON.parse(body) } catch { continue }
      const items = Array.isArray(parsed) ? parsed : [parsed]
      if (!items.some(item => item && typeof item === 'object'
        && Object.entries(rule.bodyJson).every(([key, wanted]) => key in item && same(item[key], wanted)))) continue
    }
    const decoded = group => { try { return decodeURIComponent(group ?? '') } catch { return group } }
    return { index, path: rule.path?.replace(/\\$(\\d+)/g, (_, group) => decoded(groups[group])) }
  }
  return null
}";

/// Where the browser shows the page.
pub trait Surface: Send + Sync {
    fn send(&self, message: String);
    /// None once the tab's page is gone.
    fn state(&self) -> Option<State>;
    fn go(&self, go: Go) -> Result<(), ToolError>;
    /// The agent's mouse is at a point of the viewport, in CSS pixels.
    fn point(&self, at: (f64, f64));
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub url: String,
    pub title: String,
    pub loading: bool,
    pub failure: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Go {
    Back,
    Forward,
    Reload,
    Load(String),
}

#[derive(Clone, Debug, Default)]
pub struct Request {
    pub id: String,
    pub method: String,
    pub url: String,
    pub kind: String,
    /// Seconds on the session's clock.
    pub started: f64,
    pub ended: Option<f64>,
    pub status: Option<i64>,
    pub status_text: Option<String>,
    pub mime: Option<String>,
    /// From the start, as the network had the response's head.
    pub headers_ms: Option<f64>,
    pub size: Option<i64>,
    pub failure: Option<String>,
    pub request_headers: Option<Json>,
    pub response_headers: Option<Json>,
    pub body: Option<String>,
}

/// A network_mock rule: the first one that matches a request decides it.
#[derive(Clone, Debug)]
pub struct Rule {
    pub id: i64,
    /// As the agent gave them, which list shows.
    pub fields: Json,
    /// The file or folder the user allowed it to serve.
    pub served: Option<String>,
    pub hits: i64,
    pub error: Option<String>,
}

impl Rule {
    fn stage(&self) -> &'static str {
        if string(&self.fields, "stage") == Some("response") {
            "Response"
        } else {
            "Request"
        }
    }
}

type Reply = Result<Json, ToolError>;

#[derive(Debug, Default)]
pub struct Notes {
    next: i64,
    waiting: HashMap<i64, mpsc::Sender<Reply>>,
    world: Option<i64>,
    closed: bool,
    pub console: Vec<(String, String)>,
    pub requests: Vec<Request>,
    active: Option<Instant>,
    /// The domains whose events are kept, as their JSON.
    pub domains: BTreeSet<String>,
    pub events: Vec<String>,
    /// What emulate set, by its field.
    pub emulation: Vec<(String, Json)>,
    pub rules: Vec<Rule>,
    pub next_rule: i64,
    /// The stages Fetch holds requests at: none while no rule is set.
    held: BTreeSet<&'static str>,
    pub profiling: bool,
}

pub struct Page {
    surface: Box<dyn Surface>,
    notes: Mutex<Notes>,
    changed: Condvar,
}

impl std::fmt::Debug for Page {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Page").finish_non_exhaustive()
    }
}

/// Makes room for one more.
fn trim<T>(list: &mut Vec<T>) {
    if list.len() >= KEPT {
        list.drain(..KEPT / 2);
    }
}

fn thrown(details: &Json) -> String {
    let said = details
        .get("exception")
        .and_then(|e| string(e, "description"));
    let said = said.or_else(|| string(details, "text"));
    said.unwrap_or("The script threw").to_owned()
}

/// A console argument as the console shows it.
fn shown(argument: &Json) -> String {
    match argument.get("value") {
        Some(Value::String(text)) => text.to_string(),
        Some(value) if !matches!(value, Value::Null) => value::text(value),
        _ => {
            let mut keys = ["description", "unserializableValue", "type"].into_iter();
            let text = keys.find_map(|key| string(argument, key));
            text.unwrap_or_default().to_owned()
        }
    }
}

impl Page {
    /// A session on a page just opened, which keeps what the agent set on `before`, the tab's last one.
    pub fn open(surface: Box<dyn Surface>, before: Option<&Self>) -> Arc<Self> {
        let mut notes = Notes {
            next_rule: 1,
            ..Notes::default()
        };
        if let Some(before) = before {
            let mut before = before.notes();
            notes.console = std::mem::take(&mut before.console);
            notes.domains = std::mem::take(&mut before.domains);
            notes.emulation = std::mem::take(&mut before.emulation);
            notes.rules = std::mem::take(&mut before.rules);
            notes.next_rule = before.next_rule;
        }
        Arc::new(Self {
            surface,
            notes: Mutex::new(notes),
            changed: Condvar::new(),
        })
    }

    /// Starts the session once its messages have a way back. Answered in order, before any later call.
    pub fn start(&self) {
        let (domains, emulated, ruled) = {
            let notes = self.notes();
            let domains: Vec<_> = notes
                .domains
                .iter()
                .map(|d| format!("{d}.enable"))
                .collect();
            (
                domains,
                !notes.emulation.is_empty(),
                !notes.rules.is_empty(),
            )
        };
        let own = ["Runtime.enable", "Network.enable", "Log.enable"].map(str::to_owned);
        for method in own.into_iter().chain(domains) {
            self.post(&method, object! {});
        }
        if emulated {
            for (method, params) in self.emulation() {
                self.post(method, params);
            }
        }
        if ruled && let Some((method, params)) = self.holds() {
            self.post(method, params);
        }
    }

    pub fn notes(&self) -> MutexGuard<'_, Notes> {
        self.notes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn state(&self) -> Result<State, ToolError> {
        self.surface.state().ok_or_else(|| ToolError::new(GONE))
    }

    pub fn point(&self, at: (f64, f64)) {
        self.surface.point(at);
    }

    pub fn go(&self, go: Go) -> Result<(), ToolError> {
        self.surface.go(go)
    }

    /// The page went: every call that waits on it ends.
    pub fn close(&self) {
        let waiting = {
            let mut notes = self.notes();
            notes.closed = true;
            std::mem::take(&mut notes.waiting)
        };
        drop(waiting);
        self.changed.notify_all();
    }

    /// Sends a call whose answer nobody waits for.
    fn post(&self, method: &str, params: Json) {
        let id = {
            let mut notes = self.notes();
            notes.next += 1;
            notes.next
        };
        let message = object! { "id" => id, "method" => method, "params" => params };
        self.surface.send(value::text(&message));
    }

    /// Sends a call of the DevTools protocol and waits for its result.
    pub fn call(&self, method: &str, params: Json, limit: Duration) -> Reply {
        let (reply, answered) = mpsc::channel();
        let id = {
            let mut notes = self.notes();
            if notes.closed {
                return Err(ToolError::new(GONE));
            }
            notes.next += 1;
            let id = notes.next;
            notes.waiting.insert(id, reply);
            id
        };
        let message = object! { "id" => id, "method" => method, "params" => params };
        self.surface.send(value::text(&message));
        let answer = answered.recv_timeout(limit);
        answer.unwrap_or_else(|failure| {
            self.notes().waiting.remove(&id);
            Err(ToolError::new(match failure {
                mpsc::RecvTimeoutError::Timeout => {
                    format!("The page did not answer {method} in time")
                }
                mpsc::RecvTimeoutError::Disconnected => GONE.to_owned(),
            }))
        })
    }

    pub fn ask(&self, method: &str, params: Json) -> Reply {
        self.call(method, params, ANSWER)
    }

    /// Takes a message of the session: a reply ends its call, an event is noted.
    pub fn receive(self: &Arc<Self>, message: &str) {
        // The most frequent event only says the network is busy.
        if message.contains("\"method\":\"Network.dataReceived\"") {
            self.notes().active = Some(Instant::now());
            return;
        }
        let Some(mut parsed) = value::read(message.as_bytes()) else {
            return;
        };
        if let Some(id) = parsed.get("id").and_then(Value::as_i64) {
            let waiting = self.notes().waiting.remove(&id);
            if let Some(waiting) = waiting {
                let reply = match parsed.get("error") {
                    Some(error) => Err(ToolError::new(
                        string(error, "message").unwrap_or("The page refused the call"),
                    )),
                    None => Ok(take(&mut parsed, "result")),
                };
                let _ = waiting.send(reply);
            }
            return;
        }
        let params = take(&mut parsed, "params");
        let Some(method) = string(&parsed, "method") else {
            return;
        };
        if method == "Fetch.requestPaused" {
            let page = Arc::clone(self);
            let _ = thread::Builder::new().spawn(move || page.decide(&params));
            return;
        }
        let mut notes = self.notes();
        let domain = method.split('.').next().unwrap_or_default();
        if notes.domains.contains(domain) {
            trim(&mut notes.events);
            notes.events.push(message.to_owned());
        }
        notes.event(method, &params);
        drop(notes);
        self.changed.notify_all();
    }

    /// `body` with the agent's world in the document, once more when that document went away meanwhile.
    fn in_world(&self, body: impl Fn(i64) -> Reply) -> Reply {
        let world = || {
            if let Some(world) = self.notes().world {
                return Ok(world);
            }
            let params = object! { "frameId" => "", "worldName" => "lilo-agent" };
            let made = self.ask("Page.createIsolatedWorld", params)?;
            let made = made.get("executionContextId").and_then(Value::as_i64);
            let made =
                made.ok_or_else(|| ToolError::new("The page could not make the agent's world"))?;
            self.notes().world = Some(made);
            Ok(made)
        };
        match body(world()?) {
            Err(error) if error.message.contains("context") => {
                self.notes().world = None;
                body(world()?)
            }
            reply => reply,
        }
    }

    /// The value of `expression` in the agent's world, its promise awaited.
    pub fn evaluate(&self, expression: &str, limit: Duration) -> Reply {
        let mut reply = self.in_world(|world| {
            let params = object! {
                "expression" => expression, "contextId" => world,
                "returnByValue" => true, "awaitPromise" => true,
            };
            self.call("Runtime.evaluate", params, limit)
        })?;
        if let Some(details) = reply.get("exceptionDetails") {
            return Err(ToolError::new(thrown(details)));
        }
        Ok(take(&mut take(&mut reply, "result"), "value"))
    }

    /// Runs `code` as the console does (top-level await, the last expression's value) in the agent's world.
    pub fn console(&self, code: &str, limit: Duration) -> Result<String, ToolError> {
        const SHOW: &str = "function () {
          if (this instanceof Node) return this.outerHTML?.slice(0, 5000) ?? String(this)
          if (typeof this === 'function') return this.toString()
          try { return JSON.stringify(this, null, 2) ?? String(this) } catch { return String(this) }
        }";
        let reply = self.in_world(|world| {
            let params = object! {
                "expression" => code, "contextId" => world, "replMode" => true,
                "awaitPromise" => true, "objectGroup" => "lilo-agent",
            };
            self.call("Runtime.evaluate", params, limit)
        });
        let said = reply.and_then(|reply| {
            if let Some(details) = reply.get("exceptionDetails") {
                return Err(ToolError::new(thrown(details)));
            }
            let none = Json::Null;
            let result = reply.get("result").unwrap_or(&none);
            if let Some(object) = string(result, "objectId") {
                let params = object! { "objectId" => object, "returnByValue" => true, "functionDeclaration" => SHOW };
                let shown = self.ask("Runtime.callFunctionOn", params)?;
                let shown = shown.get("result").and_then(|r| string(r, "value"));
                return Ok(shown.unwrap_or("undefined").to_owned());
            }
            if let Some(text) = string(result, "unserializableValue") {
                return Ok(text.to_owned());
            }
            let value = result.get("value");
            Ok(value.map_or_else(|| "undefined".to_owned(), value::text))
        });
        self.post(
            "Runtime.releaseObjectGroup",
            object! { "objectGroup" => "lilo-agent" },
        );
        said
    }

    /// Calls a function of the agent's page script, brought into a document that lacks it.
    pub fn run(&self, function: &str, arguments: &Json, limit: Duration) -> Reply {
        let call = format!(
            "window.__liloAgent ? window.__liloAgent[{}]({}) : '__lilo_missing'",
            value::text(&function.json()),
            value::text(arguments)
        );
        let value = self.evaluate(&call, limit)?;
        if value.as_str() != Some("__lilo_missing") {
            return Ok(value);
        }
        self.evaluate(SCRIPT, limit)?;
        self.evaluate(&call, limit)
    }

    /// The text a function of the page script answers, empty for anything else.
    pub fn text(&self, function: &str, arguments: &Json) -> Result<String, ToolError> {
        let value = self.run(function, arguments, ANSWER)?;
        Ok(value.as_str().unwrap_or_default().to_owned())
    }

    /// The requests under way that `counts`, waited for until `until`: those left.
    pub fn drain(&self, counts: impl Fn(&Request) -> bool, until: Instant) -> Vec<Request> {
        let mut notes = self.notes();
        loop {
            let running = notes
                .requests
                .iter()
                .filter(|r| r.ended.is_none() && counts(r));
            let running: Vec<_> = running.cloned().collect();
            let left = until.saturating_duration_since(Instant::now());
            if running.is_empty() || left.is_zero() || notes.closed {
                return running;
            }
            let waited = self.changed.wait_timeout(notes, left);
            notes = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// Waits for the page to settle: the engine done loading, no request in flight and the DOM still for a moment. Up to
    /// 30 s for the loads and 5 s past the last one; false past that.
    pub fn settle(&self, until: Instant) -> bool {
        let start = Instant::now();
        let until = until.min(start + Duration::from_secs(30));
        let loading = || self.surface.state().is_some_and(|state| state.loading);
        while !loading() && start.elapsed() < NETWORK_QUIET {
            thread::sleep(Duration::from_millis(20));
        }
        let mut cap = None;
        while Instant::now() < until && !self.notes().closed {
            if loading() {
                cap = None;
                thread::sleep(Duration::from_millis(50));
                continue;
            }
            let cap =
                *cap.get_or_insert_with(|| until.min(Instant::now() + Duration::from_secs(5)));
            let left = cap.saturating_duration_since(Instant::now());
            if left.is_zero() || !self.drain(|_| true, cap).is_empty() {
                return false;
            }
            let quiet = format!(
                "((quietMs, maxMs) => {DOM_SETTLES})({}, {})",
                DOM_QUIET.as_millis(),
                left.as_millis()
            );
            let quiet = self.evaluate(&quiet, left + Duration::from_secs(1));
            if !matches!(quiet, Ok(Value::Bool(true))) || loading() {
                continue;
            }
            let notes = self.notes();
            let idle = notes.active.map_or(NETWORK_QUIET, |at| at.elapsed());
            let busy = notes.requests.iter().any(|request| request.ended.is_none());
            drop(notes);
            if idle >= NETWORK_QUIET && !busy {
                return true;
            }
            thread::sleep(NETWORK_QUIET.saturating_sub(idle));
        }
        false
    }

    /// The calls that set what `emulation` holds, every field at once.
    fn emulation(&self) -> Vec<(&'static str, Json)> {
        let notes = self.notes();
        let set = |key: &str| {
            let known = notes.emulation.iter().find(|(known, _)| known == key);
            known.map(|(_, value)| value.clone())
        };
        let text = |key| set(key).unwrap_or_else(|| "".json());
        let number = |key| set(key).unwrap_or(Json::Int(0));
        let mut calls = vec![(
            "Emulation.setUserAgentOverride",
            object! { "userAgent" => text("userAgent") },
        )];
        if set("width").is_some() || set("deviceScaleFactor").is_some() {
            let metrics = object! {
                "width" => number("width"), "height" => number("height"),
                "deviceScaleFactor" => number("deviceScaleFactor"), "mobile" => false,
            };
            calls.push(("Emulation.setDeviceMetricsOverride", metrics));
        } else {
            calls.push(("Emulation.clearDeviceMetricsOverride", object! {}));
        }
        let feature = |(field, name, _): &(&str, &'static str, _)| {
            Some(object! { "name" => *name, "value" => set(field)? })
        };
        let features: Vec<_> = MEDIA.iter().filter_map(feature).collect();
        calls.push((
            "Emulation.setEmulatedMedia",
            object! { "media" => text("media"), "features" => features },
        ));
        drop(notes);
        calls
    }

    pub fn emulate(&self) -> Result<(), ToolError> {
        for (method, params) in self.emulation() {
            self.ask(method, params)?;
        }
        Ok(())
    }

    /// The call that makes Fetch hold requests at the stages the rules name, none when it already does.
    fn holds(&self) -> Option<(&'static str, Json)> {
        let mut notes = self.notes();
        let stages: BTreeSet<_> = notes.rules.iter().map(Rule::stage).collect();
        if stages == notes.held {
            return None;
        }
        notes.held = stages;
        if notes.held.is_empty() {
            return Some(("Fetch.disable", object! {}));
        }
        let pattern =
            |stage: &&'static str| object! { "urlPattern" => "*", "requestStage" => *stage };
        let patterns: Vec<_> = notes.held.iter().map(pattern).collect();
        drop(notes);
        Some(("Fetch.enable", object! { "patterns" => patterns }))
    }

    pub fn hold(&self) -> Result<(), ToolError> {
        if let Some((method, params)) = self.holds() {
            self.ask(method, params)?;
        }
        Ok(())
    }

    /// Decides a request Fetch holds by the first rule that takes it, letting it go on unchanged without one.
    fn decide(&self, paused: &Json) {
        let Some(id) = string(paused, "requestId") else {
            return;
        };
        let answered = ["responseStatusCode", "responseErrorReason"];
        let answered = answered.iter().any(|key| paused.get(key).is_some());
        let (stage, on) = if answered {
            ("Response", "Fetch.continueResponse")
        } else {
            ("Request", "Fetch.continueRequest")
        };
        if !matches!(self.mocked(paused, id, stage), Ok(true)) {
            self.post(on, object! { "requestId" => id });
        }
    }

    /// False when no rule takes the request or the one that does changes nothing.
    fn mocked(&self, paused: &Json, id: &str, stage: &str) -> Result<bool, ToolError> {
        let none = Json::Null;
        let request = paused.get("request").unwrap_or(&none);
        let mut rules = self.notes().rules.clone();
        rules.retain(|rule| rule.stage() == stage);
        let mut fields = Vec::new();
        for rule in &rules {
            let mut given = rule.fields.clone();
            let path = given.get("response").and_then(|r| string(r, "path"));
            let path = path.map(str::to_owned);
            value::set(&mut given, "path", path);
            fields.push(given);
        }
        if fields.is_empty() {
            return Ok(false);
        }
        let taken = format!(
            "({MATCHES})({}, {})",
            value::text(&Json::Array(fields)),
            value::text(request)
        );
        let taken = self.evaluate(&taken, Duration::from_secs(5))?;
        let index = taken.get("index").and_then(Value::as_i64);
        let index = index.and_then(|index| usize::try_from(index).ok());
        let Some(rule) = index.and_then(|index| rules.get(index)) else {
            return Ok(false);
        };
        let noted = |note: &dyn Fn(&mut Rule)| {
            let mut notes = self.notes();
            if let Some(rule) = notes.rules.iter_mut().find(|known| known.id == rule.id) {
                note(rule);
            }
        };
        noted(&|rule| rule.hits += 1);
        if let Some(delay) = rule.fields.get("delayMs").and_then(Value::as_f64) {
            let delay = delay.clamp(0., 600_000.) / 1000.;
            thread::sleep(Duration::from_secs_f64(delay));
        }
        let Some((method, params)) = outcome(rule, id, stage, string(&taken, "path")) else {
            return Ok(false);
        };
        let done = self.ask(method, params);
        if let Err(error) = &done {
            noted(&|rule| rule.error = Some(error.message.clone()));
        }
        done.map(|_| true)
    }
}

/// The media features emulate sets, by its field, with the values each takes.
pub const MEDIA: [(&str, &str, [&str; 2]); 3] = [
    ("colorScheme", "prefers-color-scheme", ["light", "dark"]),
    (
        "reducedMotion",
        "prefers-reduced-motion",
        ["reduce", "no-preference"],
    ),
    ("contrast", "prefers-contrast", ["more", "no-preference"]),
];

/// The protocol's names for a request's failures.
pub const FAILURES: [(&str, &str); 4] = [
    ("General", "Failed"),
    ("AccessControl", "AccessDenied"),
    ("Cancellation", "Aborted"),
    ("Timeout", "TimedOut"),
];

fn headers(fields: Option<&Json>) -> Vec<Json> {
    let fields = fields.and_then(Value::as_object).unwrap_or_default();
    let header = |(name, value): &(_, Json)| {
        let name: &std::borrow::Cow<'_, str> = name;
        let value = value
            .as_str()
            .map_or_else(|| value::text(value), str::to_owned);
        object! { "name" => name.as_ref(), "value" => value }
    };
    fields.iter().map(header).collect()
}

/// What a rule makes of a request, none when it lets it through.
fn outcome(rule: &Rule, id: &str, stage: &str, path: Option<&str>) -> Option<(&'static str, Json)> {
    let fields = &rule.fields;
    if let Some(error) = string(fields, "error") {
        let reason = FAILURES.iter().find(|(name, _)| *name == error);
        let reason = reason.map_or("Failed", |(_, reason)| reason);
        let params = object! { "requestId" => id, "errorReason" => reason };
        return Some(("Fetch.failRequest", params));
    }
    if let Some(response) = fields.get("response").filter(|r| r.as_object().is_some()) {
        let status = response.get("status").and_then(Value::as_i64);
        let mut status = status.unwrap_or(200);
        let mut mime = string(response, "mimeType").map(str::to_owned);
        let mut body = string(response, "bodyBase64").map_or_else(
            || base64(string(response, "body").unwrap_or_default().as_bytes()),
            str::to_owned,
        );
        if let Some(served) = &rule.served {
            if let Some(bytes) = path.and_then(|path| serve(served, path)) {
                body = base64(&bytes);
                mime = mime.or_else(|| path.map(|path| mime_of(path).to_owned()));
            } else {
                (status, body) = (404, String::new());
            }
        }
        let mut headers = headers(response.get("headers"));
        let typed = |header: &Json| {
            string(header, "name").is_some_and(|name| name.eq_ignore_ascii_case("content-type"))
        };
        if !headers.iter().any(typed) {
            let mime = mime.unwrap_or_else(|| "text/plain".to_owned());
            headers.push(object! { "name" => "Content-Type", "value" => mime });
        }
        let mut answer = object! {
            "requestId" => id, "responseCode" => status, "responseHeaders" => headers, "body" => body,
        };
        if let Some(phrase) = string(response, "statusText") {
            value::set(&mut answer, "responsePhrase", phrase);
        }
        return Some(("Fetch.fulfillRequest", answer));
    }
    let modify = fields.get("modify").filter(|_| stage == "Request")?;
    let mut changed = object! { "requestId" => id };
    for key in ["url", "method"] {
        if let Some(text) = string(modify, key) {
            value::set(&mut changed, key, text);
        }
    }
    if let Some(data) = string(modify, "postData") {
        value::set(&mut changed, "postData", base64(data.as_bytes()));
    }
    if modify.get("headers").is_some() {
        value::set(&mut changed, "headers", headers(modify.get("headers")));
    }
    Some(("Fetch.continueRequest", changed))
}

/// Reads the file a rule names; a group of its pattern may not climb out of the folder the user allowed.
fn serve(served: &str, path: &str) -> Option<Vec<u8>> {
    let file = std::fs::canonicalize(path).ok()?;
    let allowed = std::fs::canonicalize(served).ok()?;
    let inside = if served.ends_with('/') {
        file.starts_with(&allowed)
    } else {
        file == allowed
    };
    inside.then(|| std::fs::read(file).ok())?
}

pub fn mime_of(path: &str) -> &'static str {
    let end = path
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    match end.as_str() {
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "json" | "map" => "application/json",
        "txt" | "log" => "text/plain",
        "md" => "text/markdown",
        "csv" => "text/csv",
        "xml" => "application/xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "heic" => "image/heic",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "wasm" => "application/wasm",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        _ => "application/octet-stream",
    }
}

pub fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let part = |at| u32::from(chunk.get(at).copied().unwrap_or_default());
        let bits = part(0) << 16 | part(1) << 8 | part(2);
        for at in 0..4 {
            if at > chunk.len() {
                out.push('=');
            } else {
                out.push(char::from(DIGITS[(bits >> (18 - 6 * at) & 63) as usize]));
            }
        }
    }
    out
}

/// Takes the value under `key` out, null without one.
pub fn take(value: &mut Json, key: &str) -> Json {
    if let Json::Object(fields) = value
        && let Some((_, item)) = fields.iter_mut().find(|(name, _)| name == key)
    {
        return std::mem::replace(item, Json::Null);
    }
    Json::Null
}

impl Notes {
    pub fn note(&mut self, level: &str, text: String) {
        trim(&mut self.console);
        self.console.push((level.to_owned(), text));
    }

    fn event(&mut self, method: &str, params: &Json) {
        match method {
            "Runtime.consoleAPICalled" => {
                let level = match string(params, "type").unwrap_or("log") {
                    "assert" => "error",
                    level => level,
                };
                let arguments = params.get("args").and_then(Value::as_array);
                let arguments: Vec<_> = arguments.unwrap_or_default().iter().map(shown).collect();
                self.note(level, arguments.join(" "));
            }
            "Runtime.exceptionThrown" => {
                if let Some(details) = params.get("exceptionDetails") {
                    self.note("error", thrown(details));
                }
            }
            "Log.entryAdded" => {
                if let Some(entry) = params.get("entry") {
                    let text = string(entry, "text").unwrap_or_default().to_owned();
                    self.note(string(entry, "level").unwrap_or("log"), text);
                }
            }
            "Runtime.executionContextsCleared" => {
                // A new document: the world is made again in it, and the console is its own, past Lilo's own notes.
                self.world = None;
                self.console.retain(|(level, _)| level == "info");
            }
            "Runtime.executionContextDestroyed" => {
                let gone = params.get("executionContextId").and_then(Value::as_i64);
                if gone == self.world {
                    self.world = None;
                }
            }
            "Network.requestWillBeSent" => self.sent(params),
            "Network.responseReceived" | "Network.loadingFinished" | "Network.loadingFailed" => {
                self.active = Some(Instant::now());
                let id = string(params, "requestId").unwrap_or_default();
                let known = self.requests.iter_mut().rev().find(|r| r.id == id);
                let Some(request) = known else { return };
                if method == "Network.responseReceived" {
                    if let Some(response) = params.get("response") {
                        request.answered(response);
                    }
                    return;
                }
                let at = params.get("timestamp").and_then(Value::as_f64);
                request.ended = at.or(Some(request.started));
                let size = params.get("encodedDataLength").and_then(Value::as_f64);
                #[expect(clippy::cast_possible_truncation, reason = "a response's bytes")]
                {
                    request.size = size.map(|size| size as i64);
                }
                request.failure = string(params, "errorText").map(str::to_owned);
            }
            _ => {}
        }
    }

    fn sent(&mut self, params: &Json) {
        self.active = Some(Instant::now());
        let (Some(id), Some(request)) = (string(params, "requestId"), params.get("request")) else {
            return;
        };
        let url = string(request, "url").unwrap_or_default().to_owned();
        // A redirect goes on under the same id.
        if let Some(known) = self.requests.iter_mut().rev().find(|r| r.id == id) {
            known.url = url;
            return;
        }
        trim(&mut self.requests);
        self.requests.push(Request {
            id: id.to_owned(),
            method: string(request, "method").unwrap_or("GET").to_owned(),
            url,
            kind: string(params, "type").unwrap_or_default().to_owned(),
            started: params
                .get("timestamp")
                .and_then(Value::as_f64)
                .unwrap_or_default(),
            request_headers: request.get("headers").cloned(),
            body: string(request, "postData").map(str::to_owned),
            ..Request::default()
        });
    }
}

impl Request {
    fn answered(&mut self, response: &Json) {
        let text = |key| string(response, key).map(str::to_owned);
        self.status = response.get("status").and_then(Value::as_i64);
        self.status_text = text("statusText");
        self.mime = text("mimeType").filter(|mime| !mime.is_empty());
        self.response_headers = response.get("headers").cloned();
        let timing = response
            .get("timing")
            .and_then(|t| t.get("receiveHeadersEnd"));
        self.headers_ms = timing.and_then(Value::as_f64);
    }

    pub fn took_ms(&self) -> Option<i64> {
        self.ended
            .map(|ended| rounded((ended - self.started) * 1000.))
    }
}

#[expect(clippy::cast_possible_truncation, reason = "milliseconds")]
pub const fn rounded(value: f64) -> i64 {
    value.round() as i64
}

#[cfg(test)]
pub(crate) mod tests;
