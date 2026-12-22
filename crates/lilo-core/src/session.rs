//! The Stitch sessions the settings drive: each one's languages, minimum font size and site policies follow the settings
//! as they are written.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use crate::handler::Core;
use lilo_store::settings::Settings;
use stitch_sdk::{
    CookiePolicy, Error, FontSettings, HttpsPolicy, PolicyToggle, ProfileHandle, ProfileSettings,
    SitePolicy, SitePolicyUpdate, json,
};

/// The keys of the site policies.
const POLICY_KEYS: [&str; 5] = [
    "autoplayPolicy",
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
    // A Stitch update replaces every policy for its host, including certificate exceptions.
    sites: HashMap<String, SitePolicy>,
}

/// Gives the profile `profile` the settings and site policies, and keeps them in step until `end`.
#[expect(
    clippy::significant_drop_tightening,
    reason = "applies hold the lock, so two writers' applies never interleave"
)]
pub fn configure(core: &Core, profile: u64, languages: Vec<String>) {
    let settings = &core.settings;
    let zoom = core.zoom.read().unwrap_or_else(PoisonError::into_inner);
    let mut sessions = SESSIONS.lock().unwrap_or_else(PoisonError::into_inner);
    let sessions = sessions.get_or_insert_default();
    let session = sessions.entry(profile).or_default();
    session.languages = languages;
    for (host, level) in zoom.levels() {
        let policy = session.sites.entry(host.to_owned()).or_default();
        policy.zoom_percent = percent(level);
    }
    drop(zoom);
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

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "bounded percentage"
)]
pub(crate) fn percent(level: f64) -> u32 {
    (level * 100.).round().clamp(25., 500.) as u32
}

pub fn allow_certificate(
    profile: u64,
    host: &str,
    error: i32,
    leaf: [u8; 32],
) -> stitch_sdk::Result<()> {
    update_site(profile, &host.to_ascii_lowercase(), |p| {
        p.certificate = Some((leaf, error));
    })
}

pub(crate) fn zoom(profile: u64, host: &str) -> Option<u32> {
    let sessions = SESSIONS.lock().unwrap_or_else(PoisonError::into_inner);
    let percent = sessions
        .as_ref()?
        .get(&profile)?
        .sites
        .get(host)?
        .zoom_percent;
    drop(sessions);
    (percent != 0).then_some(percent)
}

pub(crate) fn update_site(
    profile: u64,
    host: &str,
    edit: impl FnOnce(&mut SitePolicy),
) -> stitch_sdk::Result<()> {
    if host.is_empty() {
        return Err(Error::Invalid);
    }
    let mut sessions = SESSIONS.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(session) = sessions.as_mut().and_then(|s| s.get_mut(&profile)) else {
        return Err(Error::Gone);
    };
    let mut policy = session.sites.get(host).copied().unwrap_or_default();
    edit(&mut policy);
    ProfileHandle::from_raw(profile).set_site_policy(host, policy)?;
    if policy == SitePolicy::default() {
        session.sites.remove(host);
    } else {
        session.sites.insert(host.to_owned(), policy);
    }
    drop(sessions);
    Ok(())
}

/// The setting `key` was written: the sessions it reaches take it.
#[expect(
    clippy::significant_drop_tightening,
    reason = "applies hold the lock, so two writers' applies never interleave"
)]
pub fn changed(settings: &Settings, key: &str) {
    let policy = POLICY_KEYS.contains(&key);
    let ext_policy = EXTENSION_POLICY_KEYS.contains(&key);
    let profile_wide = ["fullRefreshRate", "minimumFontSize", "sendGPC"].contains(&key);
    if !policy && !ext_policy && !profile_wide {
        return;
    }
    let mut sessions = SESSIONS.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(sessions) = sessions.as_mut() else {
        return;
    };
    sessions.retain(|&profile, session| {
        let alive = if policy {
            apply_policies(settings, profile, session)
        } else if profile_wide {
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
        global_privacy_control: flag(settings, "sendGPC", true),
        full_refresh_rate: flag(settings, "fullRefreshRate", true),
    };
    live(ProfileHandle::from_raw(profile).set_settings(&profile_settings))
}

pub(crate) fn default_zoom(settings: &Settings) -> u32 {
    percent(number(settings, "defaultZoom", 1.0))
}

fn apply_policies(settings: &Settings, profile: u64, session: &mut Session) -> bool {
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
        zoom_percent: default_zoom(settings),
        // Stitch never stops a silent one, so "all" stops as much as "audio".
        autoplay: if settings.get("autoplayPolicy", |v| v == Some("none")) {
            PolicyToggle::On
        } else {
            PolicyToggle::Off
        },
        ..SitePolicy::default()
    };
    let sites = &mut session.sites;
    sites.insert(String::new(), own);
    for policy in sites.values_mut() {
        policy.content_filter = PolicyToggle::default();
    }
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
    let profile = ProfileHandle::from_raw(profile);
    let updates = || {
        sites
            .iter()
            .map(|(site, &policy)| SitePolicyUpdate { site, policy })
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
    sites.retain(|_, policy| *policy != SitePolicy::default());
    true
}

#[test]
fn https_only_holds_for_every_site() {
    let settings = Settings::default();
    let https = || {
        let mut session = Session::default();
        // No profile hears it: the policies stay as they were made.
        apply_policies(&settings, 0, &mut session);
        session.sites[""].https
    };
    assert_eq!(https(), HttpsPolicy::First);
    settings.set("httpsOnly", Some("true"));
    assert_eq!(https(), HttpsPolicy::Only);
}
