//! `chrome.system`, `power` and `idle`: what the machine has, whether it may sleep, and whether its user is there.
use super::{Answer, App, Caller, NULL, Value, Who, answer_reply, extensions, object, string};
use lilo_core::outside::outside;
use std::{
    cell::{Cell, RefCell},
    collections::hash_map::RandomState,
    hash::BuildHasher as _,
    time::Duration,
};
use stitch_sdk::window::{Disk, KeepAwake, Machine, MachineChange, MachineWatch, Rect, WindowApp};

/// Chrome's default and least interval before its user is idle, in seconds.
const IDLE: u64 = 60;
const LEAST_IDLE: u64 = 15;
/// The events only a watch of the machine tells.
const WATCHED: [&str; 4] = [
    "system.display.onDisplayChanged",
    "system.storage.onAttached",
    "system.storage.onDetached",
    "tts.onVoicesChanged",
];

#[derive(Default)]
pub struct State {
    awake: RefCell<Vec<(Who, KeepAwake)>>,
    /// The interval of each extension that set one, in seconds.
    intervals: RefCell<Vec<(Who, u64)>>,
    /// What each extension that listens was last told; the first look tells nothing.
    told: RefCell<Vec<(Who, &'static str)>>,
    /// Whether the user left the machine.
    away: Cell<bool>,
    /// Which wait for the next look is the last one asked for.
    look: Cell<u64>,
    watch: RefCell<Option<MachineWatch>>,
    /// The removable volumes extensions know of.
    disks: RefCell<Vec<Disk>>,
    /// Gives a volume the id extensions know it by, another at each launch.
    ids: RandomState,
}

impl State {
    fn interval(&self, who: &Who) -> u64 {
        let intervals = self.intervals.borrow();
        let own = intervals.iter().find(|(known, _)| known == who);
        own.map_or(IDLE, |(_, seconds)| *seconds)
    }
}

fn seconds(value: Option<&Value<'_>>) -> Option<u64> {
    let seconds = Duration::try_from_secs_f64(value?.as_f64()?);
    Some(seconds.map_or(IDLE, |time| time.as_secs().max(LEAST_IDLE)))
}

fn state(away: bool, interval: u64) -> &'static str {
    if away {
        "locked"
    } else if outside().idle_time().as_secs() >= interval {
        "idle"
    } else {
        "active"
    }
}

/// A count as JavaScript has it.
#[expect(clippy::cast_precision_loss, reason = "a JavaScript number")]
const fn count(value: u64) -> Value<'static> {
    Value::Number(value as f64)
}

fn volume(ids: &RandomState, disk: &Disk) -> Value<'static> {
    let kind = if disk.removable { "removable" } else { "fixed" };
    object(vec![
        ("id", string(&format!("{:016x}", ids.hash_one(&disk.id)))),
        ("name", string(&disk.name)),
        ("type", string(kind)),
        ("capacity", count(disk.capacity)),
    ])
}

fn processor() -> Value<'static> {
    let times = Machine::processor_times();
    let usage = times.iter().map(|time| {
        let usage = object(vec![
            ("user", count(time.user)),
            ("kernel", count(time.kernel)),
            ("idle", count(time.idle)),
            ("total", count(time.user + time.kernel + time.idle)),
        ]);
        object(vec![("usage", usage)])
    });
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        arch => arch,
    };
    object(vec![
        ("numOfProcessors", count(times.len() as u64)),
        ("archName", string(arch)),
        ("modelName", string(&Machine::processor_model())),
        ("features", Value::Array(Vec::new())),
        ("processors", Value::Array(usage.collect())),
        ("temperatures", Value::Array(Vec::new())),
    ])
}

fn screens() -> Value<'static> {
    let whole = |sides: [(&'static str, f64); 4]| {
        #[expect(clippy::cast_possible_truncation, reason = "screen geometry in points")]
        object(
            sides
                .map(|(side, at)| (side, Value::Int(at.round() as i32)))
                .into(),
        )
    };
    let bounds = |rect: Rect| {
        whole([
            ("left", rect.x),
            ("top", rect.y),
            ("width", rect.width),
            ("height", rect.height),
        ])
    };
    let screens = Machine::screens().into_iter().enumerate();
    let screens = screens.map(|(at, screen)| {
        object(vec![
            ("id", string(&screen.id.to_string())),
            ("name", string("")),
            ("mirroringSourceId", string("")),
            ("mirroringDestinationIds", Value::Array(Vec::new())),
            ("isPrimary", Value::Bool(at == 0)),
            ("isInternal", Value::Bool(screen.internal)),
            ("isEnabled", Value::Bool(true)),
            ("activeState", string("active")),
            ("isUnified", Value::Bool(false)),
            ("dpiX", Value::Int(0)),
            ("dpiY", Value::Int(0)),
            ("rotation", Value::Int(screen.rotation.into())),
            ("bounds", bounds(screen.bounds)),
            (
                "overscan",
                whole([("left", 0.), ("top", 0.), ("right", 0.), ("bottom", 0.)]),
            ),
            ("workArea", bounds(screen.work_area)),
            ("modes", Value::Array(Vec::new())),
            ("hasTouchSupport", Value::Bool(false)),
            ("hasAccelerometerSupport", Value::Bool(false)),
            ("availableDisplayZoomFactors", Value::Array(Vec::new())),
            ("displayZoomFactor", Value::Int(0)),
        ])
    });
    Value::Array(screens.collect())
}

