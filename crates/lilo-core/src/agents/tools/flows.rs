//! Saved flows: an agent records a run of its own calls with `flow_start`, keeps it with `flow_save` and replays it with
//! `flow_run`. A flow is JSONL: a header, then one step per line whose `target` is a stable locator ({role, name, nth})
//! read_page would give, never a ref or a pixel. A step goes through the same call as a live one, so its questions and
//! its log are the same, and a locator that finds nothing stops the run.
use super::{
    ANSWER, Answer, Content, Json, ToolError, Value, Work, object, page::take, pick, string, value,
};
use crate::agents::{
    log,
    server::{Call, Desk},
    sha256,
};
use lilo_store::import::host;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fmt::Write as _,
    fs,
    path::PathBuf,
    sync::{Mutex, MutexGuard, PoisonError, atomic::Ordering},
    time::SystemTime,
};

/// What tells a conversation's agent that flows exist.
pub const SKILL: &str = "# Lilo saved flows
To repeat a browser task later: call `flow_start`, do the task once, then `flow_save` with a name. To redo it: `flow_run` with the name, the tab and every parameter. Mark a value the user must supply each run (a password, a one-time code) by passing `flowParam` with its name on the call that types it; `flow_save` lists the steps still holding literal values so you can declare them as parameters. A run stops at the first step whose locator no longer matches and reports it: do that step yourself, then call `flow_run` again with `from` set to the next step.";

#[derive(Debug, Default)]
struct Recording {
    name: Option<String>,
    steps: Vec<Json>,
    /// The tabs in order: the first is `@tab`, then `@tab2`.
    tabs: Vec<i64>,
    dropped: Vec<String>,
}

impl Recording {
    fn tab(&mut self, tab: i64) -> String {
        let known = self.tabs.iter().position(|known| *known == tab);
        let at = known.unwrap_or_else(|| {
            self.tabs.push(tab);
            self.tabs.len() - 1
        });
        if at == 0 {
            "@tab".to_owned()
        } else {
            format!("@tab{}", at + 1)
        }
    }
}

/// The folder of the flows, and what each session records.
#[derive(Debug)]
pub struct Flows {
    pub folder: PathBuf,
    recordings: Mutex<HashMap<u64, Recording>>,
}

/// Letters, digits and single dashes.
fn sanitized(name: &str) -> Option<String> {
    let mut kept = String::new();
    for letter in name.to_lowercase().chars() {
        if letter.is_ascii_alphanumeric() {
            kept.push(letter);
        } else if !kept.is_empty() && !kept.ends_with('-') {
            kept.push('-');
        }
    }
    kept.truncate(60);
    let kept = kept.trim_end_matches('-');
    (!kept.is_empty()).then(|| kept.to_owned())
}

/// Objects with their keys in order, as the file's digest covers them.
fn sorted(value: Json) -> Json {
    match value {
        Value::Object(fields) => {
            let sorted: BTreeMap<_, _> = fields.into_iter().map(|(k, v)| (k, sorted(v))).collect();
            Json::Object(sorted.into_iter().collect())
        }
        Value::Array(items) => Json::Array(items.into_iter().map(sorted).collect()),
        value => value,
    }
}

/// The name of a `{"param": name}`.
fn param_of(value: &Json) -> Option<&str> {
    let fields = value.as_object().filter(|fields| fields.len() == 1)?;
    (fields[0].0 == "param").then(|| fields[0].1.as_str())?
}

fn params_in(value: &Json, names: &mut BTreeSet<String>) {
    if let Some(name) = param_of(value) {
        names.insert(name.to_owned());
        return;
    }
    match value {
        Value::Object(fields) => fields.iter().for_each(|(_, value)| params_in(value, names)),
        Value::Array(items) => items.iter().for_each(|value| params_in(value, names)),
        _ => {}
    }
}

