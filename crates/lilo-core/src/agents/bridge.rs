//! What an agent launches as its MCP server: it hands standard input and output to Lilo's socket, comes back to it when
//! Lilo restarts, and answers alone with the reason when Lilo cannot take the agent.
use super::value::{self, Json, ToJson, string};
use crate::object;
use std::{
    collections::HashMap,
    io::{self, BufRead as _, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc},
    thread,
    time::{Duration, Instant},
};
use stitch_sdk::{
    json::Value,
    window::{Peer, Shell},
};

/// Longer than Lilo's own deadline for a tool, so that only a frozen Lilo hits it.
const ANSWER: Duration = Duration::from_secs(90);
const BACK: Duration = Duration::from_secs(30);
const RETRY: Duration = Duration::from_millis(500);

#[derive(Default)]
struct State {
    lilo: Option<UnixStream>,
    /// The agent's requests Lilo has not answered, and when each counts as lost.
    pending: HashMap<String, (Json, Instant)>,
    /// The agent's handshake until Lilo answers it.
    greeting: Option<Json>,
    /// The handshake Lilo accepted, sent again at each reconnection.
    accepted: Option<Json>,
    /// Why Lilo cannot take the agent.
    unavailable: Option<String>,
}

impl State {
    fn send(&self, message: &Json) -> bool {
        let sent = self
            .lilo
            .as_ref()
            .map(|mut lilo| lilo.write_all(&line(message)));
        matches!(sent, Some(Ok(())))
    }
}

struct Bridge {
    socket: PathBuf,
    conversation: Option<String>,
    /// The program at the other end of standard input, when that is a socket: only then does the kernel name it.
    program: Option<(UnixStream, Peer)>,
    state: Mutex<State>,
    /// A request came: the earliest deadline may have changed.
    came: Condvar,
    out: Mutex<Box<dyn Write + Send>>,
    end: mpsc::Sender<()>,
}

fn line(message: &Json) -> Vec<u8> {
    let mut line = Vec::new();
    value::write(&mut line, message);
    line.push(b'\n');
    line
}

fn result(id: Json, result: Json) -> Json {
    object! { "jsonrpc" => "2.0", "id" => id, "result" => result }
}

fn failure(id: Json, message: &str, needs_user: bool) -> Json {
    let mut error = object! { "code" => -32000, "message" => message };
    if needs_user {
        value::set(&mut error, "data", object! { "code" => "needs_user" });
    }
    object! { "jsonrpc" => "2.0", "id" => id, "error" => error }
}

/// The id of a request, or of a reply when it has no method.
fn id_of(message: &Json) -> Option<&Json> {
    message.get("id").filter(|id| !matches!(id, Value::Null))
}

/// Puts `item` in the `_meta` of a handshake.
fn note(greeting: &mut Json, key: &'static str, item: impl ToJson) {
    let mut params = greeting
        .get("params")
        .cloned()
        .unwrap_or_else(|| object! {});
    let mut meta = params.get("_meta").cloned().unwrap_or_else(|| object! {});
    value::set(&mut meta, key, item.json());
    value::set(&mut params, "_meta", meta);
    value::set(greeting, "params", params);
}

/// What an approval binds to: the team that signed the program, whose updates keep it, else where the program is.
fn identity(program: &Peer) -> String {
    let team = program.team.as_ref();
    team.map_or_else(
        || program.executable.to_string_lossy().into_owned(),
        |team| format!("team {team}"),
    )
}

impl Bridge {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn connect(&self) -> io::Result<UnixStream> {
        let lilo = UnixStream::connect(&self.socket)?;
        // A frozen Lilo that stops reading must not hold the agent.
        lilo.set_write_timeout(Some(Duration::from_secs(5)))?;
        Ok(lilo)
    }

    /// One whole line for the agent; nothing is left to do once it stopped reading.
    fn tell(&self, line: &[u8]) {
        let mut out = self.out.lock().unwrap_or_else(PoisonError::into_inner);
        if out.write_all(line).and_then(|()| out.flush()).is_err() {
            let _ = self.end.send(());
        }
    }

