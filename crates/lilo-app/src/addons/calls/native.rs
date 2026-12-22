//! Native messaging: the program an extension names is started for it, and hears and tells JSON over its pipes until
//! either leaves.
use super::{App, Caller, Value, Who, answer_reply, extensions, string};
use lilo_core::outside::outside;
use std::{
    cell::RefCell,
    fs,
    process::{Child, Command, Stdio},
    sync::mpsc::{Sender, channel},
    thread,
    time::Duration,
};
use stitch_sdk::{
    json,
    native_messaging::{self as native, FORBIDDEN, INVALID_NAME, IO_ERROR, Launch, NOT_FOUND},
    window::WindowApp,
};

/// How long a program may run once its extension left it.
const LEAVES: Duration = Duration::from_secs(2);

struct Program {
    who: Who,
    /// The engine's name of its port, or the reply a single message waits for.
    token: String,
    said: Sender<Value<'static>>,
    child: Child,
}

#[derive(Default)]
pub struct State(RefCell<Vec<Program>>);

/// Closes its input, which tells it to leave, and ends it when it stays.
fn end(program: Program) {
    let Program {
        said, mut child, ..
    } = program;
    drop(said);
    let _ = WindowApp::after(LEAVES, move || {
        let _ = child.kill();
        let _ = child.wait();
    });
}

impl Caller<'_> {
    /// The program the first folder that has one registers as `name` for this extension.
    fn registered(&self, name: &str) -> Result<Launch, &'static str> {
        if !native::valid_name(name) {
            return Err(INVALID_NAME);
        }
        let own = self.app.profiles.home.dir().join("NativeMessagingHosts");
        let mut refused = NOT_FOUND;
        for folder in std::iter::once(own).chain(outside().native_hosts()) {
            let Ok(file) = fs::read(folder.join(format!("{name}.json"))) else {
                continue;
            };
            let manifest = json::parse(&file).unwrap_or(Value::Null);
            match native::authorize(name, &self.origin, &manifest, &folder) {
                Ok(launch) if launch.executable.is_file() => return Ok(launch),
                Err(FORBIDDEN) => refused = FORBIDDEN,
                _ => {}
            }
        }
        Err(refused)
    }

    /// Starts the program `name`: `hear` gets what it tells on a thread of its own, the last time an error.
    fn start(
        &self,
        name: &str,
        token: &str,
        mut hear: impl FnMut(Result<Value<'static>, &'static str>) + Send + 'static,
    ) -> Result<Sender<Value<'static>>, &'static str> {
        let launch = self.registered(name)?;
        let mut command = Command::new(&launch.executable);
        command.arg(&launch.origin);
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        if let Some(folder) = launch.executable.parent() {
            command.current_dir(folder);
        }
        let mut child = command.spawn().map_err(|_| IO_ERROR)?;
        let pipes = child.stdin.take().zip(child.stdout.take());
        let (mut input, mut output) = pipes.ok_or(IO_ERROR)?;
        let (said, heard) = channel::<Value<'static>>();
        thread::spawn(move || {
            for message in heard {
                if native::write_message(&mut input, &message).is_err() {
                    return;
                }
            }
        });
        let ended = token.to_owned();
        thread::spawn(move || {
            loop {
                let told = native::read_message(&mut output);
                let over = told.is_err();
                hear(told);
                if over {
                    break;
                }
            }
            WindowApp::post(move || {
                if let Some(app) = super::app() {
                    app.end_program(&ended);
                }
            });
        });
        let said_too = said.clone();
        self.app.addons.held.native.0.borrow_mut().push(Program {
            who: self.who(),
            token: token.to_owned(),
            said,
            child,
        });
        Ok(said_too)
    }

    /// What an extension does with a port to a program.
    pub(super) fn native_port(&self, method: &str, args: &[Value<'_>]) {
        let token = args.first().and_then(Value::as_str).unwrap_or_default();
        match method {
            "runtime.connectNative" => {
                let (raw, id) = self.who();
                let port = string(token);
                let tell = move |told: Result<Value<'static>, &str>| {
                    let (event, value) = match told {
                        Ok(value) => ("runtime.nativeMessage", value),
                        Err(error) => ("runtime.nativeDisconnect", string(error)),
                    };
                    let args = Value::Array(vec![port.clone(), value]).to_string();
                    extensions::send_event(raw, &id, event, &args);
                };
                let name = args.get(1).and_then(Value::as_str).unwrap_or_default();
                if let Err(error) = self.start(name, token, tell.clone()) {
                    tell(Err(error));
                }
            }
            "runtime.nativePostMessage" => {
                let programs = self.app.addons.held.native.0.borrow();
                let program = programs.iter().find(|known| known.token == token);
                if let Some((program, message)) = program.zip(args.get(1)) {
                    // One that left tells so itself.
                    let _ = program.said.send(message.clone().into_owned());
                }
            }
            _ => self.app.end_program(token),
        }
    }

    /// A program started for one message and its answer.
    pub(super) fn native_message(
        &self,
        args: &[Value<'_>],
        reply: u64,
    ) -> Result<Option<String>, String> {
        let name = args.first().and_then(Value::as_str).unwrap_or_default();
        let message = args.get(1).unwrap_or(&Value::Null).clone().into_owned();
        let token = format!("reply {reply}");
        let mut answered = false;
        let ended = token.clone();
        let said = self.start(name, &token, move |told| {
            if std::mem::replace(&mut answered, true) {
                return;
            }
            match told {
                Ok(value) => answer_reply(reply, true, &value.to_string()),
                Err(error) => answer_reply(reply, false, error),
            };
            let ended = ended.clone();
            WindowApp::post(move || {
                if let Some(app) = super::app() {
                    app.end_program(&ended);
                }
            });
        })?;
        let _ = said.send(message);
        Ok(None)
    }
}

impl App {
    fn end_program(&self, token: &str) {
        let mut programs = self.addons.held.native.0.borrow_mut();
        let at = programs.iter().position(|known| known.token == token);
        let program = at.map(|at| programs.swap_remove(at));
        drop(programs);
        program.into_iter().for_each(end);
    }

    pub(super) fn release_native(&self, runs: impl Fn(&Who) -> bool) {
        let mut programs = self.addons.held.native.0.borrow_mut();
        let gone: Vec<_> = programs.extract_if(.., |known| !runs(&known.who)).collect();
        drop(programs);
        gone.into_iter().for_each(end);
    }
}
