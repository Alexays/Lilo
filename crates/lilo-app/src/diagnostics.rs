//! What a bug report needs: when each part of the launch was ready, the interface's errors, and the forms on GitHub.
use super::{
    Host, Result, Value, chrome, host, json, onboarding::version, system::completed, tabs::plain,
    web_url,
};
use std::{
    cell::RefCell,
    collections::VecDeque,
    fmt::Write as _,
    io::Write as _,
    time::{SystemTime, UNIX_EPOCH},
};
use stitch_sdk::window::Clipboard;

const MARKS: usize = 256;
const ERRORS: usize = 100;
/// The mark that ends the launch.
const READY: &str = "chromeVisualReady";

/// Times are milliseconds since 1970.
pub(super) struct Diagnostics {
    launched: f64,
    /// In time order: the interface tells of its marks after they happened.
    marks: RefCell<VecDeque<(f64, String)>>,
    errors: RefCell<VecDeque<(f64, String)>>,
}

pub(super) fn now() -> f64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.unwrap_or_default().as_secs_f64() * 1000.0
}

fn keep(list: &mut VecDeque<(f64, String)>, cap: usize, at: f64, text: &str) {
    let place = list.partition_point(|(known, _)| *known <= at);
    list.insert(place, (at, text.to_owned()));
    if list.len() > cap {
        list.pop_front();
    }
}

impl Diagnostics {
    pub fn new() -> Self {
        Self {
            launched: now(),
            marks: RefCell::default(),
            errors: RefCell::default(),
        }
    }

    fn mark(&self, event: &str, at: Option<f64>) {
        let now = now();
        let at = at.unwrap_or(now).clamp(self.launched, now);
        keep(&mut self.marks.borrow_mut(), MARKS, at, event);
    }

    /// What the interface tells of itself.
    fn hear(&self, action: &str, payload: &Value<'_>) {
        let text = |key| payload.get(key).and_then(Value::as_str).unwrap_or_default();
        let at = payload.get("at").and_then(Value::as_f64);
        match action {
            "ready" => self.mark("chromeReady", at),
            "startupMark" => self.mark(text("event"), at),
            "reportChromeError" => {
                let message = format!("{}\n{}", text("message"), text("stack"));
                keep(
                    &mut self.errors.borrow_mut(),
                    ERRORS,
                    now(),
                    message.trim_end(),
                );
            }
            _ => self.mark(action, at),
        }
    }

    /// When the interface showed, since the launch, else the last mark.
    fn boot(&self) -> Option<f64> {
        let marks = self.marks.borrow();
        let ready = marks.iter().rfind(|(_, event)| event == READY);
        ready
            .or_else(|| marks.back())
            .map(|(at, _)| at - self.launched)
    }

