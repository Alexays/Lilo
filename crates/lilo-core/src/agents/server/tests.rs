use super::*;
use crate::agents::scratch::Scratch;
use std::sync::Condvar;

/// An app that lets in who the test says, and whose one tool waits for `release`.
#[derive(Default)]
struct Fake {
    known: Mutex<Vec<String>>,
    answer: Mutex<Option<bool>>,
    asked: Condvar,
    left: Mutex<Vec<u64>>,
    /// The program behind each handshake.
    identities: Mutex<Vec<String>>,
    log: Option<Log>,
}

impl Desk for Fake {
    fn admit(&self, session: &Arc<Session>, greeting: &Greeting<'_>) -> bool {
        lock(&self.identities).push(session.info().identity.clone());
        let known = lock(&self.known);
        let known = |given: &str| known.iter().any(|known| known == given);
        known(&session.info().client) || greeting.resumes.is_some_and(known)
    }
    fn ask(&self, _: &Arc<Session>) -> Option<bool> {
        let wait = Duration::from_secs(5);
        let waited = self
            .asked
            .wait_timeout_while(lock(&self.answer), wait, |answer| answer.is_none());
        waited.map(|(answer, _)| *answer).unwrap()
    }
    fn welcome(&self, session: &Arc<Session>) {
        lock(&self.known).push(session.token.clone());
    }
    fn call(&self, call: &Call) -> Answer {
        match call.tool.as_str() {
            "navigate" => {
                while call.check().is_ok() {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(ToolError::new("late"))
            }
            "computer" => {
                call.sent.store(true, Ordering::Release);
                Err(ToolError::coded("no answer", "needs_user"))
            }
            _ => Content::text(format!("did {}", call.tool)),
        }
    }
    fn approve(&self, _: &Call, _: &Action) -> Result<bool, ToolError> {
        Ok(false)
    }
    fn hosts(&self, _: &Call) -> Vec<String> {
        Vec::new()
    }
    fn blank(&self) -> Result<Arc<Page>, ToolError> {
        Err(ToolError::new("no page"))
    }
    fn host(&self, _: &Call) -> Option<String> {
        Some("example.com".to_owned())
    }
    fn log(&self) -> Option<&Log> {
        self.log.as_ref()
    }
    fn changed(&self, _: &Arc<Session>) {}
    fn left(&self, session: &Arc<Session>) {
        lock(&self.left).push(session.id);
    }
}

struct Client(BufReader<UnixStream>);

impl Client {
    fn new(folder: &Scratch) -> Self {
        let stream = UnixStream::connect(folder.0.join("agent.sock")).unwrap();
        let wait = Some(Duration::from_secs(10));
        stream.set_read_timeout(wait).unwrap();
        Self(BufReader::new(stream))
    }
    fn send(&mut self, line: &str) {
        let line = format!("{line}\n");
        self.0.get_mut().write_all(line.as_bytes()).unwrap();
    }
    fn read(&mut self) -> Json {
        let mut line = String::new();
        self.0.read_line(&mut line).unwrap();
        value::read(line.as_bytes()).unwrap_or(Json::Null)
    }
    fn ask(&mut self, line: &str) -> Json {
        self.send(line);
        self.read()
    }
    fn greet(&mut self, name: &str, meta: &str) -> Json {
        self.ask(&format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"2025-03-26","clientInfo":{{"name":"{name}"}},"_meta":{meta}}}}}"#
        ))
    }
    fn call(&mut self, id: u32, tool: &str) -> Json {
        self.ask(&call_line(id, tool))
    }
}

fn call_line(id: u32, tool: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"{tool}","arguments":{{"tabId":3}}}}}}"#
    )
}

fn said(reply: &Json) -> &str {
    let content = reply.get("result").and_then(|r| r.get("content"));
    let first = content.and_then(Value::as_array).and_then(<[_]>::first);
    first.and_then(|first| string(first, "text")).unwrap()
}

fn code(reply: &Json) -> Option<i64> {
    reply.get("error")?.get("code")?.as_i64()
}

fn started(folder: &Scratch, fake: Fake) -> (Arc<Fake>, Server) {
    let fake = Arc::new(fake);
    let desk: Arc<Fake> = Arc::clone(&fake);
    let own = std::env::current_exe().unwrap();
    let server = Server::start(&folder.0, &own, desk).unwrap();
    (fake, server)
}

#[test]
fn the_socket_is_the_users_alone_and_goes_with_its_server() {
    let folder = Scratch::new();
    let path = folder.0.join("agent.sock");
    // What a crash leaves refuses connections, and is replaced.
    drop(UnixListener::bind(&path).unwrap());
    let (fake, server) = started(&folder, Fake::default());
    assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
    assert!(
        Server::start(&folder.0, Path::new(""), fake).is_err(),
        "one Lilo per folder"
    );
    drop(server);
    assert!(!path.exists());
}

