//! The tools an agent sees, named and shaped like Claude in Chrome's so agents need nothing new. Those of a tab act on
//! its page here; the tabs, the profiles and what Lilo says of itself are the app's.
mod computer;
pub mod flows;
mod network;
mod recording;
mod run;
use super::{
    Answer, Content, ToolError,
    page::{self, ANSWER, Go, Page},
    server::{Action, Call, Desk},
    value::{self, Json, ToJson as _, string},
};
use crate::object;
pub use recording::Recordings;
pub use run::{batch, program};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, atomic::Ordering},
    time::{Duration, Instant, SystemTime},
};
use stitch_sdk::json::Value;

pub fn definitions() -> &'static Json {
    static DEFINITIONS: OnceLock<Json> = OnceLock::new();
    DEFINITIONS.get_or_init(|| {
        value::read(include_bytes!("tools/definitions.json")).expect("the definitions are JSON")
    })
}

pub fn known(name: &str) -> bool {
    let tools = definitions().as_array().unwrap_or_default();
    tools.iter().any(|tool| string(tool, "name") == Some(name))
}

/// A call on a tab's page.
#[derive(Clone, Copy)]
pub struct Work<'a> {
    pub call: &'a Call,
    pub page: &'a Arc<Page>,
    pub desk: &'a dyn Desk,
    /// Its requests carry the user's cookies: it may act for them.
    pub personal: bool,
}

impl std::fmt::Debug for Work<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Work").field(self.call).finish()
    }
}

/// The arguments named by `keys`, as given.
fn pick(arguments: &Json, keys: &[(&str, &str)]) -> Json {
    let given = |(from, to): &(&str, &str)| {
        let value = arguments.get(from).filter(|v| !matches!(v, Value::Null))?;
        Some(((*to).to_owned().into(), value.clone()))
    };
    Json::Object(keys.iter().filter_map(given).collect())
}

/// Numbers agents give, some as strings.
fn number(arguments: &Json, key: &str) -> Option<f64> {
    let value = arguments.get(key)?;
    let value = value.as_f64().or_else(|| value.as_str()?.parse().ok());
    value.filter(|value| value.is_finite())
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to a count"
)]
fn count(arguments: &Json, key: &str, default: usize, most: usize) -> usize {
    number(arguments, key).map_or(default, |n| n.clamp(0., most as f64) as usize)
}

fn joined(lines: &[String], none: &str) -> Answer {
    Content::text(if lines.is_empty() {
        none.to_owned()
    } else {
        lines.join("\n")
    })
}

