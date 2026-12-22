//! The profile's site permissions: the user's answer per origin and permission type, kept as `"<type> <origin>"` to
//! `"allow|deny <ms>"`, the key being the decision's id. Origins and types are trimmed and lowercased; "camera and
//! microphone" stands for both. A lookup reads memory under a read lock, with no disk work.

use std::io::Write as _;
use std::sync::Arc;

use lilo_store::{settings::Settings, tabs::Id};
use stitch_sdk::{
    ProfileHandle,
    json::{self, Value},
};

use super::{now_ms, tabs::format_id, text};
use crate::chrome::permission;

impl super::Core {
    fn decisions(&self, private: Option<Id>) -> Option<(ProfileHandle, Arc<Settings>)> {
        let Some(space) = private else {
            return Some((self.profile(None)?, Arc::clone(&self.permissions)));
        };
        self.privates()
            .get(&space)
            .map(|p| (p.profile, Arc::clone(&p.permissions)))
    }

    pub fn remember_permission(&self, private: Option<Id>, origin: &str, kind: &str, allow: bool) {
        let Some((profile, permissions)) = self.decisions(private) else {
            return;
        };
        let origin = normalized(origin);
        let decision = if allow { "allow" } else { "deny" };
        let value = format!("{decision} {}", now_ms());
        for kind in kinds(&normalized(kind)) {
            let key = format!("{kind} {origin}");
            permissions.set(&key, Some(&value));
            permission::changed(profile, &origin, kind, Some(allow));
        }
    }

    /// The site of `tab`, at `url`, may open windows on its own.
    pub fn allow_popups(&self, tab: Id, private: Option<Id>, url: &str) {
        let Some(origin) = origin(url) else { return };
        self.remember_permission(private, origin, "popups", true);
        self.block_popup(tab, false);
    }

    pub fn may_open_windows(&self, private: Option<Id>, url: &str) -> bool {
        origin(url).and_then(|origin| self.permission_in(private, origin, "popups")) == Some(true)
    }

    /// Marks whether the page of `tab` had a window refused, for the interface to offer it.
    pub fn block_popup(&self, tab: Id, blocked: bool) {
        let shown = Value::Object(vec![
            ("tab".into(), Value::String(format_id(tab).into())),
            ("hasBlockedPopup".into(), Value::Bool(blocked)),
        ]);
        self.update_runtime("tabs.runtime", &shown);
    }

    fn revoke(&self, private: Option<Id>, id: &str) {
        if let Some((kind, origin)) = id.split_once(' ')
            && let Some((profile, permissions)) = self.decisions(private)
            && permissions.get(id, |value| value.is_some())
        {
            permissions.set(id, None);
            permission::changed(profile, origin, kind, None);
        }
    }

    pub fn clear_permissions(&self) {
        let mut keys = Vec::new();
        self.permissions.each(|key, _| keys.push(key.to_owned()));
        for key in keys {
            self.revoke(None, &key);
        }
    }

    pub fn site_permissions(
        &self,
        private: Option<Id>,
        action: &str,
        payload: &Value<'_>,
    ) -> Vec<u8> {
        match action {
            "setSitePermission" => {
                if let (Some(origin), Some(kind), Some(Value::Bool(allow))) = (
                    text(payload, "origin"),
                    text(payload, "type"),
                    payload.get("allow"),
                ) {
                    self.remember_permission(private, origin, kind, *allow);
                }
            }
            "revokeSitePermission" => {
                if let Some(id) = text(payload, "id") {
                    self.revoke(private, id);
                }
            }
            _ => {}
        }
        let mut out = br#"{"event":"sitePermissionsLoaded","permissions":"#.to_vec();
        match self.decisions(private) {
            Some((_, permissions)) => write_list(&permissions, &mut out),
            None => out.extend_from_slice(b"[]"),
        }
        out.push(b'}');
        out
    }
}

/// The origin of a web page's address as Stitch spells it, without a default port.
fn origin(url: &str) -> Option<&str> {
    let start = url.find("://")? + 3;
    let end = url[start..].find(['/', '?', '#']);
    let origin = &url[..end.map_or(url.len(), |end| start + end)];
    let web = url.starts_with("https://") || url.starts_with("http://");
    (web && origin.len() > start && !origin.contains('@')).then_some(origin)
}

fn normalized(text: &str) -> String {
    text.trim().to_lowercase()
}