impl Caller<'_> {
    pub(super) fn machine(&self, method: &str, args: &[Value<'_>], reply: u64) -> Answer {
        let held = &self.app.addons.held.machine;
        let who = self.who();
        let answer = match method {
            "system.cpu.getInfo" => processor(),
            "system.display.getInfo" => screens(),
            "system.memory.getInfo" => {
                let memory = Machine::memory();
                object(vec![
                    ("capacity", count(memory.capacity)),
                    ("availableCapacity", count(memory.available)),
                ])
            }
            "system.storage.getInfo" => {
                let ids = held.ids.clone();
                // A drive may have to wake first.
                std::thread::spawn(move || {
                    let disks = Machine::disks();
                    let disks = disks.iter().map(|disk| volume(&ids, disk)).collect();
                    answer_reply(reply, true, &Value::Array(disks).to_string());
                });
                return Ok(None);
            }
            "power.requestKeepAwake" | "power.releaseKeepAwake" => {
                let level = args.first().and_then(Value::as_str);
                let hold = (method == "power.requestKeepAwake").then(|| {
                    let reason = "An extension keeps the machine awake";
                    outside().keep_awake(reason, level == Some("display"))
                });
                let mut awake = held.awake.borrow_mut();
                awake.retain(|(known, _)| *known != who);
                awake.extend(hold.map(|hold| (who, hold)));
                return Ok(Some(NULL.into()));
            }
            "idle.queryState" => {
                let interval = seconds(args.first()).unwrap_or_else(|| held.interval(&who));
                string(state(held.away.get(), interval))
            }
            "idle.setDetectionInterval" => {
                let interval = seconds(args.first()).unwrap_or(IDLE);
                let mut intervals = held.intervals.borrow_mut();
                intervals.retain(|(known, _)| *known != who);
                intervals.push((who, interval));
                drop(intervals);
                self.app.look_idle();
                return Ok(Some(NULL.into()));
            }
            _ => return Err(format!("{method} is not available")),
        };
        Ok(Some(answer.to_string()))
    }
}

impl App {
    pub fn note_away(&self, away: bool) {
        self.addons.held.machine.away.set(away);
        self.look_idle();
    }

    /// Tells the extensions that listen whether the user is there, and looks again when that may change: once the
    /// shortest interval left ran out, or soon, then less and less, while the user is idle. Away, `note_away` tells.
    pub(super) fn look_idle(&self) {
        let held = &self.addons.held.machine;
        let look = held.look.get() + 1;
        held.look.set(look);
        let away = held.away.get();
        let idle = outside().idle_time().as_secs();
        let mut next = None;
        let mut now = Vec::new();
        for who in self.listeners("idle.onStateChanged") {
            let interval = held.interval(&who);
            let state = state(away, interval);
            let wait = match idle.checked_sub(interval) {
                Some(since) => since.clamp(1, 10),
                None => interval - idle,
            };
            next = Some(next.map_or(wait, |next: u64| next.min(wait)));
            let told = held.told.borrow();
            let told = told.iter().find(|(known, _)| *known == who);
            if told.is_some_and(|(_, told)| *told != state) {
                let args = format!(r#"["{state}"]"#);
                extensions::send_event(who.0, &who.1, "idle.onStateChanged", &args);
            }
            now.push((who, state));
        }
        held.told.replace(now);
        if let Some(next) = next.filter(|_| !away) {
            let _ = WindowApp::after(Duration::from_secs(next), move || {
                if let Some(app) = super::app()
                    && app.addons.held.machine.look.get() == look
                {
                    app.look_idle();
                }
            });
        }
    }

    /// Watches the machine while an extension listens to what only that tells.
    pub(super) fn watch_machine(&self) {
        let held = &self.addons.held.machine;
        let wanted = WATCHED
            .iter()
            .any(|event| !self.listeners(event).is_empty());
        if wanted == held.watch.borrow().is_some() {
            return;
        }
        let watch = wanted.then(|| {
            Machine::on_change(|change| {
                if let Some(app) = super::app() {
                    app.machine_changed(change, true);
                }
            })
        });
        held.watch.replace(watch);
        if wanted {
            self.machine_changed(MachineChange::Disks, false);
        }
    }

    fn machine_changed(&self, change: MachineChange, tell: bool) {
        let event = match change {
            MachineChange::Screens => "system.display.onDisplayChanged",
            MachineChange::Voices => "tts.onVoicesChanged",
            MachineChange::Disks => {
                std::thread::spawn(move || {
                    let disks = Machine::disks();
                    WindowApp::post(move || {
                        if let Some(app) = super::app() {
                            app.disks_changed(disks, tell);
                        }
                    });
                });
                return;
            }
        };
        self.tell_listeners(event, "[]");
    }

    /// Chrome tells of removable volumes alone.
    fn disks_changed(&self, mut disks: Vec<Disk>, tell: bool) {
        let held = &self.addons.held.machine;
        disks.retain(|disk| disk.removable);
        let before = held.disks.replace(disks.clone());
        if !tell {
            return;
        }
        let missing = |disk: &&Disk, from: &[Disk]| from.iter().all(|known| known.id != disk.id);
        for disk in disks.iter().filter(|disk| missing(disk, &before)) {
            let args = Value::Array(vec![volume(&held.ids, disk)]);
            self.tell_listeners("system.storage.onAttached", &args.to_string());
        }
        for disk in before.iter().filter(|disk| missing(disk, &disks)) {
            let id = volume(&held.ids, disk).get("id").cloned();
            let args = Value::Array(id.into_iter().collect());
            self.tell_listeners("system.storage.onDetached", &args.to_string());
        }
    }

    /// Lets go of what stopped extensions held.
    pub(super) fn release_machine(&self, runs: impl Fn(&Who) -> bool) {
        let held = &self.addons.held.machine;
        held.awake.borrow_mut().retain(|(who, _)| runs(who));
        held.intervals.borrow_mut().retain(|(who, _)| runs(who));
        self.watch_machine();
    }
}
