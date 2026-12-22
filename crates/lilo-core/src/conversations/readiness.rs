//! What Lilo last learned of each agent, from a conversation it started or a check the user asked for: whether it can
//! be used, the models it offers and its ways to sign in. None of it keeps an agent from being picked.
use super::{
    For, Host, News, Trouble,
    acp::{AUTH, Connection, Incoming},
    initialize, sign_in_url, spawn,
};
use crate::{
    agents::{
        Failure,
        value::{self, Json, set, string},
    },
    object,
};
use std::{
    env, fs,
    path::Path,
    sync::{Arc, PoisonError, mpsc},
    time::Duration,
};
use stitch_sdk::json::Value;

const CHECK: Duration = Duration::from_mins(1);
/// A sign-in waits on the user, in a page.
const SIGN_IN: Duration = Duration::from_mins(5);

fn array(value: Option<&Json>) -> &[Json] {
    value.and_then(Value::as_array).unwrap_or_default()
}

/// v2 names a method's id `methodId`.
pub fn method_id(method: &Json) -> Option<&str> {
    string(method, "methodId").or_else(|| string(method, "id"))
}

/// An option list is flat or in groups, each with its own.
fn choices(options: &[Json], found: &mut Vec<Json>) {
    for option in options {
        if let Some(group) = option.get("options") {
            choices(array(Some(group)), found);
        } else if let Some(id) = string(option, "value") {
            let mut choice = object! { "id" => id, "name" => string(option, "name").unwrap_or(id) };
            if let Some(description) = string(option, "description") {
                set(&mut choice, "description", description);
            }
            found.push(choice);
        }
    }
}

/// An agent's record: `ready`, `needsSignIn`, `unavailable` (no program), or `unverified` when the check failed itself.
pub fn record(state: &str, reason: Option<&str>, methods: &[Json]) -> Json {
    let methods = methods.iter().filter_map(|method| {
        let mut kept = object! {
            "id" => method_id(method)?, "name" => string(method, "name")?,
            "type" => string(method, "type").unwrap_or("agent"),
            "args" => array(method.get("args")).to_vec(),
        };
        if let Some(description) = string(method, "description") {
            set(&mut kept, "description", description);
        }
        Some(kept)
    });
    let mut record = object! {
        "state" => state, "authMethods" => methods.collect::<Vec<_>>(), "models" => Vec::<Json>::new(),
    };
    if let Some(reason) = reason {
        set(&mut record, "reason", reason);
    }
    record
}

/// The record of an agent that opened `session`, with its models when one of its options sets them.
pub fn ready(session: &Json, methods: &[Json]) -> Json {
    let mut record = record("ready", None, methods);
    let options = array(session.get("configOptions")).iter();
    let mut options = options.filter(|option| string(option, "category") == Some("model"));
    if let Some(model) = options.next() {
        let mut models = Vec::new();
        choices(array(model.get("options")), &mut models);
        set(&mut record, "models", models);
        let id = string(model, "configId").or_else(|| string(model, "id"));
        for (key, text) in [
            ("modelConfigId", id),
            ("currentModel", string(model, "currentValue")),
        ] {
            if let Some(text) = text {
                set(&mut record, key, text);
            }
        }
    }
    record
}

/// The records a past run saved, by agent.
pub fn read(file: &Path) -> Vec<(String, Json)> {
    let saved = fs::read(file).ok().and_then(|text| value::read(&text));
    match saved {
        Some(Json::Object(records)) => {
            let records = records.into_iter();
            records
                .map(|(id, record)| (id.into_owned(), record))
                .collect()
        }
        _ => Vec::new(),
    }
}

impl Host {
    pub fn record(&self, agent: &str) -> Option<Json> {
        let records = self.records.lock().unwrap_or_else(PoisonError::into_inner);
        let found = records.iter().find(|(id, _)| id == agent);
        let found = found.map(|(_, record)| record.clone());
        drop(records);
        found
    }

    /// Saves and tells a record only when it says something new.
    pub(super) fn learn(&self, agent: &str, record: Json) {
        let mut records = self.records.lock().unwrap_or_else(PoisonError::into_inner);
        let at = records.iter().position(|(id, _)| id == agent);
        if at.is_some_and(|at| records[at].1 == record) {
            return;
        }
        match at {
            Some(at) => records[at].1 = record,
            None => records.push((agent.to_owned(), record)),
        }
        let saved = records.iter().map(|(id, r)| (id.clone().into(), r.clone()));
        let saved = value::text(&Json::Object(saved.collect()));
        let _ = fs::create_dir_all(&self.folder);
        let _ = super::catalog::replace(&self.folder.join("readiness.json"), saved.as_bytes());
        drop(records);
        self.tell(News::Ready(agent.to_owned()));
    }

