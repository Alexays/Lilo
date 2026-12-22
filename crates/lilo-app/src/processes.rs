//! The Process Manager and the load card of the active page.
use super::{Host, Id, Result, Value, chrome, page, words::say};
use lilo_core::handler::{processes, tabs::format_id};
use std::fmt::Write as _;
use stitch_sdk::{Navigate, json};

/// `pageMetricsLoaded`: `times` in milliseconds since `start`, without those that did not happen in this navigation.
fn metrics(tab: Id, start: u64, times: &[(&str, u64)]) -> String {
    let mut out = format!(
        r#"{{"event":"pageMetricsLoaded","tabId":"{}""#,
        format_id(tab)
    );
    for (key, at) in times.iter().filter(|(_, at)| start > 0 && *at >= start) {
        let _ = write!(out, r#","{key}":{}"#, (at - start) as f64 / 1e6);
    }
    out.push('}');
    out
}

impl Host {
    pub(super) fn process_tab(&self, action: &str, tab: Option<Id>) -> Result<()> {
        let (message, level) = match (tab, tab.and_then(page::view)) {
            (None, _) => ("Missing tab identifier", "error"),
            (_, None) => ("No live WebView for this tab", "error"),
            (Some(_), Some(view)) if action == "reloadProcessTab" => {
                super::history::reload(view)?;
                ("Tab reloaded", "info")
            }
            (Some(tab), _) => {
                self.go_to_tab(tab)?;
                if action == "closeProcessTab" {
                    self.close_tabs([tab])?;
                }
                match page::view(tab) {
                    _ if action == "focusProcessTab" => ("", "info"),
                    None => ("Tab closed", "info"),
                    Some(_) => ("No live WebView for this tab", "error"),
                }
            }
        };
        if !message.is_empty() {
            self.process_done(action, &say(message), level);
        }
        self.list_processes()
    }

    fn process_done(&self, action: &str, message: &str, level: &str) {
        let mut out = Vec::from(*br#"{"event":"processManagerActionCompleted","action":"#);
        json::string(&mut out, action);
        out.extend_from_slice(br#","message":"#);
        json::string(&mut out, message);
        out.extend_from_slice(format!(r#","level":"{level}"}}"#).as_bytes());
        chrome::send(self.id, &out);
    }

    /// Ends a process of the list. Its tabs show the error page, which loads them again.
    pub(super) fn end_process(&self, payload: &Value<'_>) -> Result<()> {
        let id = payload.get("processId").and_then(Value::as_str);
        let id = id.unwrap_or_default();
        let pages = processes::pages(id);
        let end = || {
            for &(tab, view) in &pages {
                view.terminate()?;
                // A page of Lilo's own has no error page.
                if page::view(tab).is_none() {
                    view.navigate(Navigate::Reload)?;
                }
            }
            stitch_sdk::Result::Ok(())
        };
        let pid = id.trim_start_matches("webContent-");
        let (message, level) = if !payload.get("confirmed").is_some_and(Value::truthy) {
            (say("Termination was not confirmed"), "error")
        } else if pages.is_empty() {
            (say("Process no longer exists"), "error")
        } else if let Err(error) = end() {
            let message = say("Unable to terminate PID %@: %@").replacen("%@", pid, 1);
            (message.replacen("%@", &error.to_string(), 1), "error")
        } else {
            let message = say("Termination requested for PID %@");
            (message.replace("%@", pid), "info")
        };
        self.process_done("terminateProcess", &message, level);
        // The pages hear of it on their own.
        self.soon(|host| host.list_processes().unwrap_or_else(Self::alert))
    }

    pub(super) fn page_metrics(&self) -> Result<()> {
        if let Some((tab, view)) = self.active().zip(self.page().view()) {
            let state = view.state()?;
            let (paint, fetch) = (state.paint_timing(), state.fetch_timing());
            let times = [
                ("redirectStart", fetch.redirect_start_ns),
                ("redirectEnd", fetch.redirect_end_ns),
                ("domainLookupStart", fetch.domain_lookup_start_ns),
                ("connectEnd", fetch.connect_end_ns),
                ("requestStart", fetch.request_start_ns),
                ("firstByte", fetch.response_start_ns),
                ("downloaded", fetch.response_end_ns),
                ("firstPaint", paint.first_paint_ns),
                ("contentfulPaint", paint.first_contentful_paint_ns),
                ("domReady", paint.dom_content_loaded_ns),
                ("load", paint.load_event_ns),
            ];
            let event = metrics(tab, paint.navigation_start_ns, &times);
            chrome::send(self.id, event.as_bytes());
        }
        Ok(())
    }

    /// Sends the whole of `space`, or of the one on screen, again. A profile not opened yet stays closed: its spaces come
    /// with the switch to them.
    pub(super) fn sync_space(&self, space: Option<Id>) {
        let Some(space) = space.or_else(|| self.space()) else {
            return;
        };
        let owner = self.app.profiles.home.space_profile(space);
        for profile in self.app.profiles.opened() {
            let core = &profile.core;
            if Some(core.profile_id()) == owner
                && core.with_tabs(|tabs| tabs.space(space).is_some())
            {
                core.post_space(self.id, space, None);
            }
        }
    }
}

#[test]
fn page_metrics_loaded_leaves_out_what_did_not_happen() {
    let times = [
        ("redirectStart", 0),
        ("connectEnd", 900_000),
        ("firstByte", 3_500_000),
        ("load", 1_000_000),
    ];
    let id = format_id(2);
    assert_eq!(
        metrics(2, 1_000_000, &times),
        format!(r#"{{"event":"pageMetricsLoaded","tabId":"{id}","firstByte":2.5,"load":0}}"#)
    );
    assert!(!metrics(2, 0, &times).contains("load\""));
}
