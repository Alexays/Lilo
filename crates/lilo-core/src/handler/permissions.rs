//! The profile's site permissions: the user's answer per origin and permission type, kept as `"<type> <origin>"` to
//! `"allow|deny <ms>"`, the key being the decision's id. Origins and types are trimmed and lowercased; "camera and
//! microphone" stands for both. A lookup reads memory under a read lock, with no disk work.

use std::io::{self, Write as _};

use lilo_store::settings::Settings;
use stitch_sdk::json::{self, Value};

use super::{now_ms, number, text};

fn normalized(text: &str) -> String {
    text.trim().to_lowercase()
}

/// The types `kind` names, normalized.
fn kinds(kind: &str) -> Vec<String> {
    match normalized(kind).as_str() {
        "camera and microphone" => vec!["camera".to_owned(), "microphone".to_owned()],
        one => vec![one.to_owned()],
    }
}

/// Whether `value` allows; `None` for a value of no decision.
fn allows(value: &str) -> Option<bool> {
    match value.split(' ').next()? {
        "allow" => Some(true),
        "deny" => Some(false),
        _ => None,
    }
}

/// Appends `text` lowercased.
fn push_lowercase(out: &mut String, text: &str) {
    if text.is_ascii() {
        let at = out.len();
        out.push_str(text);
        out[at..].make_ascii_lowercase();
    } else {
        out.push_str(&text.to_lowercase());
    }
}

/// Denied when one of the types is, allowed when each is, else undecided. One allocation, the key.
pub fn decision(permissions: &Settings, origin: &str, kind: &str) -> Option<bool> {
    let (origin, kind) = (origin.trim(), kind.trim());
    let kinds = if kind.eq_ignore_ascii_case("camera and microphone") {
        &["camera", "microphone"][..]
    } else {
        std::slice::from_ref(&kind)
    };
    let mut key = String::with_capacity(16 + origin.len());
    let mut all = Some(true);
    for kind in kinds {
        key.clear();
        push_lowercase(&mut key, kind);
        key.push(' ');
        push_lowercase(&mut key, origin);
        match permissions.get(&key, |value| value.and_then(allows)) {
            Some(false) => return Some(false),
            Some(true) => {}
            None => all = None,
        }
    }
    all
}

/// True for permission types whose denial or revocation must stop live WebKit capture or geolocation in Swift.
pub(crate) fn needs_swift_revoke(kind: &str) -> bool {
    let lower = normalized(kind);
    lower == "location" || lower.contains("camera") || lower.contains("microphone")
}

/// Sets `origin`/`kind` to `allow` or `deny` directly in memory and disk log.
pub(crate) fn set(permissions: &Settings, origin: &str, kind: &str, allow: bool) {
    let origin = normalized(origin);
    let decision = if allow { "allow" } else { "deny" };
    let value = format!("{decision} {}", now_ms());
    for kind in kinds(kind) {
        permissions.set(&format!("{kind} {origin}"), Some(&value));
    }
}

/// Revokes a stored decision by `"<type> <origin>"` id; returns true if removed.
pub(crate) fn revoke(permissions: &Settings, id: &str) -> bool {
    let known = permissions.get(id, |value| value.is_some());
    if known && id.contains(' ') {
        permissions.set(id, None);
        true
    } else {
        false
    }
}

