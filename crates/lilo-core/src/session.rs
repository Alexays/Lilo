//! The Stitch sessions the settings drive: each one's languages, minimum font size and site policies follow the settings
//! as they are written, and it keeps the certificate exceptions the user allowed in it until it ends.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use lilo_store::settings::Settings;
use stitch_sdk::{
    CookiePolicy, Error, FontSettings, HttpsPolicy, ImportedCookie, PolicyToggle, ProfileHandle,
    ProfileSettings, SameSite, SitePolicy, SitePolicyUpdate, json,
};

/// The keys of the site policies.
const POLICY_KEYS: [&str; 4] = [
    "httpsOnly",
    "defaultZoom",
    "preventCrossSiteTracking",
    "contentBlockerAllowlist",
];

/// Settings driving Stitch's profile-wide extension policies and privacy preferences.
const EXTENSION_POLICY_KEYS: [&str; 4] = [
    "preventCrossSiteTracking",
    "safeBrowsingMode",
    "blockExtensionTabCapture",
    "extensionPermissionPolicy",
];

/// The configured sessions by profile handle; the main thread's and the settings writers' alike.
static SESSIONS: Mutex<Option<HashMap<u64, Session>>> = Mutex::new(None);

#[derive(Debug, Default)]
struct Session {
    /// BCP 47 tags, most preferred first.
    languages: Vec<String>,
    /// The sites whose policy is set, so one the settings no longer name has it removed.
    sites: HashSet<String>,
    /// The certificate error and SHA-256 of the leaf the user went past, by host.
    certificates: HashMap<String, (i32, [u8; 32])>,
}

/// Gives the profile `profile` the settings and site policies, and keeps them in step until `end`.
#[expect(
    clippy::significant_drop_tightening,
    reason = "applies hold the lock, so two writers' applies never interleave"
)]
pub fn configure(settings: &Settings, profile: u64, languages: Vec<String>) {
    let mut sessions = SESSIONS.lock().unwrap_or_else(PoisonError::into_inner);
    let sessions = sessions.get_or_insert_default();
    let session = sessions.entry(profile).or_default();
    session.languages = languages;
    if !(apply_settings(settings, profile, session) && apply_policies(settings, profile, session)) {
        sessions.remove(&profile);
        return;
    }
    apply_extension_policies(settings, profile);
}

/// The profile is destroyed: its certificate exceptions and extension host state go with it.
pub fn end(profile: u64) {
    let mut sessions = SESSIONS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(sessions) = sessions.as_mut() {
        sessions.remove(&profile);
    }
    drop(sessions);
    crate::extensions::unregister_profile(profile);
}

/// The import's DONE tag, which none of the host's own calls use: Swift numbers its clears and loads from 1, the build is 0.
const IMPORT_TAG: u64 = u64::MAX;

/// Hands the profile `profile` the website cookies a copy of the installed Lilo left for the profile folder `folder`, once,
/// for the engine to take each as it would a Set-Cookie line; replies how many it was handed.
pub fn import_cookies(profile: u64, folder: &Path) -> io::Result<usize> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64());
    crate::handler::copy::cookies_to_import(folder, now, |cookies| {
        let list: Vec<ImportedCookie> = cookies
            .iter()
            .map(|cookie| ImportedCookie {
                name: cookie.name.as_str().into(),
                value: cookie.value.as_str().into(),
                domain: cookie.domain.as_str().into(),
                path: cookie.path.as_str().into(),
                partition: "".into(),
                expiry: cookie.expires.unwrap_or_default(),
                secure: cookie.secure,
                http_only: cookie.http_only,
                // WebKit keeps a domain cookie's domain with its leading dot, a host-only one's without.
                host_only: !cookie.domain.starts_with('.'),
                // The file keeps no SameSite: unspecified is Lax by default, as a Set-Cookie line without it.
                same_site: SameSite::Unspecified,
                // A cookie of no readable or a future creation time replaces none.
                created: cookie
                    .created
                    .filter(|created| *created > 0.0 && *created <= now)
                    .unwrap_or(1.0),
            })
            .collect();
        ProfileHandle::from_raw(profile)
            .import_cookies(list, IMPORT_TAG)
            .map_err(|error| io::Error::other(format!("cookie import: {error}")))
    })
}

/// Lets the profile's connections to `host` through with the leaf of SHA-256 `leaf` despite `error`.
#[expect(
    clippy::significant_drop_tightening,
    reason = "applies hold the lock, so two writers' applies never interleave"
)]
pub fn allow_certificate(
    settings: &Settings,
    profile: u64,
    host: &str,
    error: i32,
    leaf: [u8; 32],
) {
    let mut sessions = SESSIONS.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(sessions) = sessions.as_mut() else {
        return;
    };
    let Some(session) = sessions.get_mut(&profile) else {
        return;
    };
    session
        .certificates
        .insert(host.to_ascii_lowercase(), (error, leaf));
    if !apply_policies(settings, profile, session) {
        sessions.remove(&profile);
    }
}

