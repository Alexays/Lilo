//! The agent socket: a Unix domain socket in Lilo's folder, which only its user's processes reach, serving the part of
//! MCP agents use, one JSON-RPC message per line. One thread sleeps on the socket, one on each connection, and a tool
//! call has its own while it runs.
use super::{
    Answer, Content, ToolError,
    log::{self, Log},
    page::Page,
    tools,
    value::{self, Json, ToJson as _, string},
};
use crate::object;
use std::{
    fs,
    io::{self, BufRead as _, BufReader, Read as _, Write as _},
    net::Shutdown,
    os::unix::{
        fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};
use stitch_sdk::{
    json::Value,
    window::{Peer, Secrets, Shell},
};

const VERSIONS: [&str; 3] = ["2024-11-05", "2025-03-26", "2025-06-18"];
/// Requests are small JSON: files travel as paths, never inline.
const MAX_MESSAGE: u64 = 4 << 20;
/// Tool calls end by then, before MCP clients give up at 60 s with a bare timeout.
const DEADLINE: Duration = Duration::from_secs(55);
const PROGRESS: Duration = Duration::from_secs(10);
/// No call outlives this, the profile tools' own waits included.
const LONGEST: Duration = Duration::from_mins(15);

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the server asks of the app. Every method may block its thread but `changed` and `left`.
pub trait Desk: Send + Sync + 'static {
    /// Whether the agent may work without a question: a conversation of Lilo's own, one that comes back, one allowed.
    fn admit(&self, session: &Arc<Session>, greeting: &Greeting<'_>) -> bool;
    /// Asks the user; none when they did not answer.
    fn ask(&self, session: &Arc<Session>) -> Option<bool>;
    /// The agent is in: its tabs can carry its name.
    fn welcome(&self, session: &Arc<Session>);
    fn call(&self, call: &Call) -> Answer;
    /// Asks before `action` unless the user's settings allow it; true once they allowed it themselves.
    fn approve(&self, call: &Call, action: &Action) -> Result<bool, ToolError>;
    /// The hosts the agent's tabs show.
    fn hosts(&self, call: &Call) -> Vec<String>;
    /// A blank page out of sight, gone with its last handle.
    fn blank(&self) -> Result<Arc<Page>, ToolError>;
    /// The host of the tab a call names, for the log.
    fn host(&self, call: &Call) -> Option<String>;
    /// Where calls are noted, none when the user turned that off.
    fn log(&self) -> Option<&Log>;
    /// A session, one of its calls or its folder's name changed.
    fn changed(&self, session: &Arc<Session>);
    /// The connection ended.
    fn left(&self, session: &Arc<Session>);
}

/// How an agent introduces itself.
#[derive(Debug, Default)]
pub struct Greeting<'a> {
    /// Given to the agents Lilo starts for its conversations.
    pub conversation: Option<&'a str>,
    /// Given at an earlier handshake: only the program the user let in has it.
    pub resumes: Option<&'a str>,
}

/// What a tool is about to do that can change more than the page.
#[derive(Debug, Default)]
pub struct Action {
    /// "click", "enter", "fetch" or "upload".
    pub kind: &'static str,
    pub label: String,
    /// It signs in, pays, deletes, publishes or sends.
    pub sensitive: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Standing {
    #[default]
    New,
    /// The user has a question to answer.
    Asked,
    Allowed,
    Refused,
    /// The question ended unanswered: the next call asks again.
    Unanswered,
}

/// What an agent said of itself.
#[derive(Debug, Default, Clone)]
pub struct Info {
    pub client: String,
    /// What an approval binds to, empty when Lilo cannot tell which program this is.
    pub identity: String,
    pub executable: String,
    pub project: Option<String>,
    /// The tab of the conversation Lilo started it for.
    pub conversation: Option<String>,
    pub standing: Standing,
    /// It offered its project folders at the handshake.
    roots: bool,
}

#[derive(Debug)]
pub struct Session {
    pub id: u64,
    pub info: Mutex<Info>,
    /// Gives the session back to the program that comes back with it.
    pub token: String,
    out: Mutex<UnixStream>,
    closed: AtomicBool,
    /// By request id, until their work ends.
    calls: Mutex<Vec<(String, Arc<Call>)>>,
}

impl Session {
    pub fn info(&self) -> MutexGuard<'_, Info> {
        lock(&self.info)
    }