#[test]
fn an_agent_waits_for_the_user_then_works_and_comes_back() {
    let folder = Scratch::new();
    let (fake, _server) = started(&folder, Fake::default());
    let mut client = Client::new(&folder);
    let early = client.call(9, "tabs_context_mcp");
    assert_eq!(code(&early), Some(-32002));
    let hello = client.greet("goose", "{}");
    let hello = hello.get("result").unwrap();
    assert_eq!(string(hello, "protocolVersion"), Some("2025-03-26"));
    let server = hello.get("serverInfo").unwrap();
    assert_eq!(string(server, "name"), Some("lilo"));
    let waits = client.call(2, "tabs_context_mcp");
    assert!(said(&waits).starts_with("[needs_user] Lilo is waiting for the user to allow goose"));
    *lock(&fake.answer) = Some(true);
    fake.asked.notify_all();
    let did = (3..200).find_map(|id| {
        thread::sleep(Duration::from_millis(10));
        let reply = client.call(id, "tabs_context_mcp");
        said(&reply).starts_with("did").then_some(reply)
    });
    assert_eq!(said(&did.unwrap()), "did tabs_context_mcp");
    let token = string(hello.get("_meta").unwrap(), "lilo/session").unwrap();
    *lock(&fake.answer) = Some(false);
    let mut back = Client::new(&folder);
    back.greet("goose", &format!(r#"{{"lilo/session":"{token}"}}"#));
    assert_eq!(
        said(&back.call(2, "tabs_context_mcp")),
        "did tabs_context_mcp"
    );
    let mut other = Client::new(&folder);
    other.greet("goose", r#"{"lilo/session":"0000"}"#);
    thread::sleep(Duration::from_millis(50));
    let refused = other.call(2, "tabs_context_mcp");
    assert!(said(&refused).contains("did not allow goose"));
}

#[test]
fn a_call_ends_with_its_reply_its_stop_or_its_client() {
    let folder = Scratch::new();
    let fake = Fake {
        known: Mutex::new(vec!["goose".to_owned()]),
        log: Some(Log::new(folder.0.join("Actions"))),
        ..Fake::default()
    };
    let (fake, _server) = started(&folder, fake);
    let mut client = Client::new(&folder);
    client.greet("goose", "{}");
    let failed = client.call(2, "computer");
    let result = failed.get("result").unwrap();
    assert!(said(&failed).starts_with("[needs_user] no answer\nIt may have reached the site"));
    assert_eq!(
        value::text(result.get("_meta").unwrap()),
        r#"{"lilo/errorCode":"needs_user","lilo/possibleCommit":true}"#
    );
    client.send(&call_line(3, "navigate"));
    client.send(r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":3}}"#);
    client.send(&call_line(4, "navigate"));
    client.send(&call_line(5, "find"));
    let beside = client.read();
    assert_eq!(
        beside.get("id").and_then(Value::as_i64),
        Some(5),
        "the cancelled call says nothing"
    );
    assert!(said(&beside).starts_with("Warning: navigate, called 0 s ago"));
    client.send("not json");
    assert_eq!(code(&client.read()), Some(-32700));
    assert_eq!(
        code(&client.ask(r#"{"id":6,"method":"resources/list"}"#)),
        Some(-32601)
    );
    drop(client);
    let gone = (0..500).any(|_| {
        thread::sleep(Duration::from_millis(5));
        !lock(&fake.left).is_empty()
    });
    assert!(gone);
    let log = folder.read("Actions/client-goose.jsonl");
    assert!(log.contains(r#""code":"needs_user""#) && log.contains(r#""possibleCommit":true"#));
    assert!(log.contains(r#""host":"example.com""#));
}

#[test]
fn only_the_proven_helper_names_its_agent() {
    let folder = Scratch::new();
    let named = r#"{"lilo/agent":{"identity":"team T","executable":"~/agent"}}"#;
    let answer = |challenge: &Json, given: Option<&str>| {
        assert_eq!(string(challenge, "method"), Some("lilo/challenge"));
        let nonce = string(challenge.get("params").unwrap(), "nonce").unwrap();
        let nonce = given.unwrap_or(nonce);
        format!(r#"{{"method":"lilo/answer","params":{{"nonce":"{nonce}"}}}}"#)
    };
    let (fake, server) = started(&folder, Fake::default());
    for given in [None, Some("0000")] {
        let mut client = Client::new(&folder);
        let challenge = client.greet("goose", named);
        let hello = client.ask(&answer(&challenge, given));
        assert!(hello.get("result").is_some());
    }
    Client::new(&folder).greet("goose", "{}");
    assert_eq!(*lock(&fake.identities), ["team T", "", ""]);
    drop(server);

    let fake = Arc::new(Fake::default());
    let desk: Arc<Fake> = Arc::clone(&fake);
    let _server = Server::start(&folder.0, Path::new("/bin/sh"), desk).unwrap();
    let hello = Client::new(&folder).greet("goose", named);
    assert!(
        hello.get("result").is_some(),
        "another program is not asked"
    );
    assert_eq!(*lock(&fake.identities), [""]);
}
