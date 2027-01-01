//! The memory and processor time Lilo's processes use: for the Process Manager, a tab's card, and a recording.
//! Nothing is measured until one of them asks.
use super::{
    App, Host, Id, Rc, Result, WindowApp, addons, chrome, diagnostics::now, page,
    system::completed, tools::stamp,
};
use lilo_core::handler::{processes, tabs::format_id};
use std::{
    cell::RefCell,
    collections::HashMap,
    fmt::Write as _,
    time::{Duration, Instant},
};
use stitch_sdk::{EngineProcess, ProcessRole, window::Shell};

/// A share of the processor is one over the time since the last reading, which tells little once older.
const STALE: Duration = Duration::from_secs(10);
/// How long a first reading waits for its second.
const SHORT: Duration = Duration::from_millis(200);
const TICK: Duration = Duration::from_millis(500);
/// A recording left alone stops there.
const LONGEST: Duration = Duration::from_mins(10);

/// When a process was read, and the processor time it had spent.
type Reading = (Instant, Duration);

struct Recording {
    /// Milliseconds since 1970.
    started: f64,
    since: Instant,
    /// The process, how long after the start, and what it used.
    samples: Vec<(u32, Duration, processes::Usage)>,
    /// What each process of the engine last ran.
    roles: HashMap<u32, ProcessRole>,
}

#[derive(Default)]
pub(super) struct Usage {
    last: RefCell<HashMap<u32, Reading>>,
    recording: RefCell<Option<Recording>>,
}

/// The percent of a core spent between two readings.
fn share(before: Reading, after: Reading) -> Option<f64> {
    let time = after.0.checked_duration_since(before.0)?.as_secs_f64();
    let spent = after.1.checked_sub(before.1)?.as_secs_f64();
    (time > 0.0).then_some(spent / time * 100.0)
}

fn recording_changed(started: Option<f64>) -> String {
    let started = started.map_or_else(|| "null".to_owned(), |at| format!("{at:.0}"));
    format!(r#"{{"event":"perfRecordingChanged","startedAt":{started}}}"#)
}

/// What a process is called in a trace.
const fn named(role: ProcessRole) -> &'static str {
    match role {
        ProcessRole::Page => "page",
        ProcessRole::Cached => "cached page",
        ProcessRole::Frame => "frame",
        ProcessRole::Extension => "extension",
        ProcessRole::Worker => "worker",
        ProcessRole::Spare => "spare",
        ProcessRole::Rtc => "calls",
        ProcessRole::Gpu => "graphics",
        ProcessRole::Media => "media",
    }
}

/// The samples as a Chrome trace, which ui.perfetto.dev opens. Processes are numbered from 1, Lilo's own: the real
/// numbers mean nothing elsewhere.
fn trace(recording: &Recording, version: &str) -> String {
    let mut out = format!(
        r#"{{"displayTimeUnit":"ms","metadata":{{"startedAt":{:.0},"liloVersion":"{version}"}},"traceEvents":["#,
        recording.started
    );
    let mut known: Vec<u32> = Vec::new();
    for (pid, at, (bytes, cpu)) in &recording.samples {
        let number = known.iter().position(|known| known == pid);
        let number = 1 + number.unwrap_or_else(|| {
            known.push(*pid);
            let number = known.len();
            let name = recording.roles.get(pid).map_or_else(
                || "Lilo".to_owned(),
                |&role| format!("{} {}", named(role), number - 1),
            );
            let comma = if number == 1 { "" } else { "," };
            let _ = write!(
                out,
                r#"{comma}{{"ph":"M","name":"process_name","pid":{number},"tid":0,"ts":0,"args":{{"name":"{name}"}}}}"#
            );
            number - 1
        });
        let megabytes = *bytes as f64 / 1_048_576.0;
        for (name, value) in [("memory MB", Some(megabytes)), ("cpu %", *cpu)] {
            if let Some(value) = value {
                let _ = write!(
                    out,
                    r#",{{"ph":"C","name":"{name}","pid":{number},"tid":0,"ts":{},"args":{{"value":{value:.1}}}}}"#,
                    at.as_micros()
                );
            }
        }
    }
    out.push_str("]}");
    out
}

impl Usage {
    /// What process `pid` uses, with its share of the processor since the last reading.
    fn read(&self, pid: u32) -> Option<processes::Usage> {
        let used = Shell::process_usage(pid)?;
        let after = (Instant::now(), used.cpu);
        let mut last = self.last.borrow_mut();
        last.retain(|_, before| after.0.duration_since(before.0) < STALE);
        let before = last.insert(pid, after);
        drop(last);
        Some((
            used.footprint,
            before.and_then(|before| share(before, after)),
        ))
    }