fn filled(value: Json, params: &Json) -> Json {
    if let Some(given) = param_of(&value).and_then(|name| params.get(name)) {
        return given.clone();
    }
    match value {
        Value::Object(fields) => {
            let fields = fields
                .into_iter()
                .map(|(key, value)| (key, filled(value, params)));
            Json::Object(fields.collect())
        }
        Value::Array(items) => Json::Array(
            items
                .into_iter()
                .map(|value| filled(value, params))
                .collect(),
        ),
        value => value,
    }
}

/// The element `ref` points at as a locator, with the parameter its value becomes when it is a secret (a password, a
/// card, a one-time code).
fn locate(work: &Work<'_>, named: &str) -> Option<(Json, Option<String>)> {
    let found = work
        .page
        .run("locate", &object! { "ref" => named }, ANSWER)
        .ok()?;
    found.as_object()?;
    let name = string(&found, "name").unwrap_or_default();
    let mut target =
        object! { "role" => string(&found, "role").unwrap_or("generic"), "name" => name };
    let nth = found.get("nth").and_then(Value::as_i64);
    if let Some(nth) = nth.filter(|nth| *nth > 0) {
        value::set(&mut target, "nth", nth);
    }
    let secret = found.get("sensitive").is_some_and(Value::truthy).then(|| {
        let label: String = sanitized(name)
            .unwrap_or_default()
            .chars()
            .take(30)
            .collect();
        if label.is_empty() {
            "secret".to_owned()
        } else {
            label
        }
    });
    Some((target, secret))
}

/// One step, compact enough to read at a glance: `computer left_click button "Save"`.
fn summary(step: &Json) -> String {
    if let Some(dropped) = string(step, "dropped") {
        return format!("dropped: {dropped}");
    }
    let mut parts = vec![string(step, "tool").unwrap_or("?").to_owned()];
    let none = object! {};
    let arguments = step.get("args").unwrap_or(&none);
    parts.extend(string(arguments, "action").map(str::to_owned));
    if let Some(target) = arguments.get("target") {
        let (role, name) = (string(target, "role"), string(target, "name"));
        parts.push(format!(
            "{} \"{}\"",
            role.unwrap_or("?"),
            name.unwrap_or_default()
        ));
    }
    for value in ["value", "text"]
        .iter()
        .filter_map(|key| arguments.get(key))
    {
        parts.push(match (param_of(value), value.as_str()) {
            (Some(param), _) => format!("= {{param {param}}}"),
            (None, Some(text)) => format!("= {text}"),
            _ => format!("= {}", value::text(value)),
        });
    }
    parts.extend(string(arguments, "url").map(str::to_owned));
    parts.join(" ")
}

fn has_literal(step: &Json) -> bool {
    let arguments = step.get("args");
    let literal = |key| {
        let value = arguments.and_then(|arguments| arguments.get(key));
        value.is_some_and(|value| value.as_object().is_none() && !matches!(value, Value::Null))
    };
    literal("value") || literal("text")
}

