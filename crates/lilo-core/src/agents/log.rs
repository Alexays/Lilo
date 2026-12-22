//! One JSONL line per tool call an agent made, in `Agents/Actions` of Lilo's folder. Each source (a conversation or an
//! MCP client) has its own file, which rotates. What the user typed, scripts, bodies, cookies and paths never reach it.
use super::value::{self, Json, ToJson as _, string};
use crate::object;
use lilo_store::import::host;
use std::{
    fs,
    io::{Read as _, Seek as _, SeekFrom, Write as _},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::SystemTime,
};
use stitch_sdk::json::Value;

const MAX_BYTES: u64 = 1 << 20;
const TAIL_BYTES: u64 = 64 << 10;
/// Arguments kept as given when they are strings: they name an action, never carry the user's data.
const PLAIN: &[&str] = &[
    "action",
    "scroll_direction",
    "method",
    "responseType",
    "credentials",
    "ref",
    "ref_id",
    "state",
    "modifiers",
];
/// Never kept, even a number: `form_input` can set a digit-only one-time code.
const MASKED: &[&str] = &["value", "text", "cookie", "body", "headers", "params"];

/// The file an MCP client's calls go to.
pub fn client_file(client: &str) -> String {
    let plain = |c: char| if c.is_ascii_alphanumeric() { c } else { '-' };
    let name = client.to_lowercase();
    let name = name.chars().map(plain).take(40);
    "client-".chars().chain(name).collect()
}

pub fn conversation_file(tab: &str) -> String {
    format!("conversation-{tab}")
}

fn mask(value: &Value<'_>) -> Json {
    match value {
        Value::String(text) => object! { "chars" => text.chars().count() },
        Value::Array(items) => object! { "items" => items.len() },
        Value::Object(fields) => object! { "keys" => fields.len() },
        _ => object! { "redacted" => true },
    }
}

const fn is_number(value: &Value<'_>) -> bool {
    matches!(value, Value::Int(_) | Value::Number(_) | Value::Bool(_))
}

/// The arguments as logged: ids, actions and numbers as given, an address as its host, any other string as its length.
pub fn redact(arguments: &Value<'_>) -> Json {
    let mut kept = Vec::new();
    for (key, value) in arguments.as_object().unwrap_or_default() {
        let numbers = |items: &[Value<'_>]| items.iter().all(is_number);
        let field = match value {
            Value::String(url) if key == "url" => {
                host(url).unwrap_or_else(|| "[no host]".into()).json()
            }
            _ if MASKED.contains(&key.as_ref()) => mask(value),
            Value::String(_) if PLAIN.contains(&key.as_ref()) => value.clone().into_owned(),
            Value::Array(items) if numbers(items) => value.clone().into_owned(),
            _ if is_number(value) => value.clone().into_owned(),
            _ => mask(value),
        };
        kept.push((key.clone().into_owned().into(), field));
    }
    kept.sort_by(|(a, _): &(std::borrow::Cow<'_, str>, _), (b, _)| a.cmp(b));
    Json::Object(kept)
}

/// A call that ended.
#[derive(Debug)]
pub struct Call<'a> {
    pub tool: &'a str,
    pub arguments: &'a Json,
    /// The page's host when the call came.
    pub host: Option<&'a str>,
    pub ok: bool,
    pub code: Option<&'a str>,
    pub possible_commit: bool,
    pub started: SystemTime,
}

#[derive(Debug)]
pub struct Log {
    folder: PathBuf,
    max: u64,
    /// One line at a time: a rotation never cuts another call's line.
    turn: Mutex<()>,
}

impl Log {
    pub const fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            max: MAX_BYTES,
            turn: Mutex::new(()),
        }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Appends the call to the file `name`. Nothing stays open between two calls.
    pub fn record(&self, name: &str, call: &Call<'_>) {
        let took = call.started.elapsed().unwrap_or_default().as_millis();
        let mut line = vec![("args".into(), redact(call.arguments))];
        if let Some(code) = call.code {
            line.push(("code".into(), code.json()));
        }
        let took = i64::try_from(took).unwrap_or(i64::MAX);
        line.push(("duration_ms".into(), took.json()));
        if let Some(host) = call.host {
            line.push(("host".into(), host.json()));
        }
        line.push(("ok".into(), call.ok.json()));
        if call.possible_commit {
            line.push(("possibleCommit".into(), true.json()));
        }
        if let Some(tab) = call.arguments.get("tabId").and_then(Value::as_i64) {
            line.push(("tabId".into(), tab.json()));
        }
        line.push(("tool".into(), call.tool.json()));
        line.push(("ts".into(), timestamp(call.started).json()));
        let mut out = Vec::new();
        value::write(&mut out, &Json::Object(line));
        out.push(b'\n');
        let turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        // A log that cannot be written stops no agent.
        let _ = self.append(name, &out);
        drop(turn);
    }

    fn append(&self, name: &str, line: &[u8]) -> std::io::Result<()> {
        private_folder(&self.folder)?;
        let file = self.folder.join(format!("{name}.jsonl"));
        let size = fs::metadata(&file).map_or(0, |file| file.len());
        if size > 0 && size + line.len() as u64 > self.max {
            fs::rename(&file, self.folder.join(format!("{name}.1.jsonl")))?;
        }
        let mut options = fs::File::options();
        options.append(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        options.open(file)?.write_all(line)
    }

    /// Deletes a source's log, as the conversation it belongs to goes.
    pub fn remove(&self, name: &str) {
        for end in [".jsonl", ".1.jsonl"] {
            let _ = fs::remove_file(self.folder.join(format!("{name}{end}")));
        }
    }

    /// Each client's latest calls, newest first, the most recently active client first, as Settings shows them.
    /// `known` are the client names whose files show under the name people know.
    pub fn tail(&self, known: &[String]) -> Json {
        let mut files: Vec<(SystemTime, String)> = Vec::new();
        for entry in fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str().and_then(|name| name.strip_suffix(".jsonl")) else {
                continue;
            };
            if name.starts_with("client-")
                && !name.contains('.')
                && let Ok(modified) = entry.metadata().and_then(|file| file.modified())
            {
                files.push((modified, name.to_owned()));
            }
        }
        files.sort_by(|a, b| b.cmp(a));
        files.truncate(12);
        let clients = files.into_iter().filter_map(|(_, file)| {
            let calls = self.recent(&file, 8);
            let name = known.iter().find(|name| client_file(name) == file);
            let name = name.map_or_else(
                || file["client-".len()..].to_owned(),
                |name| super::display_name(name),
            );
            (!calls.is_empty()).then(|| object! { "name" => name, "calls" => calls })
        });
        object! { "event" => "agentActionLog", "clients" => clients.collect::<Vec<_>>() }
    }

    /// The live file, then the rotated one when the live one is short.
    fn recent(&self, name: &str, limit: usize) -> Vec<Json> {
        let mut calls = Vec::new();
        for end in [".jsonl", ".1.jsonl"] {
            if calls.len() < limit
                && let Ok(tail) = tail(&self.folder.join(format!("{name}{end}")))
            {
                let lines = tail.rsplit(|&byte| byte == b'\n').filter_map(shown);
                calls.extend(lines.take(limit - calls.len()));
            }
        }
        calls
    }
}

fn shown(line: &[u8]) -> Option<Json> {
    let call = value::read(line)?;
    let field = |key| {
        let text = string(&call, key)?;
        Some(text.chars().take(120).collect::<String>())
    };
    Some(object! {
        "time" => field("ts")?,
        "tool" => field("tool")?,
        "host" => field("host"),
        "ok" => call.get("ok").is_none_or(Value::truthy),
        "code" => field("code"),
    })
}

/// The last whole lines: one the cut splits no longer parses.
fn tail(file: &Path) -> std::io::Result<Vec<u8>> {
    let mut file = fs::File::open(file)?;
    let size = file.metadata()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(TAIL_BYTES)))?;
    let mut out = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut out)?;
    Ok(out)
}