    /// Reads the processes a session has at the tick `at` of the recording begun at `since`, each once a tick: sessions
    /// share some.
    fn sample(&self, since: Instant, at: Duration, found: &[EngineProcess]) {
        let mut recording = self.recording.borrow_mut();
        let Some(running) = recording.as_mut().filter(|r| r.since == since) else {
            return;
        };
        for process in found {
            running.roles.insert(process.pid, process.role);
            let mut tick = running.samples.iter().rev().take_while(|s| s.1 == at);
            if tick.any(|sample| sample.0 == process.pid) {
                continue;
            }
            if let Some(used) = self.read(process.pid) {
                running.samples.push((process.pid, at, used));
            }
        }
    }

    pub fn recording(&self) -> Option<f64> {
        self.recording.borrow().as_ref().map(|r| r.started)
    }
}

impl App {
    /// Starts a performance recording, or ends the one under way.
    pub fn toggle_recording(self: &Rc<Self>) -> Result<()> {
        if self.usage.recording.borrow().is_some() {
            self.end_recording();
            return Ok(());
        }
        let (started, since) = (now(), Instant::now());
        self.usage.recording.replace(Some(Recording {
            started,
            since,
            samples: Vec::new(),
            roles: HashMap::new(),
        }));
        chrome::broadcast(recording_changed(Some(started)).as_bytes());
        self.sample(since)
    }

    /// Reads Lilo's process, has each session tell its own, and comes back for the next time, while the recording begun at `since` runs.
    fn sample(self: &Rc<Self>, since: Instant) -> Result<()> {
        let mut recording = self.usage.recording.borrow_mut();
        let Some(running) = recording.as_mut().filter(|r| r.since == since) else {
            return Ok(());
        };
        let at = since.elapsed();
        let own = std::process::id();
        if let Some(used) = self.usage.read(own) {
            running.samples.push((own, at, used));
        }
        drop(recording);
        for profile in self.profiles.opened() {
            let private = self.profiles.privates(&profile).into_iter();
            for space in std::iter::once(None).chain(private.map(|(space, _)| Some(space))) {
                // A session about to end or deferred during migration has no process to tell.
                if let Ok(session) = self.profiles.session(&profile, space) {
                    let _ = session.processes(move |found| {
                        WindowApp::post(move || {
                            if let (Some(app), Ok(found)) = (addons::app(), found) {
                                app.usage.sample(since, at, &found);
                            }
                        });
                    });
                }
            }
        }
        if at > LONGEST {
            self.end_recording();
            return Ok(());
        }
        let app = Rc::downgrade(self);
        WindowApp::after(TICK, move || {
            if let Some(app) = app.upgrade() {
                app.sample(since).unwrap_or_else(Host::alert);
            }
        })?;
        Ok(())
    }

    fn end_recording(&self) {
        let Some(recording) = self.usage.recording.take() else {
            return;
        };
        chrome::broadcast(recording_changed(None).as_bytes());
        let Some(front) = self.front() else { return };
        let folder = front.core().downloads_folder(None);
        let folder = folder.or_else(|| Some(std::env::home_dir()?.join("Downloads")));
        let saved = folder.is_some_and(|folder| {
            let path = folder.join(format!(
                "Lilo-perf-{}.json",
                stamp(Duration::from_secs_f64(recording.started / 1000.0).as_secs())
            ));
            let written = std::fs::write(&path, trace(&recording, crate::onboarding::version()));
            written.is_ok() && Shell::reveal(&path).is_ok()
        });
        let message = if saved {
            "Performance recording saved to Downloads"
        } else {
            "Unable to save the performance recording"
        };
        completed(front.id, "togglePerfRecording", message, saved);
    }
}

impl Host {
    /// Runs `work` here in a moment, if the window is still open.
    pub(super) fn soon(&self, work: impl FnOnce(&Self) + 'static) -> Result<()> {
        let (app, id) = (Rc::downgrade(&self.app), self.id);
        WindowApp::after(SHORT, move || {
            let windows = app.upgrade().map_or_default(|app| app.windows());
            if let Some(host) = windows.iter().find(|host| host.id == id) {
                work(host);
            }
        })?;
        Ok(())
    }

    /// `processSnapshotUpdated`, sent again in a moment when a process had no earlier reading.
    pub(super) fn list_processes(&self) -> Result<()> {
        let list = |host: &Self| {
            let profiles = host.app.profiles.opened();
            let cores: Vec<_> = profiles
                .iter()
                .map(|p| std::sync::Arc::clone(&p.core))
                .collect();
            let mut first = false;
            let event = processes::snapshot(&cores, |pid| {
                let used = host.app.usage.read(pid)?;
                first |= used.1.is_none();
                Some(used)
            });
            chrome::send(host.id, &event);
            first
        };
        if list(self) {
            self.soon(move |host| {
                list(host);
            })?;
        }
        Ok(())
    }