/// Writes `{"event":"sitePermissionsLoaded","permissions":[...]}` (optionally filtered to one normalized `origin`).
pub(crate) fn write_state(permissions: &Settings, origin: Option<&str>, out: &mut Vec<u8>) {
    let filter = origin.map(normalized);
    out.extend_from_slice(br#"{"event":"sitePermissionsLoaded","permissions":"#);
    write_list(permissions, filter.as_deref(), out);
    out.push(b'}');
}

pub(super) fn run(
    permissions: &Settings,
    action: &str,
    payload: &Value<'_>,
    out: &mut Vec<u8>,
) -> io::Result<()> {
    match action {
        "permissions.set" => {
            set(
                permissions,
                text(payload, "origin").unwrap_or_default(),
                text(payload, "type").unwrap_or_default(),
                matches!(payload.get("allow"), Some(Value::Bool(true))),
            );
        }
        // `{"<origin>":true|false}` of the origins with a decision for `type`.
        "permissions.ofType" => {
            let prefix = format!("{} ", normalized(text(payload, "type").unwrap_or_default()));
            out.push(b'{');
            permissions.each(|key, value| {
                if let (Some(origin), Some(allow)) = (key.strip_prefix(&prefix), allows(value)) {
                    if out.len() > 1 {
                        out.push(b',');
                    }
                    json::string(out, origin);
                    out.extend_from_slice(if allow { b":true" } else { b":false" });
                }
            });
            out.push(b'}');
        }
        // `[{"id","origin","type","decision","updatedAt"}]`, latest first, `updatedAt` in seconds.
        "permissions.list" => {
            let filter = text(payload, "origin").map(normalized);
            write_list(permissions, filter.as_deref(), out);
        }
        // `{"event":"sitePermissionsLoaded","permissions":[...]}` ready for the chrome.
        "permissions.state" => write_state(permissions, text(payload, "origin"), out),
        // `{"origin","type"}` of the decision removed, or `null`.
        "permissions.revoke" => {
            let id = text(payload, "id").unwrap_or_default();
            let known = permissions.get(id, |value| value.is_some());
            match id.split_once(' ').filter(|_| known) {
                Some((kind, origin)) => {
                    permissions.set(id, None);
                    out.extend_from_slice(b"{\"origin\":");
                    json::string(out, origin);
                    out.extend_from_slice(b",\"type\":");
                    json::string(out, kind);
                    out.push(b'}');
                }
                None => out.extend_from_slice(b"null"),
            }
        }
        "permissions.clear" => {
            let mut keys = Vec::new();
            permissions.each(|key, _| keys.push(key.to_owned()));
            for key in keys {
                permissions.set(&key, None);
            }
        }
        // The app's, from an older store: `[{"origin","type","decision","updatedAt"}]`, `updatedAt` in ms.
        "permissions.import" => {
            let entries: Vec<(String, String)> = payload
                .get("permissions")
                .and_then(Value::as_array)
                .unwrap_or_default()
                .iter()
                .filter_map(|entry| {
                    let decision = text(entry, "decision").filter(|d| allows(d).is_some())?;
                    let key = format!(
                        "{} {}",
                        normalized(text(entry, "type")?),
                        normalized(text(entry, "origin")?)
                    );
                    let updated = number(entry.get("updatedAt")).unwrap_or(0);
                    Some((key, format!("{decision} {updated}")))
                })
                .collect();
            permissions.import(
                entries
                    .iter()
                    .map(|(key, value)| (key.as_str(), value.as_str())),
            )?;
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("unknown action {action}"),
            ));
        }
    }
    Ok(())
}

fn write_list(permissions: &Settings, origin_filter: Option<&str>, out: &mut Vec<u8>) {
    let mut list = Vec::new();
    permissions.each(|key, value| {
        if let (Some((_, origin)), Some((decision, updated))) =
            (key.split_once(' '), value.split_once(' '))
            && origin_filter.is_none_or(|wanted| origin == wanted)
        {
            let updated = updated.parse::<i64>().unwrap_or(0);
            list.push((updated, key.to_owned(), decision.to_owned()));
        }
    });
    list.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    out.push(b'[');
    for (at, (updated, id, decision)) in list.iter().enumerate() {
        let (kind, origin) = id.split_once(' ').unwrap_or_default();
        if at > 0 {
            out.push(b',');
        }
        out.extend_from_slice(b"{\"id\":");
        json::string(out, id);
        out.extend_from_slice(b",\"origin\":");
        json::string(out, origin);
        out.extend_from_slice(b",\"type\":");
        json::string(out, kind);
        out.extend_from_slice(b",\"decision\":");
        json::string(out, decision);
        out.extend_from_slice(b",\"updatedAt\":");
        let _ = write!(
            out,
            "{}.{:03}",
            updated.div_euclid(1000),
            updated.rem_euclid(1000)
        );
        out.push(b'}');
    }
    out.push(b']');
}