    pub fn closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    /// Ends the connection; its thread then tells the app.
    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
        let _ = lock(&self.out).shutdown(Shutdown::Both);
    }

    /// The calls running now.
    pub fn calls(&self) -> Vec<Arc<Call>> {
        let calls = lock(&self.calls);
        calls.iter().map(|(_, call)| Arc::clone(call)).collect()
    }

    /// The user stopped the agent: each of its calls answers with an error, as its turn waits on them.
    pub fn stop(&self) {
        for call in self.calls() {
            call.stop();
        }
    }

    fn send(&self, message: &Json) {
        let mut line = Vec::new();
        value::write(&mut line, message);
        line.push(b'\n');
        let mut out = lock(&self.out);
        // A failed write may leave a partial line, so nothing more goes out.
        if out.write_all(&line).is_err() {
            let _ = out.shutdown(Shutdown::Both);
        }
    }
}

enum Outcome {
    Done(Answer),
    /// The client no longer waits.
    Cancelled,
    Stopped,
}

/// A tool call under way.
#[derive(Debug)]
pub struct Call {
    pub session: Arc<Session>,
    pub tool: String,
    pub arguments: Json,
    pub started: Instant,
    /// Every wait of the call ends by then.
    pub deadline: Instant,
    /// It sent something that can change the site.
    pub sent: Arc<AtomicBool>,
    /// It waits for the user's answer.
    pub waiting: Arc<AtomicBool>,
    /// It is a step of another call.
    pub nested: bool,
    cancelled: Arc<AtomicBool>,
    end: mpsc::Sender<Outcome>,
}

impl std::fmt::Debug for Outcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Outcome")
    }
}

impl Call {
    pub fn tab(&self) -> Option<i64> {
        self.arguments.get("tabId").and_then(Value::as_i64)
    }

    pub fn text(&self, key: &str) -> Option<&str> {
        string(&self.arguments, key)
    }

    pub fn number(&self, key: &str) -> Option<f64> {
        self.arguments.get(key).and_then(Value::as_f64)
    }

    pub fn flag(&self, key: &str) -> bool {
        self.arguments.get(key).is_some_and(Value::truthy)
    }

    pub fn required(&self, key: &str) -> Result<&str, ToolError> {
        let text = self.text(key).filter(|text| !text.is_empty());
        text.ok_or_else(|| ToolError::new(format!("{key} is required")))
    }

    /// A wait of `limit`, cut at the call's end.
    pub fn until(&self, limit: Duration) -> Instant {
        self.deadline.min(Instant::now() + limit)
    }

    /// Between two steps: a call its client gave up on goes no further.
    pub fn check(&self) -> Result<(), ToolError> {
        if self.cancelled.load(Ordering::Acquire) || Instant::now() >= self.deadline {
            return Err(ToolError::new("The call was stopped"));
        }
        Ok(())
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        let _ = self.end.send(Outcome::Cancelled);
    }

    fn stop(&self) {
        self.cancelled.store(true, Ordering::Release);
        let _ = self.end.send(Outcome::Stopped);
    }

    /// The same call for another tool: a batch's or a flow's step.
    #[must_use]
    pub fn step(&self, tool: &str, arguments: Json) -> Self {
        Self {
            session: Arc::clone(&self.session),
            tool: tool.to_owned(),
            arguments,
            started: self.started,
            deadline: self.deadline,
            sent: Arc::clone(&self.sent),
            waiting: Arc::clone(&self.waiting),
            nested: true,
            cancelled: Arc::clone(&self.cancelled),
            end: self.end.clone(),
        }
    }
}

/// The socket, served until dropped.
#[derive(Debug)]
pub struct Server {
    path: PathBuf,
    /// The bound file, so that another Lilo's socket at the same path is never deleted.
    file: (u64, u64),
    stopped: Arc<AtomicBool>,
}

