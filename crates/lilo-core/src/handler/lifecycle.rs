//! Read-only inspection of tab protections in sidebar order.

use std::collections::{HashMap, HashSet};

use lilo_store::settings::Settings;
use lilo_store::tabs::{Field, Id, Section, Tabs};
use stitch_sdk::json::{self, Value};

use super::now_ms;
use super::permissions;
use super::runtime::{GracePeriods, Overlay};
use super::tabs::{ids, parse_id, write_id};

fn f64_field(value: &Value<'_>, key: &str) -> Option<f64> {
    value.get(key)?.as_f64().filter(|n| n.is_finite())
}

fn id_time_map(value: &Value<'_>, key: &str) -> HashMap<Id, f64> {
    value
        .get(key)
        .and_then(Value::as_object)
        .map(|entries| {
            entries
                .iter()
                .filter_map(|(k, v)| Some((parse_id(k)?, v.as_f64().filter(|n| n.is_finite())?)))
                .collect()
        })
        .unwrap_or_default()
}

fn parse_grace(payload: &Value<'_>) -> GracePeriods {
    let default = GracePeriods::default();
    GracePeriods {
        audio_ms: f64_field(payload, "audioGraceMs").unwrap_or(default.audio_ms),
        capture_ms: f64_field(payload, "captureGraceMs").unwrap_or(default.capture_ms),
        restoration_ms: f64_field(payload, "restorationGraceMs").unwrap_or(default.restoration_ms),
        card_pause_ms: f64_field(payload, "cardPauseGraceMs").unwrap_or(default.card_pause_ms),
    }
}

fn parse_now(payload: &Value<'_>) -> f64 {
    f64_field(payload, "now").unwrap_or_else(|| now_ms() as f64)
}

/// Formats a URL's origin as `PermissionOriginKey` does: `scheme://host` when port is absent or the scheme's default
/// (80/http, 443/https), `scheme://host:port` otherwise; None for URLs without a host (`about:`, `data:`, ...).
fn permission_origin_key(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if scheme.is_empty() {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    let hostport = authority.rsplit_once('@').map_or(authority, |(_, hp)| hp);
    if hostport.is_empty() {
        return None;
    }
    let (host, port) = if hostport.starts_with('[') {
        let close = hostport.find(']')?;
        let host = &hostport[..=close];
        let port = hostport[close + 1..]
            .strip_prefix(':')
            .and_then(|p| p.parse::<u16>().ok());
        (host, port)
    } else if let Some((h, p)) = hostport.rsplit_once(':') {
        (h, p.parse::<u16>().ok())
    } else {
        (hostport, None)
    };
    if host.is_empty() {
        return None;
    }
    let default_port = match scheme.to_ascii_lowercase().as_str() {
        "http" => Some(80),
        "https" => Some(443),
        _ => None,
    };
    match port.filter(|&p| p != 0 && Some(p) != default_port) {
        Some(p) => Some(format!("{scheme}://{host}:{p}")),
        None => Some(format!("{scheme}://{host}")),
    }
}

pub(super) fn inspect(
    tabs: &Tabs,
    runtime: &Overlay,
    permissions: &Settings,
    payload: &Value<'_>,
    out: &mut Vec<u8>,
) {
    let now = parse_now(payload);
    let grace = parse_grace(payload);
    let restoring = id_time_map(payload, "restoring");
    let only: HashSet<_> = ids(payload, "tabs").into_iter().collect();
    out.push(b'[');
    for (at, space) in ids(payload, "spaces").into_iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        let info = tabs.space(space);
        let private = info.is_some_and(|s| s.props.private);
        out.extend_from_slice(br#"{"space":"#);
        write_id(out, space);
        out.extend_from_slice(br#","lastActive":"#);
        match info.and_then(|s| s.history().next()) {
            Some(id) => write_id(out, *id),
            None => out.extend_from_slice(b"null"),
        }
        out.extend_from_slice(br#","tabs":["#);
        let mut first = true;
        tabs.walk(space, |id, node, _| {
            let Some(tab) = node.tab().filter(|_| only.contains(&id)) else {
                return;
            };
            let pinned = node.section == Section::Pinned;
            let (freeze, discard, idle, last) = runtime.lifecycle_flags(
                id,
                tab.get(Field::NeverSleep).is_some(),
                pinned,
                restoring.get(&id).copied(),
                now,
                &grace,
            );
            let notifications = !private
                && tab
                    .get(Field::Url)
                    .and_then(permission_origin_key)
                    .is_some_and(|origin| {
                        permissions::decision(permissions, &origin, "notifications") == Some(true)
                    });
            if !first {
                out.push(b',');
            }
            first = false;
            out.extend_from_slice(br#"{"id":"#);
            write_id(out, id);
            for (name, flag) in [
                ("isClosed", tab.closed()),
                ("isPinned", pinned),
                ("freezeProtected", freeze),
                ("discardProtected", discard),
                ("idleDiscardProtected", idle),
                ("allowsNotifications", notifications),
            ] {
                out.push(b',');
                json::string(out, name);
                out.extend_from_slice(if flag { b":true" } else { b":false" });
            }
            if last > 0.0 {
                out.extend_from_slice(br#","lastActiveAt":"#);
                json::number(out, last);
            }
            out.push(b'}');
        });
        out.extend_from_slice(b"]}");
    }
    out.push(b']');
}

#[cfg(test)]
mod tests {
    use crate::handler::Core;
    use stitch_sdk::json;

    #[test]
    fn capture_grace_includes_its_last_millisecond() {
        let dir = std::env::temp_dir().join(format!("lilo-capture-grace-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let core = Core::open(&dir, |_| {}).unwrap();
        let space = "11111111-1111-1111-1111-111111111101";
        let tab = "22222222-2222-2222-2222-222222222201";
        let call = |action: &str, payload: &str| {
            core.handle(format!(r#"{{"action":"{action}","payload":{payload}}}"#).as_bytes())
        };
        assert_eq!(
            call("tabs.lifecycle", r#"{"mode":"inactiveTrim"}"#),
            br#"{"error":"unknown action tabs.lifecycle"}"#,
        );
        call("spaces.put", &format!(r#"{{"id":"{space}"}}"#));
        call(
            "tabs.create",
            &format!(
                r#"{{"space":"{space}","tab":{{"id":"{tab}","url":"https://example.com/"}}}}"#
            ),
        );
        call(
            "tabs.runtime",
            &format!(r#"{{"tab":"{tab}","lastCaptureStoppedAt":1000000}}"#),
        );
        for (now, protected) in [(1_030_000, true), (1_030_001, false)] {
            let reply = call(
                "tabs.lifecycle",
                &format!(r#"{{"now":{now},"spaces":["{space}"],"tabs":["{tab}"]}}"#),
            );
            let result = json::parse(&reply).unwrap();
            let row = &result.as_array().unwrap()[0]
                .get("tabs")
                .unwrap()
                .as_array()
                .unwrap()[0];
            for key in [
                "freezeProtected",
                "discardProtected",
                "idleDiscardProtected",
            ] {
                assert_eq!(row.get(key).unwrap().truthy(), protected, "{key} at {now}");
            }
        }
        drop(core);
        lilo_store::drain();
        std::fs::remove_dir_all(dir).unwrap();
    }
}