#[cfg(test)]
mod tests {
    use crate::handler::Core;

    fn call(core: &Core, action: &str, payload: &str) -> String {
        let message = format!(r#"{{"action":"{action}","payload":{payload}}}"#);
        String::from_utf8(core.handle(message.as_bytes())).unwrap()
    }

    #[test]
    fn decisions_normalize_pair_camera_with_microphone_and_survive_a_reopen() {
        let dir = std::env::temp_dir().join(format!("lilo-permissions-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let core = Core::open(&dir, |_| {}).unwrap();
        assert_eq!(core.permission("https://a.example", "camera"), None);
        let both =
            r#"{"origin":" HTTPS://A.example ","type":"Camera and Microphone","allow":true}"#;
        assert_eq!(call(&core, "permissions.set", both), "");
        assert_eq!(core.permission("https://a.example", "camera"), Some(true));
        assert_eq!(
            core.permission("https://a.example", "camera and microphone"),
            Some(true)
        );
        let deny = r#"{"origin":"https://a.example","type":"microphone","allow":false}"#;
        call(&core, "permissions.set", deny);
        assert_eq!(
            core.permission("https://a.example", "camera and microphone"),
            Some(false)
        );
        call(
            &core,
            "permissions.set",
            r#"{"origin":"https://b.example","type":"camera","allow":true}"#,
        );
        assert_eq!(
            core.permission("https://b.example", "camera and microphone"),
            None,
            "one type undecided"
        );
        assert_eq!(
            call(&core, "permissions.ofType", r#"{"type":"camera"}"#),
            r#"{"https://a.example":true,"https://b.example":true}"#
        );
        let list = call(&core, "permissions.list", "{}");
        assert_eq!(list.matches(r#""id":"#).count(), 3, "{list}");
        assert_eq!(
            call(&core, "permissions.state", "{}"),
            format!(r#"{{"event":"sitePermissionsLoaded","permissions":{list}}}"#)
        );
        assert!(
            list.contains(r#""id":"microphone https://a.example","origin":"https://a.example","type":"microphone","decision":"deny""#),
            "{list}"
        );
        let id = r#"{"id":"camera https://b.example"}"#;
        assert_eq!(
            call(&core, "permissions.revoke", id),
            r#"{"origin":"https://b.example","type":"camera"}"#
        );
        assert_eq!(call(&core, "permissions.revoke", id), "null");
        let older = r#"{"permissions":[{"origin":"https://c.example","type":"location","decision":"allow","updatedAt":1}]}"#;
        call(&core, "permissions.import", older);
        assert_eq!(
            core.permission("https://c.example", "location"),
            None,
            "an import fills only a store never written"
        );
        drop(core);

        let core = Core::open(&dir, |_| {}).unwrap();
        assert_eq!(core.permission("https://a.example", "camera"), Some(true));
        assert_eq!(core.permission("https://b.example", "camera"), None);
        call(&core, "permissions.clear", "{}");
        assert_eq!(call(&core, "permissions.list", "{}"), "[]");
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_older_stores_decisions_move_in_once_with_their_time() {
        let dir =
            std::env::temp_dir().join(format!("lilo-permissions-move-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let core = Core::open(&dir, |_| {}).unwrap();
        let older = r#"{"permissions":[{"origin":"HTTPS://C.example","type":"location","decision":"allow","updatedAt":1700000000123},{"origin":"https://d.example","type":"camera","decision":"maybe","updatedAt":1}]}"#;
        assert_eq!(call(&core, "permissions.import", older), "");
        drop(core);
        let core = Core::open(&dir, |_| {}).unwrap();
        assert_eq!(core.permission("https://c.example", "location"), Some(true));
        assert_eq!(
            call(&core, "permissions.list", "{}"),
            r#"[{"id":"location https://c.example","origin":"https://c.example","type":"location","decision":"allow","updatedAt":1700000000.123}]"#
        );
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