impl Server {
    /// `helper` is the `lilo-mcp` whose word on the agent that started it counts.
    pub fn start(folder: &Path, helper: &Path, desk: Arc<dyn Desk>) -> io::Result<Self> {
        let path = folder.join("agent.sock");
        // A socket that still accepts belongs to a running Lilo; one left by a crash is replaced.
        if UnixStream::connect(&path).is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                "Another Lilo already serves agents on this socket",
            ));
        }
        // Bound where only this user can look, so that nobody connects before the file is theirs alone.
        let fresh = folder.join(".agent");
        let _ = fs::remove_dir_all(&fresh);
        fs::DirBuilder::new().mode(0o700).create(&fresh)?;
        let bound = fresh.join("s");
        let listener = UnixListener::bind(&bound)?;
        fs::set_permissions(&bound, fs::Permissions::from_mode(0o600))?;
        let file = fs::metadata(&bound)?;
        fs::rename(&bound, &path)?;
        fs::remove_dir(&fresh)?;
        let stopped = Arc::new(AtomicBool::new(false));
        let ends = Arc::clone(&stopped);
        let helper: Arc<Path> = Arc::from(helper);
        thread::Builder::new()
            .name("agents".to_owned())
            .spawn(move || {
                for stream in listener.incoming() {
                    if ends.load(Ordering::Acquire) {
                        return;
                    }
                    if let Ok(stream) = stream {
                        let desk = Arc::clone(&desk);
                        let helper = Arc::clone(&helper);
                        let serve = move || serve(stream, &helper, &desk);
                        let _ = thread::Builder::new().name("agent".to_owned()).spawn(serve);
                    }
                }
            })?;
        Ok(Self {
            path,
            file: (file.dev(), file.ino()),
            stopped,
        })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        let _ = UnixStream::connect(&self.path);
        if fs::metadata(&self.path).is_ok_and(|file| (file.dev(), file.ino()) == self.file) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// A handshake that waits for `lilo-mcp` to prove it sent it.
struct Held {
    message: Json,
    nonce: String,
    peer: Peer,
}

/// The message to handle now. A handshake in which `lilo-mcp` names its agent is held until the same process, running
/// the same program, answered a challenge: the kernel looks a peer up by its number, whatever that runs by then.
fn proven(
    session: &Session,
    helper: &Path,
    held: &mut Option<Held>,
    message: Json,
) -> Option<Json> {
    let peer = || Shell::peer(&lock(&session.out)).ok();
    match string(&message, "method") {
        Some("initialize") if named_agent(&message).is_some() => {
            let relays = |peer: &Peer| {
                let real = |path: &Path| fs::canonicalize(path).ok();
                real(helper).is_some_and(|helper| real(&peer.executable) == Some(helper))
            };
            let Some(peer) = peer().filter(relays) else {
                return Some(message);
            };
            let nonce = secret();
            session.send(&object! {
                "jsonrpc" => "2.0", "method" => "lilo/challenge", "params" => object! { "nonce" => &nonce },
            });
            *held = Some(Held {
                message,
                nonce,
                peer,
            });
            None
        }
        Some("lilo/answer") => {
            let held = held.take()?;
            let nonce = message.get("params").and_then(|p| string(p, "nonce"));
            if nonce == Some(&held.nonce) && peer().as_ref() == Some(&held.peer) {
                let agent = named_agent(&held.message);
                let text = |key| {
                    agent
                        .and_then(|agent| string(agent, key))
                        .unwrap_or_default()
                };
                let mut info = session.info();
                text("identity").clone_into(&mut info.identity);
                text("executable").clone_into(&mut info.executable);
            }
            Some(held.message)
        }
        _ => Some(message),
    }
}

fn named_agent(message: &Json) -> Option<&Json> {
    message.get("params")?.get("_meta")?.get("lilo/agent")
}

fn serve(stream: UnixStream, helper: &Path, desk: &Arc<dyn Desk>) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let Ok(out) = stream.try_clone() else { return };
    // A client that stops reading must not hold the calls that answer it.
    let _ = out.set_write_timeout(Some(Duration::from_secs(5)));
    let session = Arc::new(Session {
        id: NEXT.fetch_add(1, Ordering::Relaxed),
        info: Mutex::new(Info {
            client: "Agent".to_owned(),
            ..Info::default()
        }),
        token: secret(),
        out: Mutex::new(out),
        closed: AtomicBool::new(false),
        calls: Mutex::default(),
    });
    let mut stream = BufReader::new(stream);
    let mut line = Vec::new();
    let mut held = None;
    loop {
        line.clear();
        let read = (&mut stream).take(MAX_MESSAGE).read_until(b'\n', &mut line);
        if !matches!(read, Ok(1..)) || line.last() != Some(&b'\n') || session.closed() {
            break;
        }
        if line.trim_ascii().is_empty() {
            continue;
        }
        let message = value::read(&line).filter(|message| message.as_object().is_some());
        let reply = match message {
            None => Some(error(Json::Null, -32700, "Parse error")),
            Some(message) => proven(&session, helper, &mut held, message)
                .and_then(|message| handle(&session, desk, &message)),
        };
        if let Some(reply) = reply {
            session.send(&reply);
        }
    }
    session.closed.store(true, Ordering::Release);
    for call in session.calls() {
        call.cancel();
    }
    desk.left(&session);
}