/// A folder only the user reads.
pub fn private_folder(folder: &Path) -> std::io::Result<()> {
    if folder.is_dir() {
        return Ok(());
    }
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(folder)
}

/// ISO 8601 with milliseconds, in UTC.
pub fn timestamp(at: SystemTime) -> String {
    let since = at.duration_since(SystemTime::UNIX_EPOCH);
    let since = since.unwrap_or_default();
    let (seconds, ms) = (since.as_secs(), since.subsec_millis());
    let (hours, minutes) = (seconds / 3600 % 24, seconds / 60 % 60);
    // Howard Hinnant's civil calendar from a day count.
    let z = seconds / 86_400 + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    let second = seconds % 60;
    format!("{year:04}-{month:02}-{day:02}T{hours:02}:{minutes:02}:{second:02}.{ms:03}Z")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn call(arguments: &Json) -> Call<'_> {
        Call {
            tool: "navigate",
            arguments,
            host: Some("example.com"),
            ok: true,
            code: None,
            possible_commit: false,
            started: SystemTime::now(),
        }
    }

    #[test]
    fn redaction_keeps_structure_and_drops_content() {
        let given = value::read(
            br##"{"tabId":3,"action":"left_click","coordinate":[10,20],"ref":"ref_7","value":123456,
            "text":"my password","cookie":"sid=abc","body":"{\"token\":1}","headers":{"Authorization":"Bearer x"},
            "url":"https://example.com/reset?token=abc#frag","selector":"#secret-field","modifiers":"cmd"}"##,
        )
        .unwrap();
        assert_eq!(
            value::text(&redact(&given)),
            r#"{"action":"left_click","body":{"chars":11},"cookie":{"chars":7},"coordinate":[10,20],"headers":{"keys":1},"modifiers":"cmd","ref":"ref_7","selector":{"chars":13},"tabId":3,"text":{"chars":11},"url":"example.com","value":{"redacted":true}}"#
        );
    }

    #[test]
    fn rotation_keeps_one_older_file_and_the_tail_reads_both() {
        let folder = crate::agents::scratch::Scratch::new();
        let mut log = Log::new(folder.0.join("Actions"));
        log.max = 600;
        for tab in 0..20 {
            log.record("client-test-agent", &call(&object! { "tabId" => tab }));
        }
        for name in ["client-test-agent.jsonl", "client-test-agent.1.jsonl"] {
            assert!(fs::metadata(log.folder().join(name)).unwrap().len() <= 600);
        }
        log.record("conversation-A", &call(&object! {}));
        let shown = log.tail(&["test-agent".to_owned()]);
        assert_eq!(string(&shown, "event"), Some("agentActionLog"));
        let clients = shown.get("clients").unwrap().as_array().unwrap();
        assert_eq!(clients.len(), 1);
        assert_eq!(string(&clients[0], "name"), Some("Test Agent"));
        assert!(clients[0].get("calls").unwrap().as_array().unwrap().len() > 3);
        log.remove("client-test-agent");
        assert_eq!(fs::read_dir(log.folder()).unwrap().count(), 1);
    }

    #[test]
    fn a_time_reads_as_iso_8601() {
        let at = SystemTime::UNIX_EPOCH + Duration::from_millis(1_709_210_096_789);
        assert_eq!(timestamp(at), "2024-02-29T12:34:56.789Z");
    }
}
