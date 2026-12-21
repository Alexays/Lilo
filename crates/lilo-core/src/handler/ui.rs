use std::io::Write as _;

use lilo_store::{settings::Settings, tabs::Id};
use stitch_sdk::json::{self, Value};

mod settings;
pub use settings::layout;

pub(super) const ACTIONS: &[&str] = &[
    "sidebarResized",
    "setSidebarRail",
    "toggleSidebar",
    "toggleToolbar",
    "getSettings",
    "setSetting",
];

pub fn profile_stats(counts: &[(Id, usize)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(96);
    out.extend_from_slice(br#"{"event":"profileStats","extensionCounts":{"#);
    for (at, &(profile, count)) in counts.iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        super::tabs::write_id(&mut out, profile);
        out.push(b':');
        json::integer(&mut out, count as u64);
    }
    out.extend_from_slice(b"}}");
    out
}

pub fn sidebar_visible(settings: &Settings) -> bool {
    settings.get("sidebarVisible", |v| v != Some("false"))
}

pub fn toolbar_visible(settings: &Settings) -> bool {
    settings.get("toolbarVisible", |v| v != Some("false"))
}

/// Whether the layout has a toolbar of its own, with the page's address, that can go.
pub fn toolbar_hides(settings: &Settings) -> bool {
    matches!(layout(settings), ("left" | "top", "page"))
}

fn width(settings: &Settings) -> u16 {
    settings.get("sidebarWidth", |v| {
        v.and_then(|s| s.parse().ok())
            .filter(|w| (150..=480).contains(w))
            .unwrap_or(260)
    })
}

pub(super) fn initial(settings: &Settings) -> Vec<u8> {
    let (position, address) = layout(settings);
    let rail = settings.get("sidebarRail", |v| v == Some("true"));
    format!(r#"{{"event":"initialState","sidebarVisible":{},"sidebarWidth":{},"sidebarRail":{rail},"toolbarVisible":{},"tabPosition":"{position}","addressPlacement":"{address}","activeSpaceId":"#, sidebar_visible(settings), width(settings), toolbar_visible(settings)).into_bytes()
}

pub(super) fn run(settings: &Settings, action: &str, payload: &Value<'_>, out: &mut Vec<u8>) {
    match action {
        "sidebarResized" => {
            if let Some(w @ 150..=480) = payload.get("width").and_then(Value::as_i64) {
                settings.set("sidebarWidth", Some(&w.to_string()));
            }
        }
        "setSidebarRail" => {
            if let Some(Value::Bool(rail)) = payload.get("rail") {
                settings.set("sidebarRail", Some(if *rail { "true" } else { "false" }));
            }
        }
        "toggleSidebar" => {
            let show = !sidebar_visible(settings);
            settings.set("sidebarVisible", Some(if show { "true" } else { "false" }));
            let _ = write!(
                out,
                r#"{{"event":"sidebarVisibilityChanged","visible":{show},"width":{}}}"#,
                width(settings)
            );
        }
        "toggleToolbar" if toolbar_hides(settings) => {
            let show = !toolbar_visible(settings);
            settings.set("toolbarVisible", Some(if show { "true" } else { "false" }));
            let _ = write!(
                out,
                r#"{{"event":"toolbarVisibilityChanged","visible":{show}}}"#
            );
        }
        "toggleToolbar" => {}
        "getSettings" => {
            out.extend_from_slice(br#"{"event":"settingsLoaded","settings":{"#);
            settings.each(|key, value| {
                if out.last() != Some(&b'{') {
                    out.push(b',');
                }
                json::string(out, key);
                out.push(b':');
                json::string(out, value);
            });
            out.extend_from_slice(b"}}");
        }
        "setSetting" => settings::set(settings, payload, out),
        _ => unreachable!(),
    }
}

/// Only commands the UI may issue directly. Switching tabs also updates the mounted surface.
pub fn handles(action: &str, core_channel: bool) -> bool {
    ACTIONS.contains(&action)
        || core_channel
            && (super::tabs::SIDEBAR_ACTIONS.contains(&action)
                || matches!(
                    action,
                    "searchHistory"
                        | "getRecentHistory"
                        | "deleteHistoryEntry"
                        | "loadHistoryPage"
                        | "loadHistoryDiff"
                        | "closeHistoryPage"
                        | "deleteHistoryRows"
                        | "deleteHistorySite"
                ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_chrome_actions_reach_the_stores() {
        assert!(handles("toggleSidebar", false));
        assert!(handles("updateSpace", true));
        assert!(!handles("updateSpace", false));
        assert!(!handles("switchTab", true));
        assert!(!handles("tabs.get", true));
    }
}
