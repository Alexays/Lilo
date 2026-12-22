//! A JSON-RPC 2.0 connection to an agent over its standard input and output, one message a line. Its threads sleep on
//! the pipes: what the agent sends comes on the reader's, in the order it was written.
use super::catalog::Launch;
use crate::{
    agents::{
        Failure,
        page::take,
        value::{self, Json, string},
    },
    object,
};
use std::{
    collections::HashMap,
    fmt,
    io::{self, BufRead as _, BufReader, Read as _, Write as _},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};
use stitch_sdk::json::Value;

/// ACP's `auth_required`.
pub const AUTH: i64 = -32000;
/// How long an agent asked to end may take before it is killed.
const GRACE: Duration = Duration::from_secs(10);
/// The last words of an agent, which say why it stopped.
const LAST_WORDS: usize = 8192;

/// Why something asked of an agent did not happen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The agent refused, in its own words.
    Refused { code: i64, message: String },
    /// Lilo could not reach it.
    Lilo(Failure),
    /// The prompt waits for the sign-in that runs in the thread.
    SigningIn,
    /// The conversation closed meanwhile.
    Closed,
}

impl From<Failure> for Trouble {
    fn from(failure: Failure) -> Self {
        Self::Lilo(failure)
    }
}

pub type Reply = Result<Json, Trouble>;

/// What an agent sends of its own.
#[derive(Debug)]
pub enum Incoming {
    Request {
        id: Json,
        method: String,
        params: Json,
    },
    Notice {
        method: String,
        params: Json,
    },
}

type Waiting = Box<dyn FnOnce(Reply) + Send>;

#[derive(Default)]
struct State {
    next: i64,
    waiting: HashMap<i64, Waiting>,
    /// Lines to the writer's thread; none once the connection ended.
    out: Option<mpsc::Sender<Vec<u8>>>,
}

pub struct Connection {
    state: Mutex<State>,
    process: u32,
    gone: AtomicBool,
}

impl fmt::Debug for Connection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Connection").field(&self.process).finish()
    }
}

/// The agent leads a group of its own, so that what it started ends with it.
fn signal(process: u32, name: &str) {
    let _ = Command::new("/bin/kill")
        .args([name, "--", &format!("-{process}")])
        .stderr(Stdio::null())
        .status();
}

#[cfg(unix)]
fn lead(command: &mut Command) {
    use std::os::unix::process::CommandExt as _;
    command.process_group(0);
}

#[cfg(not(unix))]
const fn lead(_: &mut Command) {}

impl Connection {
    /// Starts the agent in `folder`. `heard` gets what it sends, on the reader's thread; `ended` its exit code and last
    /// words, once.
    pub fn start(
        launch: &Launch,
        folder: &Path,
        heard: impl Fn(&Arc<Self>, Incoming) + Send + 'static,
        ended: impl FnOnce(&Arc<Self>, i32, String) + Send + 'static,
    ) -> io::Result<Arc<Self>> {
        let mut command = Command::new(&launch.program);
        command
            .args(&launch.arguments)
            .envs(launch.environment.iter().map(|(key, value)| (key, value)))
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        lead(&mut command);
        let mut child = command.spawn()?;
        let missing = || io::Error::from(io::ErrorKind::BrokenPipe);
        let mut input = child.stdin.take().ok_or_else(missing)?;
        let output = child.stdout.take().ok_or_else(missing)?;
        let mut errors = child.stderr.take().ok_or_else(missing)?;
        let (out, lines) = mpsc::channel::<Vec<u8>>();
        let state = State {
            next: 1,
            out: Some(out),
            ..State::default()
        };
        let connection = Arc::new(Self {
            state: Mutex::new(state),
            process: child.id(),
            gone: AtomicBool::new(false),
        });
        thread::spawn(move || {
            for line in lines {
                if input.write_all(&line).is_err() {
                    return;
                }
            }
        });
        let reader = Arc::clone(&connection);
        thread::spawn(move || {
            let mut output = BufReader::new(output);
            let mut line = Vec::new();
            while matches!(output.read_until(b'\n', &mut line), Ok(1..)) {
                if let Some(message) = value::read(&line) {
                    reader.receive(message, &heard);
                }
                line.clear();
            }
        });
        let words = Arc::new(Mutex::new(Vec::new()));
        let (said, all_said) = mpsc::channel();
        let tail = Arc::clone(&words);
        thread::spawn(move || {
            let mut chunk = [0; 4096];
            while let Ok(read @ 1..) = errors.read(&mut chunk) {
                let mut tail = tail.lock().unwrap_or_else(PoisonError::into_inner);
                tail.extend_from_slice(&chunk[..read]);
                let over = tail.len().saturating_sub(LAST_WORDS);
                tail.drain(..over);
            }
            let _ = said.send(());
        });
        let waiter = Arc::clone(&connection);
        thread::spawn(move || {
            let status = waiter.wait(child);
            // A child of the agent can hold the pipe open past its exit.
            let _ = all_said.recv_timeout(Duration::from_millis(500));
            let words = words.lock().unwrap_or_else(PoisonError::into_inner).clone();
            ended(
                &waiter,
                status,
                String::from_utf8_lossy(&words).into_owned(),
            );
        });
        Ok(connection)
    }