    /// Answers in Lilo's stead: the handshake succeeds and every call fails with the reason, so that the agent reads
    /// why instead of finding a server that does not start.
    fn answer_alone(&self, message: &Json, reason: &str) {
        let (Some(method), Some(id)) = (string(message, "method"), id_of(message)) else {
            return;
        };
        let id = id.clone();
        let answer = match method {
            "initialize" => {
                let asked = message
                    .get("params")
                    .and_then(|p| string(p, "protocolVersion"));
                result(
                    id,
                    object! {
                        "protocolVersion" => asked.unwrap_or("2025-06-18"),
                        "capabilities" => object! { "tools" => object! {} },
                        "serverInfo" => object! { "name" => "lilo", "version" => "0" },
                        "instructions" => format!("Lilo is unavailable: {reason}"),
                    },
                )
            }
            "ping" => result(id, object! {}),
            "tools/list" => result(id, object! { "tools" => Vec::<Json>::new() }),
            "tools/call" => {
                let said = object! { "type" => "text", "text" => format!("[needs_user] {reason}") };
                result(
                    id,
                    object! {
                        "content" => vec![said], "isError" => true,
                        "_meta" => object! { "lilo/errorCode" => "needs_user" },
                    },
                )
            }
            _ => failure(id, reason, true),
        };
        self.tell(&line(&answer));
    }

    /// Takes the agent's lines to Lilo until the agent leaves.
    fn listen(&self, agent: impl Read) {
        for text in BufReader::new(agent).split(b'\n') {
            let Ok(text) = text else { break };
            let Some(mut message) = value::read(&text) else {
                continue;
            };
            let method = string(&message, "method").map(str::to_owned);
            let greets = method.as_deref() == Some("initialize");
            if greets && let Some(conversation) = &self.conversation {
                note(&mut message, "lilo/conversation", conversation);
            }
            if greets && let Some((_, program)) = &self.program {
                let agent = object! {
                    "identity" => identity(program), "executable" => shown(&program.executable),
                };
                note(&mut message, "lilo/agent", agent);
            }
            let mut state = self.state();
            if let Some(reason) = state.unavailable.clone() {
                drop(state);
                self.answer_alone(&message, &reason);
                continue;
            }
            // A line with an id and no method answers one of Lilo's own requests.
            if let Some(id) = id_of(&message).filter(|_| method.is_some()) {
                let due = Instant::now() + limit(&message);
                state.pending.insert(value::text(id), (id.clone(), due));
                self.came.notify_one();
                if greets {
                    state.greeting = Some(message.clone());
                }
            }
            state.send(&message);
        }
        // What is in flight has a moment to come back, never a frozen Lilo.
        let last = Instant::now() + Duration::from_secs(1);
        while Instant::now() < last && !self.state().pending.is_empty() {
            thread::sleep(Duration::from_millis(50));
        }
        let _ = self.end.send(());
    }