impl Flows {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            recordings: Mutex::default(),
        }
    }

    fn recordings(&self) -> MutexGuard<'_, HashMap<u64, Recording>> {
        self.recordings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub fn forget(&self, session: u64) {
        self.recordings().remove(&session);
    }

    pub fn start(&self, call: &Call) -> Answer {
        let mut recordings = self.recordings();
        if let Some(recording) = recordings.get(&call.session.id) {
            return Content::text(format!(
                "Already recording a flow ({} steps so far): keep going, then call flow_save to keep it under a name.",
                recording.steps.len()
            ));
        }
        let mut recording = Recording {
            name: call.text("name").and_then(sanitized),
            ..Recording::default()
        };
        if let Some(tab) = call.tab() {
            recording.tab(tab);
        }
        recordings.insert(call.session.id, recording);
        drop(recordings);
        Content::text(
            "Recording a flow. Do the task, then call flow_save to keep it under a name; every call a locator cannot express is left out.",
        )
    }

    /// Adds a call that just ended, with refs traded for locators and secrets for parameters. Reads, uploads and scripts
    /// are no steps; a change no locator can express leaves a note, so that the run can say why it stops there.
    pub fn record(&self, work: &Work<'_>) {
        let call = work.call;
        if call.nested || !self.recordings().contains_key(&call.session.id) {
            return;
        }
        let Some(step) = step(work) else { return };
        let mut recordings = self.recordings();
        let Some(recording) = recordings.get_mut(&call.session.id) else {
            return;
        };
        let tab = recording.tab(call.tab().unwrap_or_default());
        let step = match step {
            Err(why) => {
                let why = format!("{}: {why}", call.tool);
                recording.dropped.push(why.clone());
                object! { "dropped" => why }
            }
            Ok((mut arguments, commits)) => {
                value::set(&mut arguments, "tabId", tab);
                let mut step = object! { "tool" => &call.tool, "args" => arguments };
                if commits {
                    value::set(&mut step, "possibleCommit", true);
                }
                step
            }
        };
        recording.steps.push(step);
        drop(recordings);
    }

    /// Writes the recording as `<name>.jsonl`. Its header holds the parameters' names and the steps' digest, so that a
    /// flow edited on disk fails its check instead of replaying steps nobody saw.
    pub fn save(&self, call: &Call) -> Answer {
        let recording = self.recordings().remove(&call.session.id);
        let recording = recording
            .ok_or_else(|| ToolError::new("Nothing is recording: call flow_start first"))?;
        let name = call.text("name").and_then(sanitized).or(recording.name);
        let name = name
            .ok_or_else(|| ToolError::new("Give the flow a name of letters, digits and dashes"))?;
        let mut steps = recording.steps;
        let mut params = BTreeSet::new();
        let declared = call.arguments.get("params").and_then(Value::as_object);
        for (param, which) in declared.unwrap_or_default() {
            params.insert(param.to_string());
            let one = std::slice::from_ref(which);
            for number in which
                .as_array()
                .unwrap_or(one)
                .iter()
                .filter_map(Value::as_i64)
            {
                let at = usize::try_from(number - 1).ok();
                let Some(step) = at
                    .and_then(|at| steps.get_mut(at))
                    .filter(|s| has_literal(s))
                else {
                    continue;
                };
                let mut arguments = take(step, "args");
                for key in ["value", "text"] {
                    if arguments.get(key).is_some() {
                        value::set(&mut arguments, key, object! { "param" => param.as_ref() });
                    }
                }
                value::set(step, "args", arguments);
            }
        }
        for step in &steps {
            params_in(step, &mut params);
        }
        let url = |step: &Json| {
            step.get("args")
                .and_then(|a| string(a, "url"))
                .and_then(host)
        };
        let site = steps.iter().find_map(url);
        let lines: Vec<_> = steps
            .iter()
            .map(|step| value::text(&sorted(step.clone())))
            .collect();
        let header = object! {
            "flow" => &name, "params" => params.iter().cloned().collect::<Vec<_>>(),
            "recordedAt" => log::timestamp(SystemTime::now()),
            "sha256" => sha256::hex(lines.join("\n").as_bytes()),
            "site" => site.clone().unwrap_or_default(), "steps" => steps.len(),
        };
        let text = format!("{}\n{}\n", value::text(&header), lines.join("\n"));
        self.write(&name, &text)
            .map_err(|error| ToolError::new(error.to_string()))?;
        let mut said = format!("Saved flow \"{name}\" with {} steps", steps.len());
        if let Some(site) = site {
            let _ = write!(said, " on {site}");
        }
        if !params.is_empty() {
            let params: Vec<_> = params.into_iter().collect();
            let _ = write!(said, "; parameters: {}", params.join(", "));
        }
        let literals = steps
            .iter()
            .enumerate()
            .filter(|(_, step)| has_literal(step));
        let literals: Vec<_> = literals
            .map(|(at, step)| format!("{} ({})", at + 1, string(step, "tool").unwrap_or("?")))
            .collect();
        if !literals.is_empty() {
            said.push_str("\nSteps holding a literal value (declare them as params if the user should supply them each run): ");
            said.push_str(&literals.join(", "));
        }
        said.push_str("\nRecorded steps:");
        for (at, step) in steps.iter().enumerate() {
            let _ = write!(said, "\n{}. {}", at + 1, summary(step));
        }
        if !recording.dropped.is_empty() {
            said.push_str("\nNot recorded, replay stops at these steps: ");
            said.push_str(&recording.dropped.join("; "));
        }
        Content::text(said)
    }

    fn write(&self, name: &str, text: &str) -> std::io::Result<()> {
        log::private_folder(&self.folder)?;
        let fresh = self.folder.join(format!(".{name}"));
        fs::write(&fresh, text)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(&fresh, fs::Permissions::from_mode(0o600))?;
        }
        fs::rename(fresh, self.folder.join(format!("{name}.jsonl")))
    }

    /// Runs the steps again as live calls. Stops at the first that fails and says which and why.
    pub fn run(&self, work: &Work<'_>, desk: &dyn Desk) -> Answer {
        let call = work.call;
        let given = call.text("name").unwrap_or_default();
        let file = sanitized(given).map(|name| self.folder.join(format!("{name}.jsonl")));
        let text = file.and_then(|file| fs::read_to_string(file).ok());
        let text = text.ok_or_else(|| ToolError::new(format!("No flow named \"{given}\"")))?;
        let mut lines = text.lines();
        let header = lines.next().and_then(|line| value::read(line.as_bytes()));
        let header = header.filter(|header| string(header, "flow").is_some());
        let header = header
            .ok_or_else(|| ToolError::new(format!("Flow \"{given}\" is not a saved flow")))?;
        let name = string(&header, "flow").unwrap_or_default();
        let lines: Vec<_> = lines.collect();
        if Some(sha256::hex(lines.join("\n").as_bytes()).as_str()) != string(&header, "sha256") {
            return Err(ToolError::new(format!(
                "Flow \"{name}\" changed on disk since it was saved: save it again rather than editing the file"
            )));
        }
        let steps: Vec<_> = lines
            .iter()
            .filter_map(|line| value::read(line.as_bytes()))
            .collect();
        // Every parameter is there before the first step runs.
        let params = call
            .arguments
            .get("params")
            .cloned()
            .unwrap_or_else(|| object! {});
        let mut missing = BTreeSet::new();
        for step in &steps {
            params_in(step, &mut missing);
        }
        missing.retain(|name| params.get(name).is_none());
        if !missing.is_empty() {
            let missing: Vec<_> = missing.into_iter().collect();
            return Err(ToolError::new(format!(
                "Flow \"{name}\" needs parameters: {}",
                missing.join(", ")
            )));
        }
        let from = super::count(&call.arguments, "from", 1, usize::MAX).max(1) - 1;
        let commits = |step: &Json| step.get("possibleCommit").is_some_and(Value::truthy);
        let from = from.min(steps.len());
        let mut last = steps[..from].iter().rposition(commits);
        for (at, step) in steps.iter().enumerate().skip(from) {
            call.check()?;
            let stops = |reason: String, consent: Option<&str>| {
                let mut said = object! {
                    "completed" => at, "failedStep" => at + 1, "flow" => name, "reason" => reason,
                };
                if let Some(consent) = consent {
                    value::set(&mut said, "consent", consent);
                }
                Content::text(value::text(&said))
            };
            if let Some(why) = string(step, "dropped") {
                return stops(
                    format!(
                        "This step was never recorded as a locator ({why}): do it yourself, then call flow_run with from: {}",
                        at + 2
                    ),
                    None,
                );
            }
            let Some(tool) = string(step, "tool") else {
                continue;
            };
            let arguments = step.get("args").cloned().unwrap_or_else(|| object! {});
            let mut arguments = filled(arguments, &params);
            if let Some(tab) = string(&arguments, "tabId").filter(|tab| *tab != "@tab") {
                return stops(
                    format!("The flow acts on a second tab {tab}: replay supports one tab"),
                    None,
                );
            }
            value::set(&mut arguments, "tabId", call.tab().unwrap_or_default());
            let target = take(&mut arguments, "target");
            if target.as_object().is_some() {
                let found = work.page.run("resolveTarget", &target, ANSWER);
                let found = found
                    .ok()
                    .and_then(|found| Some(string(&found, "ref")?.to_owned()));
                let Some(named) = found else {
                    let target = value::text(&target);
                    return stops(
                        format!(
                            "No element matches {target}: the page no longer matches the recording"
                        ),
                        None,
                    );
                };
                value::set(&mut arguments, "ref", named);
            }
            if let Json::Object(fields) = &mut arguments {
                fields.retain(|(key, _)| key != "target");
            }
            let sent = call.sent.swap(false, Ordering::AcqRel);
            let done = desk.call(&call.step(tool, arguments));
            let commits = call.sent.fetch_or(sent, Ordering::AcqRel) || commits(step);
            if let Err(error) = done {
                return stops(error.message, error.consent);
            }
            if commits {
                last = Some(at);
            }
        }
        let mut said = object! { "completed" => steps.len(), "flow" => name };
        if let Some(last) = last {
            value::set(&mut said, "lastPossibleCommit", last + 1);
        }
        Content::text(value::text(&said))
    }
}