/// 128 bits no other program can guess.
pub fn secret() -> String {
    let bits = Secrets::random().expect("the system gives random bytes");
    format!("{:032x}", u128::from_ne_bytes(bits))
}

fn result(id: &Json, result: Json) -> Json {
    object! { "jsonrpc" => "2.0", "id" => id.clone(), "result" => result }
}

fn error(id: Json, code: i32, message: &str) -> Json {
    let error = object! { "code" => code, "message" => message };
    object! { "jsonrpc" => "2.0", "id" => id, "error" => error }
}

fn handle(session: &Arc<Session>, desk: &Arc<dyn Desk>, message: &Json) -> Option<Json> {
    let Some(method) = string(message, "method") else {
        // The one request Lilo makes is for the project folders.
        if string(message, "id") == Some("lilo-roots") {
            name_project(session, desk, message.get("result")?);
        }
        return None;
    };
    let none = object! {};
    let params = message.get("params").unwrap_or(&none);
    let Some(id) = message.get("id") else {
        if method == "notifications/initialized" && session.info().roots {
            session.send(
                &object! { "jsonrpc" => "2.0", "id" => "lilo-roots", "method" => "roots/list" },
            );
        }
        if method == "notifications/cancelled" {
            let id = value::text(params.get("requestId")?);
            for (_, call) in lock(&session.calls)
                .iter()
                .filter(|(known, _)| *known == id)
            {
                call.cancel();
            }
        }
        return None;
    };
    if method.starts_with("tools/") {
        let standing = session.info().standing;
        if standing == Standing::New {
            return Some(error(id.clone(), -32002, "Call initialize first"));
        }
        if method == "tools/call" && standing != Standing::Allowed {
            return Some(result(id, refusal(session, desk, standing)));
        }
    }
    match method {
        "initialize" => Some(result(id, initialize(session, desk, params))),
        "ping" => Some(result(id, object! {})),
        "tools/list" => Some(result(
            id,
            object! { "tools" => tools::definitions().clone() },
        )),
        "tools/call" => {
            call(session, desk, id.clone(), params);
            None
        }
        _ => Some(error(
            id.clone(),
            -32601,
            &format!("Method not found: {method}"),
        )),
    }
}

fn initialize(session: &Arc<Session>, desk: &Arc<dyn Desk>, params: &Json) -> Json {
    {
        let mut info = session.info();
        let name = params.get("clientInfo").and_then(|c| string(c, "name"));
        if let Some(name) = name.filter(|name| !name.is_empty()) {
            name.clone_into(&mut info.client);
        }
        let capabilities = params.get("capabilities");
        info.roots = capabilities.and_then(|c| c.get("roots")).is_some();
    }
    let meta = params.get("_meta");
    let greeting = Greeting {
        conversation: meta.and_then(|meta| string(meta, "lilo/conversation")),
        resumes: meta.and_then(|meta| string(meta, "lilo/session")),
    };
    if desk.admit(session, &greeting) {
        session.info().standing = Standing::Allowed;
        desk.welcome(session);
    } else {
        // Asked once the handshake replied: its calls tell of the wait, so the client never times out.
        ask(session, desk);
    }
    let asked = string(params, "protocolVersion").unwrap_or_default();
    let version = VERSIONS.iter().find(|version| **version == asked);
    object! {
        "protocolVersion" => *version.unwrap_or(&VERSIONS[2]),
        "capabilities" => object! { "tools" => object! {} },
        "serverInfo" => object! { "name" => "lilo", "version" => env!("CARGO_PKG_VERSION") },
        "_meta" => object! { "lilo/session" => &session.token },
    }
}

fn ask(session: &Arc<Session>, desk: &Arc<dyn Desk>) {
    session.info().standing = Standing::Asked;
    let (session, desk) = (Arc::clone(session), Arc::clone(desk));
    let _ = thread::Builder::new().spawn(move || {
        let answer = desk.ask(&session);
        // Only a Deny refuses the session; left unanswered, its next call asks again.
        session.info().standing = match answer {
            Some(true) => Standing::Allowed,
            Some(false) => Standing::Refused,
            None => Standing::Unanswered,
        };
        if answer == Some(true) && !session.closed() {
            desk.welcome(&session);
        }
    });
}