fn kinds(kind: &str) -> impl Iterator<Item = &str> {
    let pair = kind.eq_ignore_ascii_case("camera and microphone");
    std::iter::once(if pair { "camera" } else { kind }).chain(pair.then_some("microphone"))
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
    let mut key = String::with_capacity(16 + origin.len());
    let mut all = Some(true);
    for kind in kinds(kind) {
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

fn write_list(permissions: &Settings, out: &mut Vec<u8>) {
    let mut list = Vec::new();
    permissions.each(|key, value| {
        if let Some((decision, updated)) = value.split_once(' ')
            && key.contains(' ')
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

    fn older(core: &Core, dir: &std::path::Path) {
        let db = lilo_store::sqlite::Db::open(&dir.join("old.db"), true).unwrap();
        db.exec("CREATE TABLE sitePermissions (origin TEXT, type TEXT, decision TEXT, updatedAt DATETIME);
        INSERT INTO sitePermissions VALUES ('HTTPS://C.example','location','allow','2023-11-14 22:13:20.123'),
        ('https://d.example','camera','maybe','2023-11-14 22:13:20.123');").unwrap();
        core.permissions_in(&db).unwrap();
    }

    fn entries(core: &Core) -> String {
        let mut out = Vec::new();
        super::write_list(&core.permissions, &mut out);
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn decisions_normalize_pair_camera_with_microphone_and_survive_a_reopen() {
        let dir = std::env::temp_dir().join(format!("lilo-permissions-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let core = Core::open(&dir, |_| {}).unwrap();
        assert_eq!(core.permission("https://a.example", "camera"), None);
        let ui = |action, payload: &str| {
            String::from_utf8(core.site_permissions(
                None,
                action,
                &stitch_sdk::json::parse(payload).unwrap(),
            ))
            .unwrap()
        };
        let both =
            r#"{"origin":" HTTPS://A.example ","type":"Camera and Microphone","allow":true}"#;
        ui("setSitePermission", both);
        assert_eq!(core.permission("https://a.example", "camera"), Some(true));
        assert_eq!(
            core.permission("https://a.example", "camera and microphone"),
            Some(true)
        );
        let deny = r#"{"origin":"https://a.example","type":"microphone","allow":false}"#;
        ui("setSitePermission", deny);
        assert_eq!(
            core.permission("https://a.example", "camera and microphone"),
            Some(false)
        );
        core.remember_permission(None, "https://b.example", "camera", true);
        assert_eq!(
            core.permission("https://b.example", "camera and microphone"),
            None,
            "one type undecided"
        );
        assert_eq!(core.permission("https://b.example", "camera"), Some(true));
        let list = entries(&core);
        assert_eq!(list.matches(r#""id":"#).count(), 3, "{list}");
        assert_eq!(
            ui("getSitePermissions", "{}"),
            format!(r#"{{"event":"sitePermissionsLoaded","permissions":{list}}}"#)
        );
        assert!(
            list.contains(r#""id":"microphone https://a.example","origin":"https://a.example","type":"microphone","decision":"deny""#),
            "{list}"
        );
        let id = r#"{"id":"camera https://b.example"}"#;
        let after = ui("revokeSitePermission", id);
        assert!(!after.contains("https://b.example"));
        assert_eq!(ui("revokeSitePermission", id), after);
        older(&core, &dir);
        assert_eq!(
            core.permission("https://c.example", "location"),
            None,
            "an import fills only a store never written"
        );
        drop(core);

        let core = Core::open(&dir, |_| {}).unwrap();
        assert_eq!(core.permission("https://a.example", "camera"), Some(true));
        assert_eq!(core.permission("https://b.example", "camera"), None);
        core.clear_permissions();
        assert_eq!(entries(&core), "[]");
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn allowed_popups_are_the_sites_and_a_private_space_keeps_its_own() {
        let dir =
            std::env::temp_dir().join(format!("lilo-permissions-popups-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let core = Core::open(&dir, |_| {}).unwrap();
        core.allow_popups(1, None, "https://a.example:8443/path?q#f");
        for url in ["about:blank", "https://", "https://user@b.example/"] {
            core.allow_popups(1, None, url);
        }
        let origin = "https://a.example:8443";
        assert_eq!(core.permission(origin, "popups"), Some(true));
        assert_eq!(entries(&core).matches(r#""id":"#).count(), 1);
        assert!(core.may_open_windows(None, "https://a.example:8443/other"));
        assert!(!core.may_open_windows(None, "https://a.example/"));
        core.open_private(9, stitch_sdk::ProfileHandle::from_raw(0));
        core.allow_popups(1, Some(9), "http://c.example");
        let private = |origin| core.permission_in(Some(9), origin, "popups");
        assert_eq!(private("http://c.example"), Some(true));
        assert_eq!(private(origin), None, "a private space asks again");
        assert_eq!(core.permission("http://c.example", "popups"), None);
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
        older(&core, &dir);
        drop(core);
        let core = Core::open(&dir, |_| {}).unwrap();
        assert_eq!(core.permission("https://c.example", "location"), Some(true));
        assert_eq!(
            entries(&core),
            r#"[{"id":"location https://c.example","origin":"https://c.example","type":"location","decision":"allow","updatedAt":1700000000.123}]"#
        );
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