    /// `startupMetricsLoaded`.
    fn metrics(&self, recording: Option<f64>) -> Vec<u8> {
        let mut out = br#"{"event":"startupMetricsLoaded","summary":{"#.to_vec();
        let marks = self.marks.borrow();
        if let Some(boot) = self.boot() {
            if marks.iter().any(|(_, event)| event == READY) {
                let _ = write!(out, r#""chromeVisualReadyMilliseconds":{boot:.1},"#);
            }
            let _ = write!(out, r#""bootDurationMilliseconds":{boot:.1}"#);
        }
        out.extend_from_slice(br#"},"marks":["#);
        let mut previous = self.launched;
        for (id, (at, event)) in marks.iter().enumerate() {
            self.entry(&mut out, id, *at, "event", event);
            let _ = write!(out, r#","deltaMilliseconds":{:.1}}}"#, at - previous);
            previous = *at;
        }
        drop(marks);
        out.extend_from_slice(br#"],"traces":["#);
        for (id, (at, message)) in self.errors.borrow().iter().enumerate() {
            self.entry(&mut out, id, *at, "message", message);
            out.extend_from_slice(br#","category":"interface"}"#);
        }
        out.push(b']');
        if let Some(started) = recording {
            let _ = write!(out, r#","perfRecordingStartedAt":{started:.0}"#);
        }
        out.push(b'}');
        out
    }

    fn entry(&self, out: &mut Vec<u8>, id: usize, at: f64, key: &str, text: &str) {
        let (comma, total) = (if id > 0 { "," } else { "" }, at - self.launched);
        let _ = write!(
            out,
            r#"{comma}{{"id":"{id}","timestamp":{:.3},"totalMilliseconds":{total:.1},"{key}":"#,
            at / 1000.0
        );
        json::string(out, text);
    }

    fn report(&self) -> String {
        let mut out = format!("Lilo {} on Stitch\n", version());
        if let Some(boot) = self.boot() {
            let _ = writeln!(out, "Launch: {boot:.1} ms");
        }
        for (title, list) in [("Marks", &self.marks), ("Interface errors", &self.errors)] {
            let _ = writeln!(out, "\n{title}");
            for (at, text) in list.borrow().iter() {
                let _ = writeln!(out, "- {:.1} ms: {text}", at - self.launched);
            }
        }
        out
    }
}

/// `text` as a query's value.
fn encoded(out: &mut String, text: &str) {
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
}

/// GitHub's bug form, filled in. A `broken` page gives its origin alone: its path can be private.
fn issue(broken: Option<&str>) -> String {
    let mut out = "https://github.com/Alexays/Lilo/issues/new?template=bug_report.yml".to_owned();
    let mut fields = vec![
        ("lilo-version", version().to_owned()),
        ("webkit-version", "Stitch".to_owned()),
    ];
    if let Some((page, site)) = broken.and_then(|page| Some((page, host(page)?))) {
        let scheme = page.split("://").next().unwrap_or_default();
        fields.extend([
            ("title", format!("[Broken page] {site}")),
            ("labels", "stitch".to_owned()),
            (
                "actual",
                format!("URL: {scheme}://{site}\nEngine: Stitch\n\nWhat looks or works wrong:\n"),
            ),
        ]);
    }
    for (key, value) in fields {
        let _ = write!(out, "&{key}=");
        encoded(&mut out, &value);
    }
    out
}

impl Host {
    pub(super) fn diagnose(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let diagnostics = &self.app.diagnostics;
        match action {
            "initialStateApplied" => {
                if let Some(event) = self.app.launch.recovery() {
                    chrome::send(self.id, event);
                }
            }
            "getStartupMetrics" => {
                let recording = self.app.usage.recording();
                chrome::send(self.id, &diagnostics.metrics(recording));
            }
            "copyDiagnosticsReport" => {
                let copied = Clipboard::write(&plain(&diagnostics.report())).is_ok();
                let message = if copied {
                    "Diagnostics report copied"
                } else {
                    "Unable to copy diagnostics report"
                };
                completed(self.id, action, message, copied);
            }
            "reportIssue" => self.new_tab(&issue(None), false)?,
            "reportBrokenPage" => {
                if let Some(page) = self.reportable() {
                    self.new_tab(&issue(Some(&page)), false)?;
                }
            }
            "unlockDeveloperTools" => {
                let settings = &self.app.profiles.home.settings;
                settings.set("developerToolsUnlocked", Some("true"));
                self.app.refresh_menus()?;
            }
            _ => diagnostics.hear(action, payload),
        }
        Ok(())
    }

    /// The address of the active tab's page, when it is one of the web.
    pub(super) fn reportable(&self) -> Option<String> {
        let id = self.active()?;
        let url = self.core().with_tabs(|tabs| {
            let url = tabs.node(id)?.tab()?.get(super::Field::Url)?;
            Some(url.to_owned())
        })?;
        (web_url(&url) && host(&url).is_some()).then_some(url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_metrics_loaded_lists_marks_in_time_order_and_errors() {
        let diagnostics = Diagnostics {
            launched: now() - 1000.0,
            ..Diagnostics::new()
        };
        let launched = diagnostics.launched;
        let hear = |action, payload: &str| diagnostics.hear(action, &json::parse(payload).unwrap());
        let at = |event, ms: f64| {
            let at = launched + ms;
            hear(
                "startupMark",
                &format!(r#"{{"event":"{event}","at":{at}}}"#),
            );
        };
        at("late", 40.0);
        at(READY, 30.0);
        at("early", -5.0);
        hear("reportChromeError", r#"{"message":"a \"quoted\" error"}"#);
        let event = json::parse(&diagnostics.metrics(Some(1500.0)))
            .unwrap()
            .into_owned();
        let list = |key| event.get(key).and_then(Value::as_array).unwrap();
        let marks: Vec<_> = list("marks")
            .iter()
            .map(|mark| {
                let ms = |key| mark.get(key).and_then(Value::as_f64).unwrap().round();
                let event = mark.get("event").and_then(Value::as_str).unwrap();
                (event, ms("totalMilliseconds"), ms("deltaMilliseconds"))
            })
            .collect();
        assert_eq!(
            marks,
            [
                ("early", 0.0, 0.0),
                (READY, 30.0, 30.0),
                ("late", 40.0, 10.0)
            ]
        );
        assert_eq!(list("traces").len(), 1);
        let recording = event.get("perfRecordingStartedAt");
        assert_eq!(recording.and_then(Value::as_f64), Some(1500.0));
        let summary = event.get("summary").unwrap();
        let boot = summary
            .get("bootDurationMilliseconds")
            .and_then(Value::as_f64);
        assert_eq!(boot.map(f64::round), Some(30.0));
        let report = diagnostics.report();
        assert!(report.contains("chromeVisualReady") && report.contains("quoted"));
        for _ in 0..300 {
            hear("ready", "{}");
        }
        assert_eq!(diagnostics.marks.borrow().len(), MARKS);
    }

    #[test]
    fn a_broken_pages_report_holds_its_origin_and_not_its_path() {
        let url = issue(Some("https://user@shop.example:8443/cart?token=1"));
        assert!(
            url.contains("title=%5BBroken%20page%5D%20shop.example"),
            "{url}"
        );
        assert!(
            url.contains("URL%3A%20https%3A%2F%2Fshop.example%0A"),
            "{url}"
        );
        assert!(!url.contains("cart") && !url.contains("token") && !url.contains("user"));
        assert!(!issue(None).contains("labels"));
    }
}