/// What a call reads until the user lets the agent in. The connection stays open: it would only ask again.
fn refusal(session: &Arc<Session>, desk: &Arc<dyn Desk>, standing: Standing) -> Json {
    if standing == Standing::Unanswered {
        ask(session, desk);
    }
    let client = session.info().client.clone();
    let text = if standing == Standing::Refused {
        format!(
            "[needs_user] The user did not allow {client} to control Lilo: ask them to allow it, then reconnect the lilo MCP server"
        )
    } else {
        format!(
            "[needs_user] Lilo is waiting for the user to allow {client}: ask them to answer the prompt under Lilo's address bar, then call the tool again"
        )
    };
    object! {
        "content" => vec![Content::Text(text).json()],
        "isError" => true,
        "_meta" => object! { "lilo/errorCode" => "needs_user" },
    }
}

/// The agent's first project folder names its tabs' folder.
fn name_project(session: &Arc<Session>, desk: &Arc<dyn Desk>, reply: &Json) {
    let roots = reply.get("roots").and_then(Value::as_array);
    let Some(root) = roots.and_then(<[_]>::first) else {
        return;
    };
    let folder = |uri: &str| {
        uri.trim_end_matches('/')
            .rsplit('/')
            .next()
            .map(str::to_owned)
    };
    let name = string(root, "name").map(str::to_owned);
    let name = name.or_else(|| string(root, "uri").and_then(folder));
    let Some(name) = name.filter(|name| !name.is_empty()) else {
        return;
    };
    session.info().project = Some(name);
    desk.changed(session);
}

fn call(session: &Arc<Session>, desk: &Arc<dyn Desk>, id: Json, params: &Json) {
    let tool = string(params, "name").unwrap_or_default().to_owned();
    let arguments = params.get("arguments").cloned();
    let arguments = arguments.unwrap_or_else(|| object! {});
    let progress = params
        .get("_meta")
        .and_then(|meta| meta.get("progressToken"));
    let progress = progress.cloned();
    // The profile tools bound their own waits; a script may ask for its own.
    let takes_timeout = matches!(tool.as_str(), "javascript_tool" | "run");
    let asked = arguments.get("timeout").and_then(Value::as_f64);
    let limit = match asked.filter(|_| takes_timeout) {
        Some(seconds) => Duration::from_secs_f64(seconds.clamp(1., 600.)),
        None if tool.ends_with("_profile") => LONGEST,
        None => DEADLINE,
    };
    let started = Instant::now();
    let (end, ended) = mpsc::channel();
    let call = Arc::new(Call {
        session: Arc::clone(session),
        tool,
        arguments,
        started,
        deadline: started + limit,
        sent: Arc::default(),
        waiting: Arc::default(),
        nested: false,
        cancelled: Arc::default(),
        end,
    });
    let overlaps = overlaps(&call);
    lock(&session.calls).push((value::text(&id), Arc::clone(&call)));
    desk.changed(session);
    let desk = Arc::clone(desk);
    let supervise = move || {
        let at = SystemTime::now();
        let host = desk.host(&call);
        let (work, worker) = (Arc::clone(&call), Arc::clone(&desk));
        let work = move || {
            let answer = worker.call(&work);
            // A call may outlive its reply: its tab stays busy until it really ends.
            lock(&work.session.calls).retain(|(_, known)| !Arc::ptr_eq(known, &work));
            worker.changed(&work.session);
            let _ = work.end.send(Outcome::Done(answer));
        };
        let _ = thread::Builder::new()
            .name("agent tool".to_owned())
            .spawn(work);
        let outcome = supervise(&call, &ended, progress.as_ref(), limit);
        let sent = call.sent.load(Ordering::Acquire);
        let answer = match outcome {
            Outcome::Done(answer) => answer,
            Outcome::Cancelled => return,
            Outcome::Stopped => {
                let stopped = "The user stopped the agent";
                call.session.send(&error(id, -32800, stopped));
                return;
            }
        };
        if let Some(log) = desk.log().filter(|_| tools::known(&call.tool)) {
            let conversation = call.session.info().conversation.clone();
            let name = conversation.map_or_else(
                || log::client_file(&call.session.info().client),
                |tab| log::conversation_file(&tab),
            );
            let noted = log::Call {
                tool: &call.tool,
                arguments: &call.arguments,
                host: host.as_deref(),
                ok: answer.is_ok(),
                code: answer.as_ref().err().and_then(|error| error.code),
                possible_commit: sent,
                started: at,
            };
            log.record(&name, &noted);
        }
        call.session
            .send(&result(&id, reply(answer, overlaps, sent)));
    };
    let _ = thread::Builder::new()
        .name("agent call".to_owned())
        .spawn(supervise);
}