    /// `tabMemoryUpdated` for the card of a tab: its page's process, shared evenly between the tabs it runs.
    pub(super) fn tell_usage(&self, tab: Id) -> Result<()> {
        let measure = move |host: &Self| {
            let state = page::view(tab)?.state().ok()?;
            let pid = u32::try_from(state.helper_pid()).ok()?;
            let sharing = processes::pids().get(&pid).copied()?;
            let (bytes, cpu) = host.app.usage.read(pid)?;
            let Some(cpu) = cpu else { return Some(false) };
            chrome::send(host.id, memory_updated(tab, bytes, cpu, sharing).as_bytes());
            Some(true)
        };
        if measure(self) == Some(false) {
            self.soon(move |host| {
                measure(host);
            })?;
        }
        Ok(())
    }
}

fn memory_updated(tab: Id, bytes: u64, cpu: f64, sharing: u32) -> String {
    let (id, bytes) = (format_id(tab), bytes / u64::from(sharing));
    let cpu = cpu / f64::from(sharing);
    format!(
        r#"{{"event":"tabMemoryUpdated","tabId":"{id}","bytes":{bytes},"cpuPercent":{cpu:.1}}}"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Value, json};

    #[test]
    fn a_share_of_the_processor_is_one_over_two_readings() {
        let at = Instant::now();
        let read = |after: u64, spent: u64| {
            (
                at + Duration::from_millis(after),
                Duration::from_millis(spent),
            )
        };
        assert_eq!(share(read(0, 100), read(200, 150)), Some(25.0));
        assert_eq!(share(read(0, 100), read(0, 100)), None);
        // Another process has the number now.
        assert_eq!(share(read(0, 100), read(200, 50)), None);
    }

    #[test]
    fn tab_memory_updated_shares_a_process_between_its_tabs() {
        let event = memory_updated(2, 1000, 30.0, 4);
        let event = json::parse(&event).unwrap();
        let number = |key| event.get(key).and_then(Value::as_f64);
        assert_eq!(number("bytes"), Some(250.0));
        assert_eq!(number("cpuPercent"), Some(7.5));
        assert_eq!(
            event.get("tabId").and_then(Value::as_str),
            Some(&*format_id(2))
        );
    }

    #[test]
    fn a_recording_reads_a_process_two_sessions_share_once_a_tick() {
        let usage = Usage::default();
        let since = Instant::now();
        usage.recording.replace(Some(Recording {
            started: 0.0,
            since,
            samples: Vec::new(),
            roles: HashMap::new(),
        }));
        // The test's own process is one that can be read.
        let found = |role| {
            [EngineProcess {
                pid: std::process::id(),
                role,
                view: None,
            }]
        };
        let ticks = [0, 0, 500].map(Duration::from_millis);
        for at in ticks {
            usage.sample(since, at, &found(ProcessRole::Spare));
        }
        usage.sample(since, ticks[2], &found(ProcessRole::Page));
        let late = since + Duration::from_secs(1);
        usage.sample(late, ticks[2], &found(ProcessRole::Page));
        let recording = usage.recording.take().unwrap();
        assert_eq!(recording.samples.len(), 2);
        assert_eq!(
            recording.roles.into_values().collect::<Vec<_>>(),
            [ProcessRole::Page]
        );
    }

    #[test]
    fn perf_recording_changed_then_a_trace_that_names_each_process_once() {
        assert!(recording_changed(None).ends_with(r#""startedAt":null}"#));
        assert!(recording_changed(Some(1500.0)).ends_with(r#""startedAt":1500}"#));
        let sample = |pid, at, cpu| (pid, Duration::from_millis(at), (2_097_152, cpu));
        let recording = Recording {
            started: 1500.0,
            since: Instant::now(),
            samples: vec![
                sample(70, 0, None),
                sample(90, 1, None),
                sample(70, 500, Some(12.0)),
                sample(91, 501, None),
                sample(70, 1000, Some(12.0)),
            ],
            roles: HashMap::from([(90, ProcessRole::Page), (91, ProcessRole::Gpu)]),
        };
        let trace = trace(&recording, "1.2");
        let trace = json::parse(&trace).unwrap();
        let events = trace.get("traceEvents").and_then(Value::as_array).unwrap();
        let text =
            |event: &Value<'_>, key| event.get(key).and_then(Value::as_str).unwrap().to_owned();
        let names: Vec<_> = events
            .iter()
            .filter(|event| text(event, "ph") == "M")
            .map(|event| text(event.get("args").unwrap(), "name"))
            .collect();
        assert_eq!(names, ["Lilo", "page 1", "graphics 2"]);
        let last = events.last().unwrap();
        assert_eq!(text(last, "name"), "cpu %");
        assert_eq!(last.get("ts").and_then(Value::as_f64), Some(1_000_000.0));
        assert_eq!(last.get("pid").and_then(Value::as_f64), Some(1.0));
    }
}