/// The setting `key` was written: the sessions it reaches take it.
#[expect(
    clippy::significant_drop_tightening,
    reason = "applies hold the lock, so two writers' applies never interleave"
)]
pub fn changed(settings: &Settings, key: &str) {
    let policy = POLICY_KEYS.contains(&key);
    let ext_policy = EXTENSION_POLICY_KEYS.contains(&key);
    if !policy && !ext_policy && key != "minimumFontSize" {
        return;
    }
    let mut sessions = SESSIONS.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(sessions) = sessions.as_mut() else {
        return;
    };
    sessions.retain(|&profile, session| {
        let alive = if policy {
            apply_policies(settings, profile, session)
        } else if key == "minimumFontSize" {
            apply_settings(settings, profile, session)
        } else {
            true
        };
        if alive && ext_policy {
            apply_extension_policies(settings, profile);
        }
        alive
    });
}

fn apply_extension_policies(settings: &Settings, profile: u64) {
    let block_capture = flag(settings, "blockExtensionTabCapture", false);
    let _ = crate::extensions::set_block_tab_capture(profile, block_capture);

    let policy_json = settings.get("extensionPermissionPolicy", |v| {
        v.unwrap_or("{}").to_owned()
    });
    let _ = crate::extensions::set_permission_policy(profile, &policy_json);

    // Privacy preferences (`cookies`, `safeBrowsing`) are regular-profile defaults beneath extension overrides.
    if !crate::extensions::is_private_profile(profile) {
        let block_3p = flag(settings, "preventCrossSiteTracking", true);
        let safe_browsing =
            settings.get("safeBrowsingMode", |v| v.unwrap_or("standard").to_owned());
        crate::extensions::apply_preferences(profile, block_3p, &safe_browsing);
    }
}

fn number(settings: &Settings, key: &str, default: f64) -> f64 {
    settings.get(key, |value| {
        value
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|value| value.is_finite())
            .unwrap_or(default)
    })
}

fn flag(settings: &Settings, key: &str, default: bool) -> bool {
    settings.get(key, |value| value.map_or(default, |value| value == "true"))
}

/// Whether the profile is still there.
const fn live(result: stitch_sdk::Result<()>) -> bool {
    !matches!(result, Err(Error::Gone))
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped first"
)]
fn apply_settings(settings: &Settings, profile: u64, session: &Session) -> bool {
    let languages: Vec<&str> = session.languages.iter().map(String::as_str).collect();
    let profile_settings = ProfileSettings {
        languages: &languages,
        fonts: FontSettings {
            minimum_size: number(settings, "minimumFontSize", 0.0).clamp(0.0, 72.0) as u32,
            ..FontSettings::default()
        },
        external_schemes: &[],
        preload: true,
        hide_engine: false,
    };
    live(ProfileHandle::from_raw(profile).set_settings(&profile_settings))
}

/// The session's own policy (HTTPS, third-party cookies, zoom) and each site's: the content filter off where the user
/// turned it off, the certificates the user went past.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped first"
)]
fn apply_policies(settings: &Settings, profile: u64, session: &mut Session) -> bool {
    let zoom = (number(settings, "defaultZoom", 1.0) * 100.0).round();
    let own = SitePolicy {
        https: if flag(settings, "httpsOnly", false) {
            HttpsPolicy::Only
        } else {
            HttpsPolicy::First
        },
        cookies: if flag(settings, "preventCrossSiteTracking", true) {
            CookiePolicy::BlockThirdParty
        } else {
            CookiePolicy::Allow
        },
        zoom_percent: match zoom {
            100.0 => 0,
            zoom => zoom.clamp(25.0, 500.0) as u32,
        },
        ..SitePolicy::default()
    };
    let mut sites = HashMap::from([(String::new(), own)]);
    settings.get("contentBlockerAllowlist", |list| {
        let Some(list) = list.and_then(|list| json::parse(list).ok()) else {
            return;
        };
        for site in list
            .as_array()
            .unwrap_or_default()
            .iter()
            .filter_map(json::Value::as_str)
        {
            sites.entry(site.to_lowercase()).or_default().content_filter = PolicyToggle::Off;
        }
    });
    for (host, &(error, leaf)) in &session.certificates {
        sites.entry(host.clone()).or_default().certificate = Some((leaf, error));
    }
    let profile = ProfileHandle::from_raw(profile);
    let updates = || {
        session
            .sites
            .iter()
            .filter(|site| !sites.contains_key(*site))
            .map(|site| SitePolicyUpdate {
                site,
                policy: SitePolicy::default(),
            })
            .chain(
                sites
                    .iter()
                    .map(|(site, &policy)| SitePolicyUpdate { site, policy }),
            )
    };
    // One batched inbox wake for all cleared and active site policies; if a stored allowlist host is invalid,
    // fall back to applying each entry individually so valid sites and session defaults still take effect.
    match profile.apply_site_policies(updates()) {
        Err(Error::Gone) => return false,
        Err(Error::Invalid) => {
            for update in updates() {
                if !live(profile.set_site_policy(update.site, update.policy)) {
                    return false;
                }
            }
        }
        Ok(()) | Err(_) => {}
    }
    session.sites = sites.into_keys().collect();
    true
}