    /// Waits for the exit, then ends the calls that wait on the agent.
    fn wait(&self, mut child: Child) -> i32 {
        let status = child.wait();
        self.gone.store(true, Ordering::Release);
        let mut state = self.state();
        state.out = None;
        let waiting = std::mem::take(&mut state.waiting);
        drop(state);
        for (_, tell) in waiting {
            tell(Err(Failure::new("The agent stopped.", &[]).into()));
        }
        // An agent ended by a signal has no code: it was asked to.
        status.ok().map_or(-1, |status| status.code().unwrap_or(0))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn receive(self: &Arc<Self>, mut message: Json, heard: &impl Fn(&Arc<Self>, Incoming)) {
        let id = message.get("id").filter(|id| **id != Json::Null).cloned();
        if let Some(method) = string(&message, "method").map(str::to_owned) {
            let params = take(&mut message, "params");
            heard(
                self,
                match id {
                    Some(id) => Incoming::Request { id, method, params },
                    None => Incoming::Notice { method, params },
                },
            );
            return;
        }
        let id = id.as_ref().and_then(Value::as_i64);
        let Some(tell) = id.and_then(|id| self.state().waiting.remove(&id)) else {
            return;
        };
        let refused = message.get("error").and_then(|error| {
            error.as_object()?;
            Some(Trouble::Refused {
                code: error.get("code").and_then(Value::as_i64).unwrap_or(-32603),
                message: string(error, "message")
                    .unwrap_or("The agent failed")
                    .to_owned(),
            })
        });
        tell(refused.map_or_else(|| Ok(take(&mut message, "result")), Err));
    }

    /// Sends a request and gives its reply to `done`, on the reader's thread: before anything the agent sent after it.
    pub fn ask(&self, method: &str, params: Json, done: impl FnOnce(Reply) + Send + 'static) {
        let mut state = self.state();
        let id = state.next;
        state.next += 1;
        let message =
            object! { "jsonrpc" => "2.0", "id" => id, "method" => method, "params" => params };
        let sent = state
            .out
            .as_ref()
            .is_some_and(|out| out.send(line(&message)).is_ok());
        if sent {
            state.waiting.insert(id, Box::new(done));
            return;
        }
        drop(state);
        done(Err(Failure::new("The agent is not running.", &[]).into()));
    }

    /// Sends a request and waits for its reply: never on the main thread.
    pub fn request(&self, method: &str, params: Json) -> Reply {
        let (tell, told) = mpsc::channel();
        self.ask(method, params, move |reply| {
            let _ = tell.send(reply);
        });
        told.recv()
            .unwrap_or_else(|_| Err(Failure::new("The agent stopped.", &[]).into()))
    }

    fn send(&self, message: &Json) {
        if let Some(out) = &self.state().out {
            let _ = out.send(line(message));
        }
    }

    pub fn notify(&self, method: &str, params: Json) {
        self.send(&object! { "jsonrpc" => "2.0", "method" => method, "params" => params });
    }

    pub fn respond(&self, id: &Json, result: Json) {
        self.send(&object! { "jsonrpc" => "2.0", "id" => id.clone(), "result" => result });
    }

    pub fn refuse(&self, id: &Json, method: &str) {
        let error =
            object! { "code" => -32601, "message" => format!("Method not found: {method}") };
        self.send(&object! { "jsonrpc" => "2.0", "id" => id.clone(), "error" => error });
    }

    /// Ends the agent: what was sent before still reaches it, then its input closes and it is asked to stop.
    pub fn end(self: &Arc<Self>) {
        self.state().out = None;
        if self.gone.load(Ordering::Acquire) {
            return;
        }
        let connection = Arc::clone(self);
        thread::spawn(move || {
            signal(connection.process, "-TERM");
            thread::sleep(GRACE);
            if !connection.gone.load(Ordering::Acquire) {
                signal(connection.process, "-KILL");
            }
        });
    }

    /// Ends the agent as Lilo quits, before it returns.
    pub fn end_now(&self) {
        self.state().out = None;
        if !self.gone.load(Ordering::Acquire) {
            signal(self.process, "-TERM");
        }
    }
}

fn line(message: &Json) -> Vec<u8> {
    let mut line = Vec::new();
    value::write(&mut line, message);
    line.push(b'\n');
    line
}
