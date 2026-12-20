use std::io::Write as _;

use lilo_store::settings::Settings;
use stitch_sdk::json::{self, Value};

use super::text;

pub(super) const ACTIONS: &[&str] = &[
    "sidebarResized",
    "setSidebarRail",
    "toggleSidebar",
    "getSettings",
    "setSetting",
];

fn visible(settings: &Settings) -> bool {
    settings.get("sidebarVisible", |v| v != Some("false"))
}

fn width(settings: &Settings) -> u16 {
    settings.get("sidebarWidth", |v| {
        v.and_then(|s| s.parse().ok())
            .filter(|w| (150..=480).contains(w))
            .unwrap_or(260)
    })
}

pub(super) fn initial(settings: &Settings) -> Vec<u8> {
    let rail = settings.get("sidebarRail", |v| v == Some("true"));
    format!(r#"{{"event":"initialState","sidebarVisible":{},"sidebarWidth":{},"sidebarRail":{rail},"activeSpaceId":"#, visible(settings), width(settings)).into_bytes()
}

pub(super) fn run(settings: &Settings, action: &str, payload: &Value<'_>, out: &mut Vec<u8>) {
    match action {
        "sidebarResized" => {
            if let Some(w) = payload
                .get("width")
                .and_then(Value::as_i64)
                .filter(|w| (150..=480).contains(w))
            {
                settings.set("sidebarWidth", Some(&w.to_string()));
            }
        }
        "setSidebarRail" => {
            if let Some(Value::Bool(rail)) = payload.get("rail") {
                settings.set("sidebarRail", Some(if *rail { "true" } else { "false" }));
            }
        }
        "toggleSidebar" => {
            let show = !visible(settings);
            settings.set("sidebarVisible", Some(if show { "true" } else { "false" }));
            let _ = write!(
                out,
                r#"{{"event":"sidebarVisibilityChanged","visible":{show},"width":{}}}"#,
                width(settings)
            );
        }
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
        "setSetting" => {
            if let (Some(key), Some(value)) = (text(payload, "key"), text(payload, "value"))
                && !settings.get(key, |old| old == Some(value))
            {
                settings.set(key, Some(value));
                crate::session::changed(settings, key);
            }
        }
        _ => unreachable!(),
    }
}

/// Only commands the UI may issue directly. Switching tabs also updates the mounted surface.
pub fn handles(action: &str, core_channel: bool) -> bool {
    ACTIONS.contains(&action)
        || core_channel
            && action != "switchTab"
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