    /// Answers for a Lilo that no longer does.
    fn watch(&self) {
        let mut state = self.state();
        loop {
            let now = Instant::now();
            let late = state.pending.extract_if(|_, (_, due)| *due <= now);
            let late: Vec<_> = late.map(|(_, (id, _))| id).collect();
            if !late.is_empty() {
                drop(state);
                for id in late {
                    self.tell(&line(&failure(
                        id,
                        "Lilo is not responding: quit and reopen Lilo.",
                        true,
                    )));
                }
                state = self.state();
                continue;
            }
            let next = state.pending.values().map(|(_, due)| *due).min();
            state = match next {
                Some(due) => {
                    let wait = due.saturating_duration_since(now);
                    let woken = self.came.wait_timeout(state, wait);
                    woken.unwrap_or_else(PoisonError::into_inner).0
                }
                None => self
                    .came
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner),
            };
        }
    }

    /// Takes Lilo's lines to the agent.
    fn relay(&self, lilo: UnixStream) {
        let mut lilo = BufReader::new(lilo);
        loop {
            let mut text = Vec::new();
            if !matches!(lilo.read_until(b'\n', &mut text), Ok(1..)) {
                let Some(back) = self.reconnect() else {
                    let _ = self.end.send(());
                    return;
                };
                lilo = back;
                continue;
            }
            let message = value::read(&text);
            if let Some(answer) = message.as_ref().and_then(|message| self.prove(message)) {
                self.state().send(&answer);
                continue;
            }
            let reply = message.filter(|message| string(message, "method").is_none());
            if let Some((reply, id)) = reply
                .as_ref()
                .and_then(|reply| Some((reply, id_of(reply)?)))
            {
                let mut state = self.state();
                // One already answered with a timeout goes nowhere.
                if state.pending.remove(&value::text(id)).is_none() {
                    continue;
                }
                let greeting = state
                    .greeting
                    .take_if(|greeting| id_of(greeting) == Some(id));
                if let Some(mut greeting) = greeting {
                    if let Some(error) = reply.get("error") {
                        // An error reads as a broken server: its reason goes in every answer instead.
                        let reason = string(error, "message")
                            .unwrap_or("Lilo refused the agent.")
                            .to_owned();
                        state.unavailable = Some(reason.clone());
                        state.lilo = None;
                        drop(state);
                        self.answer_alone(&greeting, &reason);
                        return;
                    }
                    keep_token(&mut greeting, reply);
                    state.accepted = Some(greeting);
                }
            }
            self.tell(&text);
        }
    }

    /// Greets Lilo again once it is back; none when it stays away, or never took the agent: that would only ask the
    /// user again.
    fn reconnect(&self) -> Option<BufReader<UnixStream>> {
        let mut state = self.state();
        let lost: Vec<_> = state.pending.drain().map(|(_, (id, _))| id).collect();
        state.lilo = None;
        let mut accepted = state.accepted.clone();
        drop(state);
        for id in lost {
            self.tell(&line(&failure(
                id,
                "Lilo quit or restarted: try again.",
                false,
            )));
        }
        let last = Instant::now() + BACK;
        while accepted.is_some() && Instant::now() < last {
            thread::sleep(RETRY);
            let Ok(lilo) = self.connect() else { continue };
            if let Some(lilo) = self.greet(lilo, accepted.as_mut()?) {
                return Some(lilo);
            }
        }
        None
    }

    /// The answer to Lilo's challenge: its own words, unless the agent's end of standard input is another program's by
    /// now.
    fn prove(&self, message: &Json) -> Option<Json> {
        if string(message, "method") != Some("lilo/challenge") {
            return None;
        }
        let (agent, program) = self.program.as_ref()?;
        let same = Shell::peer(agent).is_ok_and(|now| now == *program);
        let nonce = message
            .get("params")
            .and_then(|params| string(params, "nonce"));
        let nonce = nonce.filter(|_| same);
        let params = object! { "nonce" => nonce };
        Some(object! { "jsonrpc" => "2.0", "method" => "lilo/answer", "params" => params })
    }

    /// The agent already has the answer to its handshake: this one is kept from it.
    fn greet(&self, lilo: UnixStream, accepted: &mut Json) -> Option<BufReader<UnixStream>> {
        lilo.set_read_timeout(Some(ANSWER)).ok()?;
        (&lilo).write_all(&line(accepted)).ok()?;
        let mut reader = BufReader::new(lilo.try_clone().ok()?);
        loop {
            let mut text = Vec::new();
            if !matches!(reader.read_until(b'\n', &mut text), Ok(1..)) {
                return None;
            }
            let Some(reply) = value::read(&text) else {
                continue;
            };
            if let Some(answer) = self.prove(&reply) {
                (&lilo).write_all(&line(&answer)).ok()?;
            }
            if string(&reply, "method").is_some() || id_of(&reply) != id_of(accepted) {
                continue;
            }
            reply.get("result")?;
            keep_token(accepted, &reply);
            lilo.set_read_timeout(None).ok()?;
            (&lilo)
                .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n")
                .ok()?;
            let mut state = self.state();
            state.accepted = Some(accepted.clone());
            state.lilo = Some(lilo);
            drop(state);
            return Some(reader);
        }
    }
}

/// `path` as the user knows it.
fn shown(path: &Path) -> String {
    let home = std::env::home_dir();
    let own = home.and_then(|home| {
        path.strip_prefix(home)
            .ok()
            .map(|rest| Path::new("~").join(rest))
    });
    own.as_deref()
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}

