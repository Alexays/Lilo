//! The Process Manager and the load card of the active page.
use super::{Host, Id, Result, chrome, page, words::say};
use lilo_core::handler::{processes, tabs::format_id};
use std::{fmt::Write as _, sync::Arc};
use stitch_sdk::json;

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
    pub(super) fn list_processes(&self) {
        let cores = self.app.profiles.opened();
        let cores: Vec<_> = cores.iter().map(|p| Arc::clone(&p.core)).collect();
        chrome::send(self.id, &processes::snapshot(&cores));
    }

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
            let mut out = Vec::from(*br#"{"event":"processManagerActionCompleted","action":"#);
            json::string(&mut out, action);
            out.extend_from_slice(br#","message":"#);
            json::string(&mut out, &say(message));
            out.extend_from_slice(format!(r#","level":"{level}"}}"#).as_bytes());
            chrome::send(self.id, &out);
        }
        self.list_processes();
        Ok(())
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