impl Work<'_> {
    /// The answer of a tool of a tab's page.
    pub fn run(&self) -> Answer {
        let (call, page, arguments) = (self.call, self.page, &self.call.arguments);
        match call.tool.as_str() {
            "navigate" => self.navigate(),
            "computer" => self.computer(),
            "javascript_tool" => {
                let limit = call.number("timeout").unwrap_or(55.).clamp(1., 600.);
                let code = call.text("text").unwrap_or_default();
                Content::text(page.console(code, Duration::from_secs_f64(limit))?)
            }
            "read_console_messages" => {
                let pattern = call.text("pattern").unwrap_or_default().to_lowercase();
                let errors = call.flag("onlyErrors");
                let notes = page.notes();
                let wanted = |(level, text): &&(String, String)| {
                    (!errors || level == "error") && text.to_lowercase().contains(&pattern)
                };
                let lines = notes.console.iter().filter(wanted);
                let mut lines: Vec<_> = lines
                    .map(|(level, text)| format!("[{level}] {text}"))
                    .collect();
                drop(notes);
                let extra = lines
                    .len()
                    .saturating_sub(count(arguments, "limit", 50, 200));
                lines.drain(..extra);
                joined(&lines, "No console messages")
            }
            "read_page" => {
                let mut options = pick(
                    arguments,
                    &[
                        ("ref_id", "refId"),
                        ("depth", "depth"),
                        ("max_chars", "maxChars"),
                        ("viewport", "viewport"),
                    ],
                );
                value::set(&mut options, "filter", call.text("filter").unwrap_or("all"));
                Content::text(page.text("readPage", &options)?)
            }
            "find" => {
                let query = call.text("query").unwrap_or_default();
                let found = page.run("find", &object! { "query" => query }, ANSWER)?;
                let found = found.as_array().unwrap_or_default();
                let found = found.iter().filter_map(Value::as_str).map(str::to_owned);
                let found: Vec<_> = found.collect();
                joined(&found, &format!("No element matches \"{query}\""))
            }
            "get_page_text" => {
                let most = arguments
                    .get("max_chars")
                    .cloned()
                    .unwrap_or(Json::Int(50_000));
                Content::text(page.text("text", &object! { "maxChars" => most })?)
            }
            "form_input" => {
                let value = arguments.get("value").cloned().unwrap_or_else(|| "".json());
                let set =
                    object! { "ref" => call.text("ref").unwrap_or_default(), "value" => value };
                self.with_delta(|| page.text("setValue", &set))
            }
            "wait_for" => self.wait_for(),
            "performance" => self.performance(),
            "devtools_command" => {
                let method = call.text("method").filter(|method| !method.is_empty());
                let method = method.ok_or_else(|| {
                    ToolError::new("method is required: a command of the Chrome DevTools Protocol")
                })?;
                if let Some(domain) = method.strip_suffix(".enable") {
                    page.notes().domains.insert(domain.to_owned());
                }
                let params = arguments.get("params").cloned();
                let params = params.unwrap_or_else(|| object! {});
                Content::text(value::text(&page.ask(method, params)?))
            }
            "devtools_events" => {
                let prefix = format!("{{\"method\":\"{}", call.text("prefix").unwrap_or_default());
                let mut notes = page.notes();
                let events = notes
                    .events
                    .iter()
                    .filter(|event| event.starts_with(&prefix));
                let mut lines: Vec<_> = events.cloned().collect();
                if call.flag("clear") {
                    notes.events.clear();
                }
                drop(notes);
                let extra = lines
                    .len()
                    .saturating_sub(count(arguments, "limit", 50, 1000));
                lines.drain(..extra);
                joined(&lines, "No events")
            }
            "resize_window" => {
                let side = |key| number(arguments, key).filter(|n| (100. ..=16384.).contains(n));
                let (Some(width), Some(height)) = (side("width"), side("height")) else {
                    return Err(ToolError::new("width and height go from 100 to 16384"));
                };
                // The page's own viewport, shown or not: the window keeps its size.
                let (width, height) = (page::rounded(width), page::rounded(height));
                let mut notes = page.notes();
                notes
                    .emulation
                    .retain(|(key, _)| key != "width" && key != "height");
                notes.emulation.push(("width".to_owned(), width.json()));
                notes.emulation.push(("height".to_owned(), height.json()));
                drop(notes);
                page.emulate()?;
                Content::text(format!("Resized the viewport to {width}x{height}"))
            }
            "fetch" => self.fetch(),
            "file_upload" => self.upload(),
            "upload_image" => self.upload_image(),
            "emulate" => self.emulate(),
            "read_network_requests" => self.requests(),
            "network_response" => self.responses(),
            "network_mock" => self.mock(),
            "cookies" => self.cookies(),
            tool => Err(ToolError::new(format!("Unknown tool: {tool}"))),
        }
    }

    /// Notes that the call may change the site from here on.
    fn sends(&self) {
        self.call.sent.store(true, Ordering::Release);
    }

    /// What `act` says, with what it changed on the page: its new address and its structure's delta.
    fn with_delta(&self, act: impl FnOnce() -> Result<String, ToolError>) -> Answer {
        let nothing = object! {};
        let _ = self.page.text("snapshot", &nothing);
        let before = self.page.state()?.url;
        let mut said = act()?;
        self.tell_delta(&mut said, &before);
        Content::text(said)
    }

    fn tell_delta(&self, said: &mut String, before: &str) {
        let mut changed = false;
        if let Ok(state) = self.page.state()
            && state.url != before
        {
            said.push_str("\nThe page is now at ");
            said.push_str(&state.url);
            changed = true;
        }
        if let Ok(delta) = self.page.text("delta", &object! {})
            && !delta.is_empty()
        {
            said.push('\n');
            said.push_str(&delta);
            changed = true;
        }
        if !changed {
            said.push_str("\nNo page changes");
        }
    }

    fn navigate(&self) -> Answer {
        let target = self.call.text("url").unwrap_or_default().trim();
        let before = self.page.state()?.url;
        // The network log has the document's own request only once this is answered.
        let _ = self.page.ask("Network.enable", object! {});
        let asked = destination(target)?;
        self.page.go(asked.clone())?;
        let settled = self.page.settle(self.call.deadline);
        self.call.check()?;
        let state = self.page.state()?;
        let mut said = format!("Navigated to {} - {}", state.url, state.title);
        if !state.failure.is_empty() {
            said.push_str("\nThe load failed: ");
            said.push_str(&state.failure);
        }
        if !settled {
            said.push_str("\nNote: the page was still loading or changing 5 s after its load: wait_for what you need before acting on it");
        }
        let same = |url: &String| url.trim_end_matches('/') == before.trim_end_matches('/');
        let stays = asked == Go::Reload || matches!(&asked, Go::Load(url) if same(url));
        if state.url == before && !stays {
            said.push_str(
                "\nWarning: the URL did not change, the tab still shows the page it showed before",
            );
        }
        // The engine's own timings of the document's navigation, from its start.
        let timings = "(() => {
          const n = performance.getEntriesByType('navigation')[0], p = performance.getEntriesByName('first-contentful-paint')[0]
          return n ? [n.requestStart, n.responseStart, p ? p.startTime : 0, n.loadEventEnd] : null
        })()";
        if let Ok(timings) = self.page.evaluate(timings, ANSWER)
            && let Some(timings) = timings.as_array().filter(|t| t.len() == 4)
        {
            let at = |step: usize| timings[step].as_f64().unwrap_or_default();
            let names = ["request", "response", "first contentful paint", "load"];
            let shown = names.iter().enumerate().map(|(step, name)| {
                // A request made as the navigation starts reads 0, its time once a response came.
                if at(step) > 0. || (step == 0 && at(1) > 0.) {
                    format!("{name} {} ms", page::rounded(at(step)))
                } else {
                    format!("{name} -")
                }
            });
            let shown: Vec<_> = shown.collect();
            said.push_str("\nTimings from the navigation's start: ");
            said.push_str(&shown.join(", "));
        }
        let body = r"/json|^text\/plain/.test(document.contentType) ? document.body?.innerText.slice(0, 50000) ?? null : null";
        if let Ok(Value::String(body)) = self.page.evaluate(body, ANSWER) {
            said.push_str("\n\n");
            said.push_str(&body);
        }
        Content::text(said)
    }

    /// The page's own check for a text, selector or role, the tab's address for a url.
    fn wait_for(&self) -> Answer {
        let call = self.call;
        let given = |key| call.text(key).filter(|text| !text.is_empty());
        let (selector, role, name) = (given("selector"), given("role"), given("name"));
        let (text, url) = (given("text"), given("url"));
        let state = call.text("state").unwrap_or("visible");
        let named = [text, selector, role, url].iter().flatten().count();
        let wrong = if named != 1 {
            "one of text, selector, role or url is required"
        } else if !matches!(state, "visible" | "hidden" | "enabled") {
            "state is visible, hidden or enabled"
        } else if state == "enabled" && selector.is_none() && role.is_none() {
            "enabled needs a selector or a role"
        } else if url.is_some() && state != "visible" {
            "url takes no state"
        } else if name.is_some() && role.is_none() {
            "name needs a role"
        } else {
            ""
        };
        if !wrong.is_empty() {
            return Err(ToolError::new(wrong));
        }
        let seconds = call.number("timeout").unwrap_or(10.).clamp(0., 50.);
        let limit = Duration::from_secs_f64(seconds);
        if let Some(pattern) = url {
            let start = Instant::now();
            // The page's script dies with its document: the tab's address is read, only while the call waits.
            loop {
                call.check()?;
                let shown = self.page.state()?.url;
                if matches(pattern, &shown) {
                    let took = start.elapsed().as_millis();
                    return Content::text(format!("The URL is {shown} after {took} ms"));
                }
                if start.elapsed() >= limit {
                    let error = format!("The URL is still {shown} after {seconds} s");
                    return Err(ToolError::new(error));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        let keys = ["text", "selector", "role", "name"].map(|key| (key, key));
        let mut options = pick(&call.arguments, &keys);
        value::set(&mut options, "state", state);
        value::set(&mut options, "timeoutMs", seconds * 1000.);
        let seen = self
            .page
            .run("waitFor", &options, limit + Duration::from_secs(5))?;
        if let Some(seen) = seen.as_str() {
            return Content::text(seen);
        }
        let what = match (selector, role, name) {
            (Some(selector), ..) => selector.to_owned(),
            (_, Some(role), Some(name)) => format!("{role} \"{name}\""),
            (_, Some(role), None) => role.to_owned(),
            _ => format!("\"{}\"", text.unwrap_or_default()),
        };
        let goal = match state {
            "hidden" => "still shows",
            "enabled" => "is still missing or disabled",
            _ => "does not show",
        };
        Err(ToolError::new(format!("{what} {goal} after {seconds} s")))
    }

    fn performance(&self) -> Answer {
        let page = self.page;
        match self.call.text("action") {
            Some("metrics") => {
                let script = concat!("(async () => {", include_str!("tools/metrics.js"), "})()");
                let mut measured = page.evaluate(script, ANSWER)?;
                let heap = page.ask("Runtime.getHeapUsage", object! {})?;
                let megabytes = |key| {
                    let bytes = heap.get(key).and_then(Value::as_f64)?;
                    Some((bytes / 104_857.6).round() / 10.)
                };
                if let (Some(used), Some(total)) = (megabytes("usedSize"), megabytes("totalSize")) {
                    let heap = object! { "used" => used, "total" => total };
                    value::set(&mut measured, "javaScriptHeapMB", heap);
                }
                Content::text(value::text(&measured))
            }
            Some("start") => {
                if page.notes().profiling {
                    let error = "A profile is already recording: stop it first";
                    return Err(ToolError::new(error));
                }
                page.ask("Profiler.enable", object! {})?;
                page.ask("Profiler.start", object! {})?;
                page.notes().profiling = true;
                Content::text("Recording the page's JavaScript: act, then stop")
            }
            Some("stop") => {
                if !std::mem::take(&mut page.notes().profiling) {
                    let error = "No profile is recording: start one first";
                    return Err(ToolError::new(error));
                }
                let mut reply = page.call("Profiler.stop", object! {}, Duration::from_mins(1))?;
                let _ = page.ask("Profiler.disable", object! {});
                let profile = page::take(&mut reply, "profile");
                let file = save(value::text(&profile).as_bytes(), "profile", "cpuprofile")?;
                Content::text(format!(
                    "Saved the CPU profile to {}\n{}",
                    file.display(),
                    profile_summary(&profile)
                ))
            }
            _ => Err(ToolError::new("performance takes metrics, start or stop")),
        }
    }

    /// Every field is checked before any applies; the session keeps what is set, which ends with it.
    fn emulate(&self) -> Answer {
        let arguments = &self.call.arguments;
        let mut state = if self.call.flag("reset") {
            Vec::new()
        } else {
            self.page.notes().emulation.clone()
        };
        let media = page::MEDIA
            .iter()
            .map(|(field, _, values)| (*field, &values[..]));
        let fields = [
            ("userAgent", &[][..]),
            ("deviceScaleFactor", &[]),
            ("media", &["print", "screen"]),
        ];
        for (field, values) in fields.into_iter().chain(media) {
            let Some(given) = arguments.get(field) else {
                continue;
            };
            state.retain(|(known, _)| known != field);
            if matches!(given, Value::Null) {
                continue;
            }
            if !values.is_empty() && !given.as_str().is_some_and(|text| values.contains(&text)) {
                let values = values.join(", ");
                return Err(ToolError::new(format!(
                    "{field} is one of {values} or null"
                )));
            }
            if field == "userAgent" && given.as_str().is_none() {
                return Err(ToolError::new("userAgent is a string or null"));
            }
            if field == "deviceScaleFactor" {
                match given.as_f64().filter(|scale| (0. ..=10.).contains(scale)) {
                    Some(0.) => continue,
                    Some(_) => {}
                    None => {
                        return Err(ToolError::new(
                            "deviceScaleFactor goes from 0 (the screen's) to 10",
                        ));
                    }
                }
            }
            state.push((field.to_owned(), given.clone()));
        }
        state.sort_by(|(a, _), (b, _)| a.cmp(b));
        self.page.notes().emulation.clone_from(&state);
        self.page.emulate()?;
        if state.is_empty() {
            return Content::text("No emulation");
        }
        let state = state.into_iter().map(|(key, value)| (key.into(), value));
        Content::text(value::text(&Json::Object(state.collect())))
    }

    /// Asks the user before a page receives one of their files, whatever the settings: an agent could otherwise hand any
    /// file it can name to any site. Its links are resolved first.
    fn approve_file(&self, path: &str) -> Result<PathBuf, ToolError> {
        let file =
            fs::canonicalize(path).map_err(|_| ToolError::new(format!("No file at {path}")))?;
        let action = Action {
            kind: "upload",
            label: file.display().to_string(),
            sensitive: true,
        };
        self.desk.approve(self.call, &action)?;
        Ok(file)
    }

    fn file(&self, path: &str, name: Option<&str>) -> Result<Json, ToolError> {
        let file = self.approve_file(path)?;
        let bytes = fs::read(&file).map_err(|_| ToolError::new(format!("Cannot read {path}")))?;
        let own = file.file_name().unwrap_or_default().to_string_lossy();
        let name = name.unwrap_or(&own);
        let (mime, data) = (page::mime_of(name), page::base64(&bytes));
        Ok(object! { "name" => name, "type" => mime, "base64" => data })
    }

    /// The element or point that takes the files.
    fn drop_files(&self, files: Vec<Json>, input: bool) -> Answer {
        let mut target = if let Some(named) = self.call.text("ref") {
            object! { "ref" => named }
        } else {
            let (x, y) = computer::coordinate(&self.call.arguments, "coordinate")
                .ok_or_else(|| ToolError::new("ref or coordinate is required"))?;
            object! { "x" => x, "y" => y }
        };
        value::set(&mut target, "files", files);
        if input {
            value::set(&mut target, "input", true);
        }
        self.with_delta(|| self.page.text("dropFile", &target))
    }

    fn upload(&self) -> Answer {
        let paths = self.call.arguments.get("paths").and_then(Value::as_array);
        let paths: Vec<_> = paths
            .unwrap_or_default()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        if paths.is_empty() {
            return Err(ToolError::new("paths is required"));
        }
        if let Some(missing) = paths.iter().find(|path| !Path::new(path).exists()) {
            return Err(ToolError::new(format!("No file at {missing}")));
        }
        let files = paths.iter().map(|path| self.file(path, None));
        let files = files.collect::<Result<Vec<_>, _>>()?;
        self.drop_files(files, true)
    }

    fn upload_image(&self) -> Answer {
        if let Some(id) = self.call.text("imageId") {
            return Err(ToolError::new(format!("No screenshot {id}")));
        }
        let path = self
            .call
            .text("path")
            .filter(|path| Path::new(path).exists());
        let path = path.ok_or_else(|| ToolError::new("Pass imageId or a readable path"))?;
        let file = self.file(path, self.call.text("filename"))?;
        self.drop_files(vec![file], false)
    }
}

/// The page an agent names, or the way through the tab's history.
fn destination(target: &str) -> Result<Go, ToolError> {
    Ok(match target {
        "back" => Go::Back,
        "forward" => Go::Forward,
        "reload" => Go::Reload,
        _ => {
            let starts = |starts: &[&str]| starts.iter().any(|start| target.starts_with(start));
            let scheme = target.contains("://") || starts(&["about:", "data:"]);
            if target.is_empty() || target.contains(char::is_whitespace) && !scheme {
                return Err(ToolError::new(format!("Invalid URL: {target}")));
            }
            let start = if scheme {
                ""
            } else if starts(&["localhost", "127.0.0.1", "[::1]"]) {
                "http://"
            } else {
                "https://"
            };
            Go::Load(format!("{start}{target}"))
        }
    })
}

/// Whether `url` fits a pattern of `*`s, or holds one without any.
pub fn matches(pattern: &str, url: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(last) = parts.next_back() else {
        return url.contains(first);
    };
    let Some(mut rest) = url.strip_prefix(first) else {
        return false;
    };
    for part in parts {
        let Some(at) = rest.find(part) else {
            return false;
        };
        rest = &rest[at + part.len()..];
    }
    rest.ends_with(last)
}

/// Writes a file for the agent, which reads it as soon as it is named: a day later it only takes room.
fn save(contents: &[u8], prefix: &str, end: &str) -> Result<PathBuf, ToolError> {
    let write = || {
        let folder = std::env::temp_dir().join("lilo-agent");
        super::log::private_folder(&folder)?;
        let day = Duration::from_hours(24);
        for entry in fs::read_dir(&folder)?.flatten() {
            let modified = entry.metadata().and_then(|file| file.modified());
            if modified.is_ok_and(|at| at.elapsed().is_ok_and(|age| age > day)) {
                let _ = fs::remove_file(entry.path());
            }
        }
        let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        let since = since.unwrap_or_default().as_millis();
        let file = folder.join(format!("{prefix}-{since}.{end}"));
        fs::write(&file, contents)?;
        Ok::<_, std::io::Error>(file)
    };
    write().map_err(|error| ToolError::new(error.to_string()))
}

/// The profile's 20 functions of most self time, and its time by script.
fn profile_summary(profile: &Json) -> String {
    let list = |key| {
        profile
            .get(key)
            .and_then(Value::as_array)
            .unwrap_or_default()
    };
    // A sample's time is the gap to the next one.
    let gaps = list("timeDeltas").iter().skip(1).filter_map(Value::as_i64);
    let samples = list("samples").iter().filter_map(Value::as_i64);
    let mut own: BTreeMap<i64, i64> = BTreeMap::new();
    for (node, gap) in samples.zip(gaps) {
        *own.entry(node).or_default() += gap;
    }
    let (mut functions, mut scripts) = (BTreeMap::new(), BTreeMap::new());
    for node in list("nodes") {
        let id = node.get("id").and_then(Value::as_i64);
        let time = id.and_then(|id| own.get(&id).copied());
        let (Some(time), Some(frame)) = (time, node.get("callFrame")) else {
            continue;
        };
        let given = |key| string(frame, key).filter(|text| !text.is_empty());
        let function = given("functionName").unwrap_or("(anonymous)");
        let script = given("url").unwrap_or("(no script)");
        let line = frame
            .get("lineNumber")
            .and_then(Value::as_i64)
            .unwrap_or(-1)
            + 1;
        let place = if line > 0 {
            format!("{function} {script}:{line}")
        } else {
            format!("{function} {script}")
        };
        *functions.entry(place).or_insert(0) += time;
        *scripts.entry(script.to_owned()).or_insert(0) += time;
    }
    let ms = |micros: i64| format!("{:.1} ms", micros as f64 / 1000.);
    let mut lines = vec![format!(
        "Sampled {}, self time by function:",
        ms(own.values().sum())
    )];
    let mut most = |times: BTreeMap<String, i64>, limit: usize| {
        let mut times: Vec<_> = times.into_iter().collect();
        times.sort_by_key(|(_, time)| std::cmp::Reverse(*time));
        times.truncate(limit);
        lines.extend(
            times
                .iter()
                .map(|(name, time)| format!("  {}  {name}", ms(*time))),
        );
        lines.push("By script:".to_owned());
    };
    most(functions, 20);
    most(scripts, 10);
    lines.pop();
    lines.join("\n")
}

#[cfg(test)]
mod tests;