/// The next handshake says which session it takes back.
fn keep_token(greeting: &mut Json, reply: &Json) {
    let meta = reply.get("result").and_then(|result| result.get("_meta"));
    if let Some(token) = meta.and_then(|meta| string(meta, "lilo/session")) {
        note(greeting, "lilo/session", token);
    }
}

/// A call may ask Lilo for a longer limit or wait, and a profile may wait on the user's answer.
fn limit(message: &Json) -> Duration {
    let params = message.get("params");
    let arguments = params.and_then(|params| params.get("arguments"));
    let asked = ["timeout", "wait"].iter();
    let asked = asked.filter_map(|key| arguments?.get(key)?.as_f64());
    let asked = asked.fold(0_f64, f64::max).clamp(0., 600.);
    let tool = params.and_then(|params| string(params, "name"));
    let consent = if tool.is_some_and(|tool| tool.ends_with("_profile")) {
        120
    } else {
        0
    };
    ANSWER + Duration::from_secs_f64(asked) + Duration::from_secs(consent)
}

/// Serves the agent until it leaves, or Lilo does for good. `end` is a handle on `agent` when that is a socket.
pub fn run(
    folder: &Path,
    conversation: Option<String>,
    end: Option<UnixStream>,
    agent: impl Read + Send + 'static,
    out: impl Write + Send + 'static,
) {
    let program = end.and_then(|end| Shell::peer(&end).ok().map(|program| (end, program)));
    let (end, ended) = mpsc::channel();
    let bridge = Arc::new(Bridge {
        socket: folder.join("agent.sock"),
        conversation,
        program,
        state: Mutex::default(),
        came: Condvar::new(),
        out: Mutex::new(Box::new(out)),
        end,
    });
    let lilo = bridge.connect();
    if let Ok((reader, lilo)) = lilo.and_then(|lilo| Ok((lilo.try_clone()?, lilo))) {
        bridge.state().lilo = Some(lilo);
        let (relay, watch) = (Arc::clone(&bridge), Arc::clone(&bridge));
        thread::spawn(move || relay.relay(reader));
        thread::spawn(move || watch.watch());
    } else {
        let reason = if bridge.socket.exists() {
            "Lilo is not responding: quit and reopen Lilo, then reconnect the lilo MCP server."
        } else {
            "Lilo is not accepting agents: open Lilo, turn on Settings > AI agents > Let agents use Lilo, then reconnect the lilo MCP server."
        };
        bridge.state().unavailable = Some(reason.to_owned());
    }
    thread::spawn(move || bridge.listen(agent));
    let _ = ended.recv();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::scratch::Scratch;
    use std::os::unix::net::UnixListener;

    fn read(stream: &mut BufReader<UnixStream>) -> Json {
        let mut text = Vec::new();
        stream.read_until(b'\n', &mut text).unwrap();
        value::read(&text).unwrap()
    }

    fn start(
        folder: &Scratch,
        conversation: Option<&str>,
    ) -> (BufReader<UnixStream>, thread::JoinHandle<()>) {
        let (agent, helper) = UnixStream::pair().unwrap();
        agent
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let (path, conversation) = (folder.0.clone(), conversation.map(str::to_owned));
        let out = helper.try_clone().unwrap();
        let end = helper.try_clone().ok();
        let running = thread::spawn(move || run(&path, conversation, end, helper, out));
        (BufReader::new(agent), running)
    }

    #[test]
    fn a_dropped_agent_takes_its_session_back() {
        let folder = Scratch::new();
        let lilo = UnixListener::bind(folder.0.join("agent.sock")).unwrap();
        let (mut agent, running) = start(&folder, Some("secret"));
        let greeting = br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"clientInfo":{"name":"Test"}}}"#;
        agent
            .get_mut()
            .write_all(&[greeting, &b"\n"[..]].concat())
            .unwrap();
        let mut first = BufReader::new(lilo.accept().unwrap().0);
        let meta = |message: &Json, key| {
            let meta = message.get("params").and_then(|params| params.get("_meta"));
            meta.and_then(|meta| string(meta, key)).map(str::to_owned)
        };
        let greeting = read(&mut first);
        assert_eq!(
            meta(&greeting, "lilo/conversation").as_deref(),
            Some("secret")
        );
        let agent_named = greeting.get("params").and_then(|p| p.get("_meta"));
        let agent_named = agent_named.and_then(|meta| meta.get("lilo/agent")).unwrap();
        let own = std::env::current_exe().unwrap().canonicalize().unwrap();
        assert_eq!(string(agent_named, "identity"), own.to_str());
        let nonce = |message: &Json| {
            assert_eq!(string(message, "method"), Some("lilo/answer"));
            string(message.get("params").unwrap(), "nonce").map(str::to_owned)
        };
        let challenge = |nonce: &str| {
            format!("{{\"method\":\"lilo/challenge\",\"params\":{{\"nonce\":\"{nonce}\"}}}}\n")
        };
        first
            .get_mut()
            .write_all(challenge("n1").as_bytes())
            .unwrap();
        assert_eq!(nonce(&read(&mut first)).as_deref(), Some("n1"));
        let accept = |token: &str| {
            let meta = object! { "lilo/session" => token };
            line(&result(Json::Int(1), object! { "_meta" => meta }))
        };
        first.get_mut().write_all(&accept("one")).unwrap();
        assert_eq!(id_of(&read(&mut agent)), Some(&Json::Int(1)));
        agent
            .get_mut()
            .write_all(b"{\"id\":2,\"method\":\"ping\"}\n")
            .unwrap();
        assert_eq!(string(&read(&mut first), "method"), Some("ping"));
        drop(first);
        let lost = read(&mut agent);
        assert_eq!(
            string(lost.get("error").unwrap(), "message"),
            Some("Lilo quit or restarted: try again.")
        );

        let mut second = BufReader::new(lilo.accept().unwrap().0);
        assert_eq!(
            meta(&read(&mut second), "lilo/session").as_deref(),
            Some("one")
        );
        second
            .get_mut()
            .write_all(challenge("n2").as_bytes())
            .unwrap();
        assert_eq!(nonce(&read(&mut second)).as_deref(), Some("n2"));
        second.get_mut().write_all(&accept("two")).unwrap();
        assert_eq!(
            string(&read(&mut second), "method"),
            Some("notifications/initialized")
        );
        agent
            .get_mut()
            .write_all(b"{\"id\":3,\"method\":\"ping\"}\n")
            .unwrap();
        read(&mut second);
        second
            .get_mut()
            .write_all(b"{\"id\":3,\"result\":{}}\n")
            .unwrap();
        assert_eq!(
            id_of(&read(&mut agent)),
            Some(&Json::Int(3)),
            "the second handshake's answer stays here"
        );
        agent.get_mut().shutdown(std::net::Shutdown::Write).unwrap();
        running.join().unwrap();
    }

    #[test]
    fn without_lilo_every_call_tells_why() {
        let folder = Scratch::new();
        let (mut agent, running) = start(&folder, None);
        agent
            .get_mut()
            .write_all(
                b"{\"id\":1,\"method\":\"initialize\"}\n{\"id\":2,\"method\":\"tools/call\"}\n",
            )
            .unwrap();
        assert!(read(&mut agent).get("result").is_some());
        let refused = read(&mut agent);
        let refused = refused.get("result").unwrap();
        assert_eq!(refused.get("isError"), Some(&Json::Bool(true)));
        assert!(value::text(refused).contains("[needs_user] Lilo is not accepting agents"));
        agent.get_mut().shutdown(std::net::Shutdown::Write).unwrap();
        running.join().unwrap();
    }

    #[test]
    fn a_call_that_waits_longer_gets_longer() {
        let call = |text: &str| limit(&value::read(text.as_bytes()).unwrap());
        assert_eq!(call(r#"{"params":{"name":"find"}}"#), ANSWER);
        assert_eq!(
            call(r#"{"params":{"name":"run","arguments":{"timeout":300}}}"#),
            Duration::from_secs(390)
        );
        assert_eq!(
            call(r#"{"params":{"name":"reset_profile","arguments":{"wait":9000}}}"#),
            Duration::from_secs(810)
        );
    }
}
