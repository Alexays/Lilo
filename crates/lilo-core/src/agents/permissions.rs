//! Which agents the user let in, and what each may do unasked.
use super::{
    clients::Harness,
    value::{self, Json, ToJson as _, string},
};
use crate::object;
use lilo_store::settings::Settings;
use stitch_sdk::json::Value;

pub const ENABLED: &str = "agentControlEnabled";
const ALLOWED: &str = "agentAllowedClients";
const LAST_SEEN: &str = "agentClientLastSeen";
const ASKS: &str = "agentAskBeforeActions";
const SITES: &str = "agentAlwaysAllowedSites";
const CLIENTS: &str = "agentClientPermissions";
const GRANTS: &str = "agentProfileGrants";
pub const LOG: &str = "agentActionLog";

fn list(settings: &Settings, key: &str) -> Json {
    let read = |text: &str| value::read(text.as_bytes());
    settings.get(key, |text| text.and_then(read).unwrap_or(Json::Null))
}

fn save(settings: &Settings, key: &str, list: &Json) {
    settings.set(key, Some(&value::text(list)));
}

/// Whether `list`, a JSON array, holds `item`.
fn holds(list: Option<&Json>, item: &str) -> bool {
    let items = list.and_then(Value::as_array).unwrap_or_default();
    items.iter().any(|known| known.as_str() == Some(item))
}

/// Whether `site` is one of `sites` or a subdomain of one.
fn covers(sites: Option<&Json>, site: &str) -> bool {
    let sites = sites.and_then(Value::as_array).unwrap_or_default();
    let mut sites = sites.iter().filter_map(Value::as_str);
    sites.any(|known| {
        let parent = site.strip_suffix(known);
        parent.is_some_and(|sub| sub.is_empty() || sub.ends_with('.'))
    })
}

/// The app an agent belongs to, or its own name when none is known.
fn permission_key(client: &str) -> &str {
    Harness::by_client(client).map_or(client, |harness| harness.id)
}

/// Whether the user is asked before `client` acts on `site`. The global setting and site list decide first; then a
/// sensitive action always asks; then the agent's own choice.
pub fn asks(settings: &Settings, client: &str, site: &str, sensitive: bool) -> bool {
    let off = settings.get(ASKS, |asks| asks == Some("false"));
    if off || covers(Some(&list(settings, SITES)), site) {
        return false;
    }
    let clients = list(settings, CLIENTS);
    let Some(own) = clients.get(permission_key(client)).filter(|_| !sensitive) else {
        return true;
    };
    match string(own, "act") {
        Some("always") => false,
        Some("sites") => !covers(own.get("sites"), site),
        _ => true,
    }
}

/// The user always lets agents act on `site` from here on.
pub fn allow_site(settings: &Settings, site: &str) {
    let mut sites = list(settings, SITES);
    if site.is_empty() || holds(Some(&sites), site) {
        return;
    }
    if let Json::Array(sites) = &mut sites {
        sites.push(site.json());
    } else {
        sites = vec![site].json();
    }
    save(settings, SITES, &sites);
}

/// Sets how an agent acts; one back at the default leaves the list.
pub fn set_client(settings: &Settings, key: &str, permission: &Value<'_>) {
    let act = string(permission, "act").filter(|act| matches!(*act, "sites" | "always"));
    let sites = permission.get("sites").and_then(Value::as_array);
    let sites: Vec<_> = sites
        .unwrap_or_default()
        .iter()
        .filter_map(|site| site.as_str().map(ToOwned::to_owned))
        .collect();
    let kept = (act.is_some() || !sites.is_empty())
        .then(|| object! { "act" => act.unwrap_or("ask"), "sites" => sites });
    replace(settings, CLIENTS, key, kept);
}

/// Replaces or drops the entry `name` of an object setting.
fn replace(settings: &Settings, key: &str, name: &str, entry: Option<Json>) {
    let mut fields = match list(settings, key) {
        Json::Object(fields) => fields,
        _ => Vec::new(),
    };
    fields.retain(|(known, _)| known != name);
    fields.extend(entry.map(|entry| (name.to_owned().into(), entry)));
    save(settings, key, &Json::Object(fields));
}

/// Whether the user let this client in as `identity`. A client whose process Lilo cannot name is asked about each time.
pub fn allowed(settings: &Settings, client: &str, identity: &str) -> bool {
    !identity.is_empty() && holds(list(settings, ALLOWED).get(client), identity)
}

/// Remembers the client; without an identity its name is listed, and it asks again next time.
pub fn allow(settings: &Settings, client: &str, identity: &str) {
    let clients = list(settings, ALLOWED);
    let known = clients.get(client).and_then(Value::as_array);
    let mut identities = known.unwrap_or_default().to_vec();
    if !identity.is_empty() && !holds(clients.get(client), identity) {
        identities.push(identity.json());
    }
    replace(settings, ALLOWED, client, Some(Json::Array(identities)));
}