/// The step a call makes, with whether it can change the site: none for a read, the reason for a change that cannot be
/// replayed.
fn step(work: &Work<'_>) -> Option<Result<(Json, bool), String>> {
    let call = work.call;
    let given = |keys: &[&str]| {
        let keys: Vec<_> = keys.iter().map(|key| (*key, *key)).collect();
        pick(&call.arguments, &keys)
    };
    let param = call
        .text("flowParam")
        .map(|name| object! { "param" => name });
    let located = || call.text("ref").and_then(|named| locate(work, named));
    Some(Ok(match call.tool.as_str() {
        "navigate" => {
            call.text("url")?;
            (given(&["url"]), false)
        }
        "wait_for" => (
            given(&[
                "text", "selector", "role", "name", "url", "state", "timeout",
            ]),
            false,
        ),
        "form_input" => {
            let Some((target, secret)) = located() else {
                return Some(Err(
                    "the input's ref could not be read as a locator".to_owned()
                ));
            };
            let mut arguments = given(&["value"]);
            value::set(&mut arguments, "target", target);
            let secret = secret.map(|name| object! { "param" => name });
            if let Some(param) = param.or(secret) {
                value::set(&mut arguments, "value", param);
            }
            (arguments, false)
        }
        "computer" => match call.text("action").unwrap_or_default() {
            action @ ("left_click" | "right_click" | "double_click" | "triple_click" | "hover"
            | "scroll_to") => {
                let Some((target, _)) = located() else {
                    return Some(Err(format!(
                        "{action} without a ref cannot be replayed: coordinates record a pixel, not an intent"
                    )));
                };
                let mut arguments = given(&["action", "modifiers"]);
                value::set(&mut arguments, "target", target);
                (arguments, false)
            }
            action @ ("type" | "insert_text" | "key") => {
                let mut arguments = given(&["action", "text", "repeat"]);
                // A field that cannot be read counts as one that holds a secret.
                let secret = || {
                    let secret = work.page.run("focusedSecret", &object! {}, ANSWER);
                    !matches!(secret, Ok(Value::Bool(false)))
                };
                if let Some(param) = param {
                    value::set(&mut arguments, "text", param);
                } else if action != "key" && secret() {
                    value::set(&mut arguments, "text", object! { "param" => "secret" });
                }
                (arguments, false)
            }
            "scroll" => (
                given(&["action", "scroll_direction", "scroll_amount"]),
                false,
            ),
            _ => return None,
        },
        "fetch" => {
            if ["body", "headers", "params"]
                .iter()
                .any(|key| call.arguments.get(key).is_some())
            {
                return Some(Err(
                    "a request with a body, headers or params cannot be stored without them"
                        .to_owned(),
                ));
            }
            let method = call.text("method").unwrap_or("GET").to_uppercase();
            let commits = !matches!(method.as_str(), "GET" | "HEAD");
            (
                given(&["url", "method", "credentials", "responseType", "maxBytes"]),
                commits,
            )
        }
        _ => return None,
    }))
}