    /// The `agentReadiness` of an agent: its record as the interface reads it, and whether a check runs.
    pub fn readiness(&self, agent: &str) -> Json {
        let checking = self.checking.lock().unwrap_or_else(PoisonError::into_inner);
        let mut told = object! { "agentId" => agent, "checking" => checking.contains(agent) };
        drop(checking);
        if let Some(Json::Object(mut record)) = self.record(agent) {
            let methods = record.iter_mut().find(|(key, _)| key == "authMethods");
            if let Some((_, Json::Array(methods))) = methods {
                for method in methods {
                    if let Json::Object(fields) = method {
                        fields.retain(|(key, _)| key != "args");
                    }
                }
            }
            let named = record.iter().any(|(key, _)| key == "modelConfigId");
            record.retain(|(key, item)| {
                let shown = named || key != "models";
                shown && item.as_array().is_none_or(|items| !items.is_empty())
            });
            set(&mut told, "readiness", Json::Object(record));
        }
        told
    }

    /// Starts an agent to check it, or to sign in with one of its methods first: answered with [`News::Ready`].
    pub fn check(self: &Arc<Self>, agent: &str, method: Option<&str>) {
        let checking = || self.checking.lock().unwrap_or_else(PoisonError::into_inner);
        if !checking().insert(agent.to_owned()) {
            return;
        }
        self.tell(News::Ready(agent.to_owned()));
        let (host, agent) = (Arc::clone(self), agent.to_owned());
        let method = method.map(str::to_owned);
        spawn(move || {
            let record = host.probe(&agent, method.as_deref());
            let mut checking = host.checking.lock().unwrap_or_else(PoisonError::into_inner);
            checking.remove(&agent);
            drop(checking);
            host.learn(&agent, record);
            host.tell(News::Ready(agent));
        });
    }

    /// Signs in to an agent from Settings: in a terminal tab for a method that runs there, else through the agent.
    pub fn sign_in_agent(self: &Arc<Self>, agent: &str, method: &str) {
        let Some(record) = self.record(agent) else {
            return;
        };
        let methods = array(record.get("authMethods"));
        let Some(known) = methods
            .iter()
            .find(|known| method_id(known) == Some(method))
        else {
            return;
        };
        if string(known, "type") != Some("terminal") {
            return self.check(agent, Some(method));
        }
        let (host, agent, method) = (Arc::clone(self), agent.to_owned(), known.clone());
        spawn(move || {
            if let Ok(command) = host.sign_in_command(&agent, &method) {
                host.tell(News::SignIn {
                    who: For::Agent(agent),
                    command,
                    folder: env::temp_dir(),
                    hidden: false,
                });
            }
        });
    }

    /// Does what a conversation would first: `initialize`, a sign-in when asked for one, then `session/new`.
    fn probe(self: &Arc<Self>, agent: &str, method: Option<&str>) -> Json {
        let folder = env::temp_dir();
        let host = Arc::clone(self);
        let signing_in = method.is_some();
        // The user asked for this sign-in: its page opens. Anything else the agent asks is refused.
        let heard = move |connection: &Arc<Connection>, message: Incoming| {
            if let Incoming::Request { id, method, params } = message {
                match sign_in_url(&params).filter(|_| signing_in && method == "elicitation/create")
                {
                    Some(url) => {
                        host.tell(News::Open(url.to_owned()));
                        connection.respond(&id, object! { "action" => "accept" });
                    }
                    None => connection.refuse(&id, &method),
                }
            }
        };
        let started = self.launch(agent).and_then(|launch| {
            Connection::start(&launch, &folder, heard, |_, _, _| {})
                .map_err(|error| Failure::new("%@", &[&error.to_string()]).into())
        });
        let connection = match started {
            Ok(connection) => connection,
            Err(trouble) => return record("unavailable", Some(&self.words(&trouble)), &[]),
        };
        let (finish, finished) = mpsc::channel::<()>();
        let (watched, limit) = (
            Arc::clone(&connection),
            if signing_in { SIGN_IN } else { CHECK },
        );
        let watch = std::thread::spawn(move || {
            let late = finished.recv_timeout(limit) == Err(mpsc::RecvTimeoutError::Timeout);
            watched.end();
            late
        });
        let mut methods = Vec::new();
        let session = initialize(&connection).and_then(|(version, initialized)| {
            methods = array(initialized.get("authMethods")).to_vec();
            if let Some(method) = method {
                let sign_in = if version >= 2 {
                    "auth/login"
                } else {
                    "authenticate"
                };
                connection.request(sign_in, object! { "methodId" => method })?;
            }
            let folder = folder.to_string_lossy().into_owned();
            let params = object! { "cwd" => folder, "mcpServers" => Vec::<Json>::new() };
            connection.request("session/new", params)
        });
        drop(finish);
        let late = watch.join().unwrap_or(false);
        let trouble = match session {
            Ok(session) => return ready(&session, &methods),
            Err(trouble) => trouble,
        };
        if late {
            let reason = self.say("The agent did not answer in time.");
            return record("unverified", Some(&reason), &methods);
        }
        match &trouble {
            Trouble::Refused { code: AUTH, .. } => record("needsSignIn", None, &methods),
            Trouble::Refused { message, .. } => record("unverified", Some(message), &methods),
            other => record("unavailable", Some(&self.words(other)), &methods),
        }
    }
}