/// `now` in seconds since 1970.
pub fn seen(settings: &Settings, client: &str, now: i64) {
    replace(settings, LAST_SEEN, client, Some(now.json()));
}

pub fn allowed_clients(settings: &Settings) -> Vec<String> {
    let clients = list(settings, ALLOWED);
    let clients = clients.as_object().unwrap_or_default();
    clients.iter().map(|(name, _)| name.to_string()).collect()
}

/// Forgets a client's approval, what it may do and the profiles it was given.
pub fn revoke(settings: &Settings, client: &str) {
    replace(settings, ALLOWED, client, None);
    replace(settings, CLIENTS, permission_key(client), None);
    let grant = format!("{client}|");
    if let Json::Array(mut grants) = list(settings, GRANTS) {
        grants.retain(|known| {
            known
                .as_str()
                .is_none_or(|known| !known.starts_with(&grant))
        });
        save(settings, GRANTS, &Json::Array(grants));
    }
}

fn grant(client: &str, identity: &str, profile: &str) -> String {
    format!("{client}|{identity}|{profile}")
}

/// Whether the client may use one of the user's own profiles.
pub fn profile_granted(settings: &Settings, client: &str, identity: &str, profile: &str) -> bool {
    !identity.is_empty()
        && holds(
            Some(&list(settings, GRANTS)),
            &grant(client, identity, profile),
        )
}

pub fn grant_profile(settings: &Settings, client: &str, identity: &str, profile: &str) {
    if identity.is_empty() || profile_granted(settings, client, identity, profile) {
        return;
    }
    let mut grants = match list(settings, GRANTS) {
        Json::Array(grants) => grants,
        _ => Vec::new(),
    };
    grants.push(grant(client, identity, profile).json());
    save(settings, GRANTS, &Json::Array(grants));
}

/// The clients Settings lists, and each one's permission.
pub fn describe(settings: &Settings) -> (Json, Json) {
    let seen = list(settings, LAST_SEEN);
    let mut names = allowed_clients(settings);
    names.sort_by_key(|name| name.to_lowercase());
    let mut allowed = Vec::new();
    for name in names {
        allowed.push(object! {
            "displayName" => super::display_name(&name),
            "lastSeen" => seen.get(&name).cloned().unwrap_or(Json::Null),
            "client" => Harness::by_client(&name).map(|harness| harness.id),
            "name" => name,
        });
    }
    let permissions = match list(settings, CLIENTS) {
        Json::Object(fields) => Json::Object(fields),
        _ => object! {},
    };
    (Json::Array(allowed), permissions)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn permission(act: &str, sites: Vec<&str>) -> Json {
        object! { "act" => act, "sites" => sites }
    }

    #[test]
    fn only_ordinary_actions_go_unasked_by_an_agents_own_choice() {
        let settings = Settings::default();
        let asks = |site, sensitive| asks(&settings, "claude-code", site, sensitive);
        assert!(asks("example.com", false));
        set_client(
            &settings,
            "claudeCode",
            &permission("sites", vec!["example.com"]),
        );
        assert!(!asks("shop.example.com", false) && asks("notexample.com", false));
        assert!(asks("example.com", true));
        set_client(&settings, "claudeCode", &permission("always", vec![]));
        assert!(!asks("example.org", false) && asks("example.org", true));
        allow_site(&settings, "example.org");
        assert!(!asks("www.example.org", true));
        settings.set(ASKS, Some("false"));
        assert!(!asks("example.net", true));
    }

    #[test]
    fn an_approval_binds_to_the_program_and_goes_whole() {
        let settings = Settings::default();
        allow(&settings, "goose", "");
        assert!(
            !allowed(&settings, "goose", ""),
            "an unnamed program asks again"
        );
        allow(&settings, "goose", "team.goose");
        assert!(allowed(&settings, "goose", "team.goose"));
        assert!(!allowed(&settings, "goose", "/tmp/goose"));
        grant_profile(&settings, "goose", "team.goose", "P");
        set_client(&settings, "goose", &permission("always", vec![]));
        assert!(profile_granted(&settings, "goose", "team.goose", "P"));
        assert_eq!(
            value::text(&describe(&settings).0),
            r#"[{"displayName":"goose","lastSeen":null,"client":null,"name":"goose"}]"#
        );
        revoke(&settings, "goose");
        assert!(!allowed(&settings, "goose", "team.goose"));
        assert!(!profile_granted(&settings, "goose", "team.goose", "P"));
        assert_eq!(value::text(&describe(&settings).1), "{}");
    }
}
