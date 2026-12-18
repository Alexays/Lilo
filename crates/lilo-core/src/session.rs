//! The Stitch sessions the settings drive: each one's languages, minimum font size and site policies follow the settings
//! as they are written, and it keeps the certificate exceptions the user allowed in it until it ends.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::Path;
use std::ptr;
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use lilo_store::settings::Settings;
use stitch_embed::{
    STITCH_COOKIE_HOST_ONLY, STITCH_COOKIE_HTTP_ONLY, STITCH_COOKIE_SECURE, STITCH_COOKIES_ALLOW,
    STITCH_COOKIES_BLOCK_THIRD_PARTY, STITCH_HTTPS_FIRST, STITCH_HTTPS_ONLY, STITCH_POLICY_OFF,
    STITCH_SAME_SITE_UNSPECIFIED, StitchCookie, StitchFonts, StitchProfile, StitchProfileSettings,
    StitchSitePolicy, StitchStatus, StitchText,
};
use stitch_sdk::json;

/// The keys of the site policies.
const POLICY_KEYS: [&str; 4] = [
    "httpsOnly",
    "defaultZoom",
    "preventCrossSiteTracking",
    "contentBlockerAllowlist",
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
    }
}

/// The profile is destroyed: its certificate exceptions go with it.
pub fn end(profile: u64) {
    let mut sessions = SESSIONS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(sessions) = sessions.as_mut() {
        sessions.remove(&profile);
    }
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
        let list: Vec<StitchCookie> = cookies
            .iter()
            .map(|cookie| StitchCookie {
                name: text(&cookie.name),
                value: text(&cookie.value),
                domain: text(&cookie.domain),
                path: text(&cookie.path),
                partition: text(""),
                expiry: cookie.expires.unwrap_or_default(),
                // WebKit keeps a domain cookie's domain with its leading dot, a host-only one's without.
                flags: if cookie.secure {
                    STITCH_COOKIE_SECURE
                } else {
                    0
                } | if cookie.http_only {
                    STITCH_COOKIE_HTTP_ONLY
                } else {
                    0
                } | if cookie.domain.starts_with('.') {
                    0
                } else {
                    STITCH_COOKIE_HOST_ONLY
                },
                // The file keeps no SameSite: unspecified is Lax by default, as a Set-Cookie line without it.
                same_site: STITCH_SAME_SITE_UNSPECIFIED,
                // A cookie of no readable or a future creation time replaces none.
                created: cookie
                    .created
                    .filter(|created| *created > 0.0 && *created <= now)
                    .unwrap_or(1.0),
            })
            .collect();
        // SAFETY: the list and the texts it points to live through the call.
        let status = unsafe {
            stitch_embed::stitch_profile_import_cookies(
                StitchProfile { raw: profile },
                list.as_ptr(),
                list.len(),
                IMPORT_TAG,
            )
        };
        if status == StitchStatus::Ok {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "cookie import: status {}",
                status as i32
            )))
        }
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
    if !policy && key != "minimumFontSize" {
        return;
    }
    let mut sessions = SESSIONS.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(sessions) = sessions.as_mut() else {
        return;
    };
    sessions.retain(|&profile, session| {
        if policy {
            apply_policies(settings, profile, session)
        } else {
            apply_settings(settings, profile, session)
        }
    });
}

const fn text(value: &str) -> StitchText {
    StitchText {
        text: value.as_ptr(),
        length: value.len(),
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
fn live(status: StitchStatus) -> bool {
    status != StitchStatus::Gone
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped first"
)]
fn apply_settings(settings: &Settings, profile: u64, session: &Session) -> bool {
    let languages: Vec<StitchText> = session.languages.iter().map(|tag| text(tag)).collect();
    let empty = text("");
    let profile_settings = StitchProfileSettings {
        languages: languages.as_ptr(),
        language_count: languages.len(),
        fonts: StitchFonts {
            default_size: 0,
            fixed_size: 0,
            minimum_size: number(settings, "minimumFontSize", 0.0).clamp(0.0, 72.0) as u32,
            standard: empty,
            serif: empty,
            sans_serif: empty,
            fixed: empty,
        },
        external_schemes: ptr::null(),
        external_scheme_count: 0,
        preload: true,
        hide_engine: false,
    };
    // SAFETY: the settings and the texts they point to live through the call.
    live(unsafe {
        stitch_embed::stitch_profile_set_settings(
            StitchProfile { raw: profile },
            &raw const profile_settings,
        )
    })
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
    let own = StitchSitePolicy {
        https: if flag(settings, "httpsOnly", false) {
            STITCH_HTTPS_ONLY
        } else {
            STITCH_HTTPS_FIRST
        },
        cookies: if flag(settings, "preventCrossSiteTracking", true) {
            STITCH_COOKIES_BLOCK_THIRD_PARTY
        } else {
            STITCH_COOKIES_ALLOW
        },
        zoom_percent: match zoom {
            100.0 => 0,
            zoom => zoom.clamp(25.0, 500.0) as u32,
        },
        ..StitchSitePolicy::default()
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
            sites.entry(site.to_lowercase()).or_default().content_filter = STITCH_POLICY_OFF;
        }
    });
    for (host, &(error, leaf)) in &session.certificates {
        let site = sites.entry(host.clone()).or_default();
        (site.certificate_error, site.certificate) = (error, leaf);
    }
    let profile = StitchProfile { raw: profile };
    for site in session
        .sites
        .iter()
        .filter(|site| !sites.contains_key(*site))
    {
        // SAFETY: `site` is readable for its length; a null policy removes it.
        let status = unsafe {
            stitch_embed::stitch_profile_set_site_policy(
                profile,
                site.as_ptr(),
                site.len(),
                ptr::null(),
            )
        };
        if !live(status) {
            return false;
        }
    }
    for (site, policy) in &sites {
        // SAFETY: `site` and `policy` are readable through the call.
        let status = unsafe {
            stitch_embed::stitch_profile_set_site_policy(profile, site.as_ptr(), site.len(), policy)
        };
        if !live(status) {
            return false;
        }
    }
    session.sites = sites.into_keys().collect();
    true
}