/// The calls still running on the same tab, which this one runs beside.
fn overlaps(call: &Call) -> Vec<String> {
    let Some(tab) = call.tab() else {
        return Vec::new();
    };
    let running = call.session.calls().into_iter();
    let running = running.filter(|known| known.tab() == Some(tab));
    let warn = |known: Arc<Call>| {
        let since = (call.started - known.started).as_secs();
        format!(
            "Warning: {}, called {since} s ago on this tab, was still running when this call began: both ran at the same time on the page.",
            known.tool
        )
    };
    running.map(warn).collect()
}

/// Waits for the call's end, telling a client that asked for progress that it still runs: many give up on a quiet
/// request.
fn supervise(
    call: &Call,
    ended: &mpsc::Receiver<Outcome>,
    progress: Option<&Json>,
    limit: Duration,
) -> Outcome {
    let mut beats = 0;
    loop {
        let left = call.deadline.saturating_duration_since(Instant::now());
        let wait = progress.map_or(left, |_| left.min(PROGRESS));
        match ended.recv_timeout(wait) {
            Ok(outcome) => return outcome,
            Err(RecvTimeoutError::Disconnected) => return Outcome::Cancelled,
            Err(RecvTimeoutError::Timeout) if wait < left => {}
            Err(RecvTimeoutError::Timeout) => {
                call.cancelled.store(true, Ordering::Release);
                let longer = if matches!(call.tool.as_str(), "javascript_tool" | "run") {
                    " (pass timeout for a longer limit)"
                } else {
                    ""
                };
                return Outcome::Done(Err(ToolError::new(format!(
                    "{} did not finish within {} s and was stopped: the page may be busy or unresponsive{longer}",
                    call.tool,
                    limit.as_secs()
                ))));
            }
        }
        beats += 1;
        let elapsed = call.started.elapsed().as_secs();
        let message = if call.waiting.load(Ordering::Acquire) {
            format!(
                "{} waiting for the user's approval in Lilo ({elapsed} s)",
                call.tool
            )
        } else {
            format!("{} still running after {elapsed} s", call.tool)
        };
        let params = object! {
            "progressToken" => progress.cloned().unwrap_or(Json::Null),
            "progress" => beats,
            "message" => message,
        };
        call.session.send(&object! {
            "jsonrpc" => "2.0", "method" => "notifications/progress", "params" => params,
        });
    }
}

fn reply(answer: Answer, overlaps: Vec<String>, sent: bool) -> Json {
    let mut content: Vec<Json> = Vec::new();
    let error = match answer {
        Ok(answer) => {
            let overlaps = overlaps.into_iter().map(Content::Text);
            content.extend(overlaps.chain(answer).map(Content::json));
            return object! { "content" => content };
        }
        Err(error) => error,
    };
    let mut lines = overlaps;
    let code = error.code.map(|code| format!("[{code}] "));
    lines.push(code.unwrap_or_default() + &error.message);
    let mut meta = Vec::new();
    if let Some(code) = error.code {
        meta.push(("lilo/errorCode".into(), code.json()));
    }
    if let Some(consent) = error.consent {
        meta.push(("lilo/consent".into(), consent.json()));
    }
    if sent {
        lines.push("It may have reached the site already: read the page or the data back before trying again, or it may happen twice.".to_owned());
        meta.push(("lilo/possibleCommit".into(), true.json()));
    }
    content.push(Content::Text(lines.join("\n")).json());
    let mut reply = object! { "content" => content, "isError" => true };
    if !meta.is_empty() {
        value::set(&mut reply, "_meta", Json::Object(meta));
    }
    reply
}

#[cfg(test)]
impl Session {
    pub fn for_test() -> Arc<Self> {
        Arc::new(Self {
            id: 1,
            info: Mutex::default(),
            token: String::new(),
            out: Mutex::new(UnixStream::pair().unwrap().0),
            closed: AtomicBool::new(false),
            calls: Mutex::default(),
        })
    }
}

#[cfg(test)]
impl Call {
    pub fn for_test(session: &Arc<Session>, tool: &str, arguments: Json) -> Self {
        let started = Instant::now();
        Self {
            session: Arc::clone(session),
            tool: tool.to_owned(),
            arguments,
            started,
            deadline: started + Duration::from_secs(10),
            sent: Arc::default(),
            waiting: Arc::default(),
            nested: false,
            cancelled: Arc::default(),
            end: mpsc::channel().0,
        }
    }
}

#[cfg(test)]
mod tests;
