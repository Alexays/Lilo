//! Native Rust host for Stitch's Manifest V3 extension runtime.
//!
//! Owns per-profile extension lifecycle (`STITCH_EXTENSION_RESUME` on regular startup, user flags,
//! site access), Chrome Web Store install approval (`chrome-webstore`), DevTools extension pages
//! (`STITCH_VIEW_DEVTOOLS`) and panel/sidebar/button/recorder notices, `action.openPopup` /
//! `sidePanel.*` state, batched `place_tabs` placement with `STITCH_EXTENSION_TAB_INDEX_SHIFT`,
//! direct `history.*` / `bookmarks.*` call dispatch against `handler::Core`, and fail-closed
//! `stitch_profile_publish_extension_data_event` publishing.
//!
//! Zero JS shims, zero idle cost when unused, and fail-closed on private browsing data.

#![allow(
    unsafe_code,
    reason = "calls Stitch C entry points not yet wrapped in stitch-sdk"
)]

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::ptr;
use std::sync::{Mutex, PoisonError};

use stitch_embed::rust::{HostEvent, ReplyHandle};
use stitch_embed::{
    STITCH_DECISION_ALLOW, STITCH_DECISION_DENY, STITCH_EVENT_DONE, STITCH_EVENT_EXTENSION_CALL,
    STITCH_EVENT_EXTENSION_NOTICE, STITCH_EXTENSION_COOKIES_ALLOW, STITCH_EXTENSION_COOKIES_BLOCK,
    STITCH_EXTENSION_FILE_ACCESS, STITCH_EXTENSION_INCOGNITO, STITCH_EXTENSION_RESUME,
    STITCH_EXTENSION_SAFETY_DISABLED, STITCH_EXTENSION_SAFETY_ENHANCED,
    STITCH_EXTENSION_SAFETY_STANDARD, STITCH_EXTENSION_TAB_INDEX_SHIFT,
    STITCH_EXTENSION_USER_SCRIPTS, STITCH_VIEW_DEVTOOLS, STITCH_VISIBILITY_HIDDEN, StitchAnswer,
    StitchDelegate, StitchExtensionTab, StitchProfile, StitchReply, StitchStatus,
    StitchTabPlacement, StitchText, StitchView, StitchViewConfig, StitchViewState,
};
use stitch_sdk::json::{self, Value};
use stitch_sdk::{ExtensionAccess, ExtensionLoadOptions, ProfileHandle, ViewHandle};

/// What a placed tab is to `chrome.tabs`.
pub use stitch_embed::{
    STITCH_EXTENSION_TAB_ACTIVE as TAB_ACTIVE, STITCH_EXTENSION_TAB_AUDIBLE as TAB_AUDIBLE,
    STITCH_EXTENSION_TAB_FOCUSED_WINDOW as TAB_FOCUSED_WINDOW,
    STITCH_EXTENSION_TAB_HIGHLIGHTED as TAB_HIGHLIGHTED,
    STITCH_EXTENSION_TAB_INCOGNITO as TAB_INCOGNITO, STITCH_EXTENSION_TAB_MUTED as TAB_MUTED,
    STITCH_EXTENSION_TAB_PINNED as TAB_PINNED,
};

use crate::handler::Core;

/// High tag range reserved for Rust-initiated extension loads so they never collide with Swift's
/// tags (starting at 1) or cookie import (`u64::MAX`).
const EXT_LOAD_TAG_BASE: u64 = 1_u64 << 62;
const MAX_MANIFEST_BYTES: usize = 512 * 1024;
const MAX_PENDING_WEBSTORE: usize = 16;
const MAX_DEVTOOLS_ITEMS: usize = 256;
const MAX_SIDE_PANEL_TABS: usize = 4096;

/// Allowed event names for `stitch_profile_publish_extension_data_event`.
const ALLOWED_DATA_EVENTS: &[&str] = &[
    "history.onVisited",
    "history.onVisitRemoved",
    "bookmarks.onCreated",
    "bookmarks.onRemoved",
    "bookmarks.onChanged",
    "bookmarks.onMoved",
    "bookmarks.onChildrenReordered",
    "bookmarks.onImportBegan",
    "bookmarks.onImportEnded",
    "windows.onCreated",
    "tabGroups.onCreated",
    "tabGroups.onUpdated",
    "tabGroups.onMoved",
    "tabGroups.onRemoved",
    "tabs.onZoomChange",
    "idle.onStateChanged",
    "readingList.onEntryAdded",
    "readingList.onEntryRemoved",
    "readingList.onEntryUpdated",
    "sessions.onChanged",
];

/// Global per-profile extension host state, keyed by raw Stitch profile handle.
static PROFILES: Mutex<Option<HashMap<u64, ProfileState>>> = Mutex::new(None);

#[cfg(test)]
static PUBLISHED_TEST_EVENTS: Mutex<Vec<(u64, String, String)>> = Mutex::new(Vec::new());

/// Extension user flags matching `STITCH_EXTENSION_*` (excluding load-only `RESUME`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct UserFlags {
    pub file_access: bool,
    pub incognito: bool,
    pub user_scripts: bool,
}

impl UserFlags {
    pub const fn to_raw(self, resume: bool) -> u32 {
        let mut raw = 0;
        if self.file_access {
            raw |= STITCH_EXTENSION_FILE_ACCESS;
        }
        if self.incognito {
            raw |= STITCH_EXTENSION_INCOGNITO;
        }
        if self.user_scripts {
            raw |= STITCH_EXTENSION_USER_SCRIPTS;
        }
        if resume {
            raw |= STITCH_EXTENSION_RESUME;
        }
        raw
    }

    pub const fn to_sdk(self) -> ExtensionLoadOptions {
        ExtensionLoadOptions {
            file_access: self.file_access,
            incognito: self.incognito,
            user_scripts: self.user_scripts,
            resume: false,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub enum SiteAccessConfig {
    #[default]
    All,
    Sites(Vec<String>),
    Withheld,
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct WantedExtension {
    path: String,
    version: String,
    flags: UserFlags,
    resume: bool,
    access: SiteAccessConfig,
}

#[derive(Clone, Debug)]
struct LoadedExtension {
    path: String,
    version: String,
    flags: UserFlags,
    access: SiteAccessConfig,
    stitch_id: String,
    devtools_page: Option<String>,
    side_panel_default_path: Option<String>,
}

#[derive(Clone, Debug)]
struct PendingWebStoreInstall {
    name: String,
    version: String,
    icon_url: String,
    permissions: Vec<String>,
    host_permissions: Vec<String>,
    approved: bool,
}

#[derive(Clone, Debug, Default)]
struct PrivacyControlled {
    cookie_mode: Option<String>,
    cookie_controlled: bool,
    safety_mode: Option<String>,
    safety_controlled: bool,
}

#[derive(Clone, Debug)]
struct DevToolsPanel {
    panel_id: String,
    extension_id: String,
    tab_id: i32,
    title: String,
    icon_path: String,
    page_path: String,
    url: String,
}

#[derive(Clone, Debug)]
struct DevToolsSidebarPane {
    pane_id: String,
    host_panel: String,
    extension_id: String,
    title: String,
    height: String,
    expression: Option<String>,
    json_object: Option<String>,
    root_title: String,
    page_url: Option<String>,
}

#[derive(Clone, Debug)]
struct DevToolsStatusButton {
    button_id: String,
    panel_id: String,
    extension_id: String,
    icon_path: String,
    tooltip_text: String,
    disabled: bool,
}

#[derive(Clone, Debug)]
struct DevToolsRecorderPlugin {
    extension_id: String,
    name: String,
    media_type: String,
}

#[derive(Clone, Debug)]
struct DevToolsRecorderView {
    view_id: String,
    extension_id: String,
    title: String,
    page_path: String,
    url: String,
}

#[derive(Debug, Default)]
struct DevToolsTabSession {
    /// `(lilo_extension_id, raw_stitch_view)` hidden `STITCH_VIEW_DEVTOOLS` pages.
    extension_views: Vec<(String, u64)>,
    panels: Vec<DevToolsPanel>,
    sidebars: Vec<DevToolsSidebarPane>,
    buttons: Vec<DevToolsStatusButton>,
    active_panel_id: Option<String>,
    recorder_plugins: Vec<DevToolsRecorderPlugin>,
    recorder_views: Vec<DevToolsRecorderView>,
    active_recorder_view_id: Option<String>,
}

#[derive(Clone, Debug, Default)]
struct SidePanelOption {
    path: Option<String>,
    enabled: Option<bool>,
}

#[derive(Clone, Debug, Default)]
struct ExtensionSidePanel {
    open_on_action_click: bool,
    global: Option<SidePanelOption>,
    tabs: HashMap<i32, SidePanelOption>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PlacedTab {
    pub window: i32,
    pub index: i32,
    pub opener: i32,
    pub group: i32,
    pub split_view: i32,
    pub flags: u32,
}

impl PlacedTab {
    const fn to_raw(self, index_shift: bool) -> StitchExtensionTab {
        let mut flags = self.flags & !STITCH_EXTENSION_TAB_INDEX_SHIFT;
        if index_shift {
            flags |= STITCH_EXTENSION_TAB_INDEX_SHIFT;
        }
        StitchExtensionTab {
            window: self.window,
            index: self.index,
            opener: self.opener,
            group: self.group,
            split_view: self.split_view,
            flags,
        }
    }
}

#[derive(Debug)]
struct ProfileState {
    is_private: bool,
    next_tag: u64,
    extensions: HashMap<String, LoadedExtension>,
    wanted: HashMap<String, WantedExtension>,
    pending_loads: HashMap<u64, String>,
    webstore_pending: HashMap<String, PendingWebStoreInstall>,
    devtools: HashMap<i32, DevToolsTabSession>,
    side_panels: HashMap<String, ExtensionSidePanel>,
    last_placements: HashMap<u64, PlacedTab>,
    privacy: PrivacyControlled,
}

impl ProfileState {
    fn new(is_private: bool) -> Self {
        Self {
            is_private,
            next_tag: EXT_LOAD_TAG_BASE,
            extensions: HashMap::new(),
            wanted: HashMap::new(),
            pending_loads: HashMap::new(),
            webstore_pending: HashMap::new(),
            devtools: HashMap::new(),
            side_panels: HashMap::new(),
            last_placements: HashMap::new(),
            privacy: PrivacyControlled::default(),
        }
    }

    const fn alloc_tag(&mut self) -> u64 {
        let tag = self.next_tag;
        self.next_tag = self.next_tag.wrapping_add(1);
        tag
    }

    fn lilo_id_for_stitch(&self, stitch_id: &str) -> Option<&str> {
        self.extensions
            .iter()
            .find(|(_, ext)| !ext.stitch_id.is_empty() && ext.stitch_id == stitch_id)
            .map(|(id, _)| id.as_str())
    }
}

// MARK: - Thin Stitch C FFI wrappers for APIs not yet in stitch-sdk

const fn stitch_text(s: &str) -> StitchText {
    StitchText {
        text: if s.is_empty() {
            ptr::null()
        } else {
            s.as_ptr()
        },
        length: s.len(),
    }
}

/// Applies third-party cookie or Safe Browsing extension preference on a regular profile.
pub fn set_preference(profile: u64, mode: u32) -> StitchStatus {
    stitch_embed::stitch_profile_set_extension_preference(StitchProfile { raw: profile }, mode)
}

/// Maps Lilo's `preventCrossSiteTracking` and `safeBrowsingMode` settings to Stitch preference modes.
pub fn apply_preferences(profile: u64, block_third_party_cookies: bool, safe_browsing_mode: &str) {
    let cookie_mode = if block_third_party_cookies {
        STITCH_EXTENSION_COOKIES_BLOCK
    } else {
        STITCH_EXTENSION_COOKIES_ALLOW
    };
    let _ = set_preference(profile, cookie_mode);

    let safety_mode = match safe_browsing_mode {
        "disabled" => STITCH_EXTENSION_SAFETY_DISABLED,
        "enhanced" => STITCH_EXTENSION_SAFETY_ENHANCED,
        _ => STITCH_EXTENSION_SAFETY_STANDARD,
    };
    let _ = set_preference(profile, safety_mode);
}

/// Blocks or allows `tabs.captureVisibleTab` for extensions in `profile`.
pub fn set_block_tab_capture(profile: u64, blocked: bool) -> StitchStatus {
    stitch_embed::stitch_profile_block_extension_tab_capture(
        StitchProfile { raw: profile },
        u8::from(blocked),
    )
}

/// Sets the profile's optional API permission request policy JSON object.
pub fn set_permission_policy(profile: u64, policy_json: &str) -> StitchStatus {
    let trimmed = policy_json.trim();
    let json = if trimmed.is_empty() { "{}" } else { trimmed };
    // Validate JSON object before crossing the Stitch boundary.
    let Ok(Value::Object(_)) = json::parse(json.as_bytes()) else {
        return StitchStatus::Invalid;
    };
    // SAFETY: `json` stays live for the duration of the call.
    unsafe {
        stitch_embed::stitch_profile_set_extension_permission_policy(
            StitchProfile { raw: profile },
            json.as_ptr(),
            json.len(),
        )
    }
}

/// Answers a pending Stitch `STITCH_EVENT_EXTENSION_CALL` reply handle.
pub fn answer_reply(reply_raw: u64, allow: bool, text: &str) -> StitchStatus {
    if reply_raw == 0 {
        return StitchStatus::Gone;
    }
    let answer = StitchAnswer {
        decision: if allow {
            STITCH_DECISION_ALLOW
        } else {
            STITCH_DECISION_DENY
        },
        text: stitch_text(text),
        secret: stitch_text(""),
        data: stitch_text(""),
        key: 0,
        status: 0,
    };
    // SAFETY: `answer` and its borrowed `text` live for the call.
    unsafe { stitch_embed::stitch_reply(StitchReply { raw: reply_raw }, &raw const answer) }
}

/// Creates a hidden `STITCH_VIEW_DEVTOOLS` view inspecting `inspected_tab_id`.
fn create_devtools_view(profile: u64, url: &str, inspected_tab_id: i32) -> Option<u64> {
    let cfg = StitchViewConfig {
        profile: StitchProfile { raw: profile },
        url: stitch_text(url),
        opener: StitchReply { raw: 0 },
        session_state: ptr::null(),
        session_state_length: 0,
        kind: STITCH_VIEW_DEVTOOLS,
        state: StitchViewState {
            width: 1.0,
            height: 1.0,
            scale: 1.0,
            visibility: STITCH_VISIBILITY_HIDDEN,
            zoom_percent: 0,
            requests: 0,
            tab: StitchExtensionTab {
                window: 0,
                index: 0,
                opener: inspected_tab_id,
                group: -1,
                split_view: -1,
                flags: 0,
            },
        },
        delegate: StitchDelegate {
            context: ptr::null_mut(),
            update: None,
        },
    };
    let mut out = StitchView::default();
    // SAFETY: `cfg`, its borrowed `url`, and `out` stay valid for the call.
    let status = unsafe { stitch_embed::stitch_view_create(&raw const cfg, &raw mut out) };
    (status == StitchStatus::Ok && out.raw != 0).then_some(out.raw)
}

/// Destroys a hosted view as part of closing its window so `windows.onRemoved` fires on the last tab.
pub fn destroy_view_for_window_close(view: u64) -> bool {
    if view == 0 {
        return false;
    }
    stitch_embed::stitch_view_destroy_for_window_close(StitchView { raw: view }) == StitchStatus::Ok
}

/// Discards a committed tab via `stitch-sdk`.
pub fn discard_view(view: u64) -> bool {
    view != 0 && ViewHandle::from_raw(view).discard().is_ok()
}

/// Sets a hosted view's zoom factor via `stitch-sdk`.
pub fn set_view_zoom(view: u64, factor: f32) -> bool {
    view != 0 && ViewHandle::from_raw(view).set_zoom(factor).is_ok()
}

fn apply_access(profile: u64, stitch_id: &str, access: &SiteAccessConfig) {
    let handle = ProfileHandle::from_raw(profile);
    match access {
        SiteAccessConfig::All => {
            let _ = handle.set_extension_access(stitch_id, ExtensionAccess::All);
        }
        SiteAccessConfig::Withheld => {
            let _ = handle.set_extension_access(stitch_id, ExtensionAccess::Withheld);
        }
        SiteAccessConfig::Sites(patterns) => {
            let refs: Vec<&str> = patterns.iter().map(String::as_str).collect();
            let _ = handle.set_extension_access(stitch_id, ExtensionAccess::Sites(&refs));
        }
    }
}

// MARK: - Profile Registration & Teardown

/// Registers a Stitch profile handle with the Rust extension host.
pub fn register_profile(profile: u64, is_private: bool, core: Option<&Core>) {
    if profile == 0 {
        return;
    }
    {
        let mut guard = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
        guard
            .get_or_insert_default()
            .entry(profile)
            .or_insert_with(|| ProfileState::new(is_private));
    }
    // Fail-closed: NEVER bind a private Stitch profile to a regular Core's history/bookmark publisher.
    if !is_private && let Some(core) = core {
        core.attach_stitch_profile(profile);
    }
}

/// Unregisters a Stitch profile and tears down any open `STITCH_VIEW_DEVTOOLS` pages.
pub fn unregister_profile(profile: u64) {
    let removed = {
        let mut profiles = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
        profiles.as_mut().and_then(|map| map.remove(&profile))
    };
    if let Some(state) = removed {
        for session in state.devtools.values() {
            for &(_, view) in &session.extension_views {
                let _ = ViewHandle::from_raw(view).destroy();
            }
        }
    }
}

/// Returns whether `profile` currently has any loaded or loading extensions.
pub fn has_extensions(profile: u64) -> bool {
    let profiles = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
    profiles
        .as_ref()
        .and_then(|map| map.get(&profile))
        .is_some_and(|state| !state.extensions.is_empty())
}

/// Returns whether `profile` is marked private/incognito.
pub fn is_private_profile(profile: u64) -> bool {
    let profiles = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
    profiles
        .as_ref()
        .and_then(|map| map.get(&profile))
        .is_some_and(|state| state.is_private)
}

// MARK: - Manifest inspection helpers (path-safe, bounded)

fn valid_extension_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| matches!(b, b'a'..=b'p'))
}

/// Validates a relative path inside an extension directory, rejecting traversal (`..`) and absolute paths.
fn safe_relative_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_start_matches('/');
    if trimmed.is_empty()
        || trimmed.len() > 1024
        || trimmed.contains('\\')
        || trimmed.contains('\0')
    {
        return None;
    }
    if trimmed.contains("://") {
        return None;
    }
    let path = trimmed.split(['?', '#']).next().unwrap_or("");
    if path.is_empty() {
        return None;
    }
    for segment in path.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return None;
        }
    }
    Some(trimmed.to_owned())
}

fn read_manifest_extras(dir: &str) -> (Option<String>, Option<String>) {
    let manifest_path = Path::new(dir).join("manifest.json");
    let Ok(meta) = std::fs::metadata(&manifest_path) else {
        return (None, None);
    };
    if usize::try_from(meta.len()).map_or(true, |len| len > MAX_MANIFEST_BYTES) {
        return (None, None);
    }
    let Ok(bytes) = std::fs::read(&manifest_path) else {
        return (None, None);
    };
    let Ok(parsed) = json::parse(&bytes) else {
        return (None, None);
    };
    let devtools_page = parsed
        .get("devtools_page")
        .and_then(Value::as_str)
        .and_then(safe_relative_path);
    let side_panel_default_path = parsed
        .get("side_panel")
        .and_then(|sp| sp.get("default_path"))
        .and_then(Value::as_str)
        .and_then(safe_relative_path);
    (devtools_page, side_panel_default_path)
}

// MARK: - Extension Sync & Lifecycle (`STITCH_EXTENSION_RESUME`)

fn parse_wanted_list(raw: &[u8]) -> Option<HashMap<String, WantedExtension>> {
    let Value::Array(items) = json::parse(raw).ok()? else {
        return None;
    };
    let mut map = HashMap::with_capacity(items.len());
    for item in items {
        let Some(id) = item.get("id").and_then(Value::as_str) else {
            continue;
        };
        let Some(path) = item.get("path").and_then(Value::as_str) else {
            continue;
        };
        let version = item
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let flags = UserFlags {
            file_access: item.get("fileAccess") == Some(&Value::Bool(true)),
            incognito: item.get("incognito") == Some(&Value::Bool(true)),
            user_scripts: item.get("userScripts") == Some(&Value::Bool(true)),
        };
        let resume = item.get("resume") == Some(&Value::Bool(true));
        let access = match item
            .get("access")
            .and_then(|a| a.get("mode"))
            .and_then(Value::as_str)
        {
            Some("withheld") => SiteAccessConfig::Withheld,
            Some("sites") => {
                let sites = item
                    .get("access")
                    .and_then(|a| a.get("sites"))
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                SiteAccessConfig::Sites(sites)
            }
            _ => SiteAccessConfig::All,
        };
        map.insert(
            id.to_owned(),
            WantedExtension {
                path: path.to_owned(),
                version,
                flags,
                resume,
                access,
            },
        );
    }
    Some(map)
}

/// Computes the exact `STITCH_EXTENSION_*` load flags for a given extension and profile privacy mode.
/// `STITCH_EXTENSION_RESUME` is strictly omitted for private profiles and fresh installs/updates.
pub const fn compute_load_flags(flags: UserFlags, resume: bool, is_private: bool) -> u32 {
    flags.to_raw(resume && !is_private)
}

/// Synchronizes a Stitch profile's loaded extensions against `wanted_json`.
///
/// Uses `STITCH_EXTENSION_RESUME` for already-installed extensions on regular profile startup so
/// persistent listeners restore without re-firing `runtime.onInstalled` or waking service workers.
pub fn sync_extensions(profile: u64, wanted_json: &[u8]) {
    enum Action {
        Remove {
            stitch_id: String,
        },
        Load {
            /// Access the engine holds from the load on, known when the extension's own id is.
            access: Option<(String, SiteAccessConfig)>,
            path: String,
            raw_flags: u32,
            tag: u64,
        },
        SetFlags {
            stitch_id: String,
            flags: UserFlags,
        },
        SetAccess {
            stitch_id: String,
            access: SiteAccessConfig,
        },
        DestroyView(u64),
    }

    let Some(wanted) = parse_wanted_list(wanted_json) else {
        return;
    };

    let mut actions = Vec::new();
    {
        let mut profiles = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(state) = profiles.as_mut().and_then(|map| map.get_mut(&profile)) else {
            drop(profiles);
            return;
        };
        state.wanted.clone_from(&wanted);

        // 1. Remove extensions no longer wanted or requiring a full reload (path/version/incognito change).
        let to_remove: Vec<String> = state
            .extensions
            .iter()
            .filter_map(|(id, loaded)| {
                let keep = wanted.get(id).is_some_and(|w| {
                    w.path == loaded.path
                        && w.version == loaded.version
                        && w.flags.incognito == loaded.flags.incognito
                });
                (!keep).then(|| id.clone())
            })
            .collect();

        for id in to_remove {
            // Loaded over the version that runs, the new one is told of an update and keeps its alarms and session.
            let updates = |old: &LoadedExtension| {
                let same = |w: &WantedExtension| {
                    w.path == old.path && w.flags.incognito == old.flags.incognito
                };
                old.stitch_id == id && wanted.get(&id).is_some_and(same)
            };
            if let Some(removed) = state.extensions.remove(&id)
                && !removed.stitch_id.is_empty()
                && !updates(&removed)
            {
                actions.push(Action::Remove {
                    stitch_id: removed.stitch_id,
                });
            }
            state.side_panels.remove(&id);
            for dt in state.devtools.values_mut() {
                dt.extension_views.retain(|&(ref ext_id, view)| {
                    if ext_id == &id {
                        actions.push(Action::DestroyView(view));
                        false
                    } else {
                        true
                    }
                });
                dt.panels.retain(|p| p.extension_id != id);
                dt.sidebars.retain(|s| s.extension_id != id);
                dt.buttons.retain(|b| b.extension_id != id);
                dt.recorder_plugins.retain(|p| p.extension_id != id);
                dt.recorder_views.retain(|v| v.extension_id != id);
            }
        }

        // 2. Load missing extensions and apply live flag / site-access updates to loaded ones.
        let is_private = state.is_private;
        for (id, want) in wanted {
            if let Some(loaded) = state.extensions.get_mut(&id) {
                if !loaded.stitch_id.is_empty() {
                    if loaded.flags != want.flags {
                        loaded.flags = want.flags;
                        actions.push(Action::SetFlags {
                            stitch_id: loaded.stitch_id.clone(),
                            flags: want.flags,
                        });
                    }
                    if loaded.access != want.access {
                        loaded.access = want.access.clone();
                        actions.push(Action::SetAccess {
                            stitch_id: loaded.stitch_id.clone(),
                            access: want.access,
                        });
                    }
                }
                continue;
            }
            let tag = state.alloc_tag();
            let raw_flags = compute_load_flags(want.flags, want.resume, is_private);
            let (devtools_page, side_panel_default_path) = read_manifest_extras(&want.path);
            state.pending_loads.insert(tag, id.clone());
            let kept = want.resume && want.access == SiteAccessConfig::All;
            let access =
                (valid_extension_id(&id) && !kept).then(|| (id.clone(), want.access.clone()));
            state.extensions.insert(
                id,
                LoadedExtension {
                    path: want.path.clone(),
                    version: want.version,
                    flags: want.flags,
                    access: want.access,
                    stitch_id: String::new(),
                    devtools_page,
                    side_panel_default_path,
                },
            );
            actions.push(Action::Load {
                access,
                path: want.path,
                raw_flags,
                tag,
            });
        }
    }

    let handle = ProfileHandle::from_raw(profile);
    for action in actions {
        match action {
            Action::Remove { stitch_id } => {
                let _ = handle.remove_extension(&stitch_id);
            }
            Action::Load {
                access,
                path,
                raw_flags,
                tag,
            } => {
                if let Some((id, access)) = access {
                    apply_access(profile, &id, &access);
                }
                let status = stitch_embed::rust::profile_load_extension(
                    profile,
                    Path::new(&path),
                    raw_flags,
                    tag,
                );
                if status != StitchStatus::Ok {
                    // Roll back failed immediate load submission so retries can succeed.
                    let mut profiles = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
                    if let Some(state) = profiles.as_mut().and_then(|map| map.get_mut(&profile))
                        && let Some(id) = state.pending_loads.remove(&tag)
                    {
                        state.extensions.remove(&id);
                    }
                }
            }
            Action::SetFlags { stitch_id, flags } => {
                let _ = handle.set_extension_flags(&stitch_id, flags.to_sdk());
            }
            Action::SetAccess { stitch_id, access } => {
                apply_access(profile, &stitch_id, &access);
            }
            Action::DestroyView(view) => {
                let _ = ViewHandle::from_raw(view).destroy();
            }
        }
    }
}

/// Handles `STITCH_EVENT_DONE` for a profile. Returns `true` if `tag` belonged to a Rust-initiated
/// extension load, `false` otherwise.
pub fn handle_done(profile: u64, tag: u64, stitch_id: &str, failed: bool) -> bool {
    let mut remove_orphan = None;
    let mut apply_post_load: Option<(String, SiteAccessConfig, Option<UserFlags>)> = None;
    let mut devtools_to_open: Vec<(i32, String, String)> = Vec::new();
    {
        let mut profiles = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(state) = profiles.as_mut().and_then(|map| map.get_mut(&profile)) else {
            drop(profiles);
            return false;
        };
        let Some(lilo_id) = state.pending_loads.remove(&tag) else {
            drop(profiles);
            return false;
        };
        if failed {
            state.extensions.remove(&lilo_id);
            drop(profiles);
            // The version it was to replace still runs.
            let _ = ProfileHandle::from_raw(profile).remove_extension(&lilo_id);
            return true;
        }
        if let Some(loaded) = state.extensions.get_mut(&lilo_id) {
            stitch_id.clone_into(&mut loaded.stitch_id);
            let mut updated_flags = None;
            if let Some(want) = state.wanted.get(&lilo_id) {
                if want.flags != loaded.flags {
                    loaded.flags = want.flags;
                    updated_flags = Some(want.flags);
                }
                loaded.access = want.access.clone();
            }
            let access = loaded.access.clone();
            if access != SiteAccessConfig::All || updated_flags.is_some() {
                apply_post_load = Some((stitch_id.to_owned(), access, updated_flags));
            }
            if let Some(page) = loaded.devtools_page.clone() {
                let url = format!("chrome-extension://{stitch_id}/{page}");
                for &tab_id in state.devtools.keys() {
                    devtools_to_open.push((tab_id, lilo_id.clone(), url.clone()));
                }
            }
        } else if !stitch_id.is_empty() {
            // Unloaded before load completed: remove from Stitch immediately.
            remove_orphan = Some(stitch_id.to_owned());
        }
    }

    let handle = ProfileHandle::from_raw(profile);
    if let Some(orphan) = remove_orphan {
        let _ = handle.remove_extension(&orphan);
        return true;
    }
    if let Some((sid, access, flags)) = apply_post_load {
        if let Some(flags) = flags {
            let _ = handle.set_extension_flags(&sid, flags.to_sdk());
        }
        if access != SiteAccessConfig::All {
            apply_access(profile, &sid, &access);
        }
    }
    for (tab_id, lilo_id, url) in devtools_to_open {
        if let Some(view) = create_devtools_view(profile, &url, tab_id) {
            let mut profiles = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(dt) = profiles
                .as_mut()
                .and_then(|map| map.get_mut(&profile))
                .and_then(|s| s.devtools.get_mut(&tab_id))
            {
                dt.extension_views.push((lilo_id, view));
            } else {
                drop(profiles);
                let _ = ViewHandle::from_raw(view).destroy();
            }
        }
    }
    true
}

/// The engine's id of `lilo_id`: empty while it loads, none when nothing was submitted or its load failed.
pub fn stitch_id(profile: u64, lilo_id: &str) -> Option<String> {
    let profiles = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
    let state = profiles.as_ref()?.get(&profile)?;
    let id = state.extensions.get(lilo_id)?.stitch_id.clone();
    drop(profiles);
    Some(id)
}

/// What a profile's event asks of the app, once the stores answered what they hold.
#[derive(Debug)]
pub enum Asked {
    /// The load of the extension `id` ended.
    Loaded {
        id: String,
        error: Option<String>,
    },
    Call(Call),
}

/// An extension's call, or a notice of what it changed, which takes no answer.
#[derive(Debug)]
pub struct Call {
    pub notice: bool,
    /// What `answer_reply` takes.
    pub reply: u64,
    /// See `handle_event`.
    pub directive: Vec<u8>,
    pub method: String,
    pub args: String,
    pub tab: i32,
}

/// Hears an event of `profile`; none when nothing is left to do.
pub fn receive(profile: u64, core: Option<&Core>, event: HostEvent) -> Option<Asked> {
    if event.kind == STITCH_EVENT_DONE {
        let id = {
            let profiles = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
            let state = profiles.as_ref()?.get(&profile)?;
            let id = state.pending_loads.get(&event.id)?.clone();
            drop(profiles);
            id
        };
        let failed = event.error_domain != 0 || event.name.is_empty();
        handle_done(profile, event.id, &event.name, failed);
        return Some(Asked::Loaded {
            id,
            error: failed.then_some(event.error_message),
        });
    }
    let notice = event.kind == STITCH_EVENT_EXTENSION_NOTICE;
    if !notice && event.kind != STITCH_EVENT_EXTENSION_CALL {
        return None;
    }
    let reply = event.reply.map_or(0, ReplyHandle::take_raw);
    let directive = handle_event(
        profile,
        core,
        notice,
        reply,
        &event.name,
        &event.method,
        &event.text,
        event.tab,
    );
    (!directive.is_empty()).then_some(Asked::Call(Call {
        notice,
        reply,
        directive,
        method: event.method,
        args: event.text,
        tab: event.tab,
    }))
}

/// Sends a targeted host extension event (`action.onClicked`, `contextMenus.onClicked`, etc.)
/// resolving Lilo's extension ID to Stitch's internal ID.
pub fn send_event(profile: u64, lilo_id: &str, name: &str, args_json: &str) -> bool {
    let stitch_id = {
        let profiles = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
        profiles
            .as_ref()
            .and_then(|map| map.get(&profile))
            .and_then(|s| s.extensions.get(lilo_id))
            .map(|e| e.stitch_id.clone())
            .filter(|id| !id.is_empty())
    };
    let Some(stitch_id) = stitch_id else {
        return false;
    };
    ProfileHandle::from_raw(profile)
        .send_extension_event(&stitch_id, name, args_json)
        .is_ok()
}

// MARK: - Fail-Closed Data Event Publishing

/// Publishes a host data event to eligible listeners in `profile` via
/// `stitch_profile_publish_extension_data_event`.
///
/// **Fail-closed:**
/// - Private visits (`is_private_source == true`) and private profiles (`state.is_private == true`)
///   NEVER publish `history.*` or `sessions.onChanged`.
/// - Only allowlisted Stitch data event names are accepted.
pub fn publish_data_event(
    profile: u64,
    name: &str,
    args_json: &str,
    is_private_source: bool,
) -> bool {
    if profile == 0 || !ALLOWED_DATA_EVENTS.contains(&name) {
        return false;
    }
    let is_regular_only = name.starts_with("history.") || name == "sessions.onChanged";
    if is_regular_only && (is_private_source || is_private_profile(profile)) {
        return false;
    }
    // Validate JSON array payload before crossing into Stitch.
    let Ok(Value::Array(_)) = json::parse(args_json.as_bytes()) else {
        return false;
    };

    #[cfg(test)]
    {
        PUBLISHED_TEST_EVENTS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((profile, name.to_owned(), args_json.to_owned()));
    }

    // SAFETY: `name` and `args_json` stay live for the duration of the call.
    unsafe {
        stitch_embed::stitch_profile_publish_extension_data_event(
            StitchProfile { raw: profile },
            stitch_text(name),
            stitch_text(args_json),
        ) == StitchStatus::Ok
    }
}

/// Translates a committed change emitted by `handler::Core` (`{"visited":...}`, `{"removed":...}`,
/// or `{"bookmarks":"...","args":[...]}`) and publishes it to `profile`.
pub fn publish_core_change(profile: u64, change_json: &[u8]) {
    if profile == 0 || change_json.is_empty() || is_private_profile(profile) {
        return;
    }
    // Fast prefix dispatch without parsing unrelated Core notices (`{"held":...}`, `{"saved":...}`).
    if change_json.starts_with(br#"{"visited":"#) {
        let Some(item_slice) = change_json
            .strip_prefix(br#"{"visited":"#)
            .and_then(|s| s.strip_suffix(b"}"))
        else {
            return;
        };
        let mut args = Vec::with_capacity(item_slice.len() + 2);
        args.push(b'[');
        args.extend_from_slice(item_slice);
        args.push(b']');
        if let Ok(args_str) = std::str::from_utf8(&args) {
            let _ = publish_data_event(profile, "history.onVisited", args_str, false);
        }
    } else if change_json.starts_with(br#"{"removed":"#) {
        let Some(removed_slice) = change_json
            .strip_prefix(br#"{"removed":"#)
            .and_then(|s| s.strip_suffix(b"}"))
        else {
            return;
        };
        let mut args = Vec::with_capacity(removed_slice.len() + 2);
        args.push(b'[');
        args.extend_from_slice(removed_slice);
        args.push(b']');
        if let Ok(args_str) = std::str::from_utf8(&args) {
            let _ = publish_data_event(profile, "history.onVisitRemoved", args_str, false);
        }
    } else if change_json.starts_with(br#"{"bookmarks":"#) {
        let Ok(parsed) = json::parse(change_json) else {
            return;
        };
        let Some(event) = parsed.get("bookmarks").and_then(Value::as_str) else {
            return;
        };
        let Some(args) = parsed.get("args") else {
            return;
        };
        let full_name = format!("bookmarks.{event}");
        let args_str = args.to_string();
        let _ = publish_data_event(profile, &full_name, &args_str, false);
    }
}

// MARK: - DevTools Extension Lifecycle (`STITCH_VIEW_DEVTOOLS`)

/// Opens hidden `STITCH_VIEW_DEVTOOLS` pages for all installed extensions declaring `devtools_page`
/// when DevTools opens on `inspected_tab_id`. Zero cost when DevTools is never opened.
pub fn devtools_open(profile: u64, inspected_tab_id: i32) -> u32 {
    if profile == 0 || inspected_tab_id <= 0 {
        return 0;
    }
    let targets: Vec<(String, String)> = {
        let mut profiles = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(state) = profiles.as_mut().and_then(|map| map.get_mut(&profile)) else {
            drop(profiles);
            return 0;
        };
        if state.devtools.contains_key(&inspected_tab_id) {
            drop(profiles);
            return 0;
        }
        state
            .devtools
            .insert(inspected_tab_id, DevToolsTabSession::default());
        state
            .extensions
            .iter()
            .filter_map(|(lilo_id, ext)| {
                if ext.stitch_id.is_empty() {
                    return None;
                }
                let page = ext.devtools_page.as_deref()?;
                Some((
                    lilo_id.clone(),
                    format!("chrome-extension://{}/{page}", ext.stitch_id),
                ))
            })
            .collect()
    };

    let mut created = 0u32;
    let mut opened_views = Vec::with_capacity(targets.len());
    for (lilo_id, url) in targets {
        if let Some(view) = create_devtools_view(profile, &url, inspected_tab_id) {
            opened_views.push((lilo_id, view));
            created += 1;
        }
    }

    let mut profiles = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(session) = profiles
        .as_mut()
        .and_then(|map| map.get_mut(&profile))
        .and_then(|state| state.devtools.get_mut(&inspected_tab_id))
    {
        session.extension_views.extend(opened_views);
    } else {
        drop(profiles);
        for (_, view) in opened_views {
            let _ = ViewHandle::from_raw(view).destroy();
        }
        return 0;
    }
    created
}

/// Destroys every `STITCH_VIEW_DEVTOOLS` page and clears all panels, sidebars, buttons and recorder
/// entries registered for `inspected_tab_id`.
pub fn devtools_close(profile: u64, inspected_tab_id: i32) {
    let removed = {
        let mut profiles = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
        profiles
            .as_mut()
            .and_then(|map| map.get_mut(&profile))
            .and_then(|state| state.devtools.remove(&inspected_tab_id))
    };
    if let Some(session) = removed {
        for (_, view) in session.extension_views {
            let _ = ViewHandle::from_raw(view).destroy();
        }
    }
}

/// Serializes the current DevTools extension UI state for `inspected_tab_id`.
pub fn devtools_state_json(profile: u64, inspected_tab_id: i32) -> Vec<u8> {
    let profiles = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(session) = profiles
        .as_ref()
        .and_then(|map| map.get(&profile))
        .and_then(|state| state.devtools.get(&inspected_tab_id))
    else {
        return br#"{"panels":[],"sidebars":[],"buttons":[],"recorderPlugins":[],"recorderViews":[]}"#
            .to_vec();
    };
    let mut out = Vec::with_capacity(256);
    out.extend_from_slice(br#"{"panels":["#);
    for (i, p) in session.panels.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        out.extend_from_slice(br#"{"panelId":"#);
        json::string(&mut out, &p.panel_id);
        out.extend_from_slice(br#","extensionId":"#);
        json::string(&mut out, &p.extension_id);
        out.extend_from_slice(br#","tabId":"#);
        json::integer(&mut out, u64::try_from(p.tab_id).unwrap_or(0));
        out.extend_from_slice(br#","title":"#);
        json::string(&mut out, &p.title);
        out.extend_from_slice(br#","iconPath":"#);
        json::string(&mut out, &p.icon_path);
        out.extend_from_slice(br#","pagePath":"#);
        json::string(&mut out, &p.page_path);
        out.extend_from_slice(br#","url":"#);
        json::string(&mut out, &p.url);
        out.push(b'}');
    }
    out.extend_from_slice(br#"],"sidebars":["#);
    for (i, s) in session.sidebars.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        out.extend_from_slice(br#"{"paneId":"#);
        json::string(&mut out, &s.pane_id);
        out.extend_from_slice(br#","hostPanel":"#);
        json::string(&mut out, &s.host_panel);
        out.extend_from_slice(br#","extensionId":"#);
        json::string(&mut out, &s.extension_id);
        out.extend_from_slice(br#","title":"#);
        json::string(&mut out, &s.title);
        out.extend_from_slice(br#","height":"#);
        json::string(&mut out, &s.height);
        out.extend_from_slice(br#","rootTitle":"#);
        json::string(&mut out, &s.root_title);
        if let Some(expr) = &s.expression {
            out.extend_from_slice(br#","expression":"#);
            json::string(&mut out, expr);
        }
        if let Some(obj) = &s.json_object {
            out.extend_from_slice(br#","jsonObject":"#);
            json::string(&mut out, obj);
        }
        if let Some(url) = &s.page_url {
            out.extend_from_slice(br#","pageUrl":"#);
            json::string(&mut out, url);
        }
        out.push(b'}');
    }
    out.extend_from_slice(br#"],"buttons":["#);
    for (i, b) in session.buttons.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        out.extend_from_slice(br#"{"buttonId":"#);
        json::string(&mut out, &b.button_id);
        out.extend_from_slice(br#","panelId":"#);
        json::string(&mut out, &b.panel_id);
        out.extend_from_slice(br#","extensionId":"#);
        json::string(&mut out, &b.extension_id);
        out.extend_from_slice(br#","iconPath":"#);
        json::string(&mut out, &b.icon_path);
        out.extend_from_slice(br#","tooltipText":"#);
        json::string(&mut out, &b.tooltip_text);
        out.extend_from_slice(br#","disabled":"#);
        out.extend_from_slice(if b.disabled { b"true" } else { b"false" });
        out.push(b'}');
    }
    out.extend_from_slice(br#"],"recorderPlugins":["#);
    for (i, r) in session.recorder_plugins.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        out.extend_from_slice(br#"{"extensionId":"#);
        json::string(&mut out, &r.extension_id);
        out.extend_from_slice(br#","name":"#);
        json::string(&mut out, &r.name);
        out.extend_from_slice(br#","mediaType":"#);
        json::string(&mut out, &r.media_type);
        out.push(b'}');
    }
    out.extend_from_slice(br#"],"recorderViews":["#);
    for (i, r) in session.recorder_views.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        out.extend_from_slice(br#"{"viewId":"#);
        json::string(&mut out, &r.view_id);
        out.extend_from_slice(br#","extensionId":"#);
        json::string(&mut out, &r.extension_id);
        out.extend_from_slice(br#","title":"#);
        json::string(&mut out, &r.title);
        out.extend_from_slice(br#","pagePath":"#);
        json::string(&mut out, &r.page_path);
        out.extend_from_slice(br#","url":"#);
        json::string(&mut out, &r.url);
        out.push(b'}');
    }
    out.push(b']');
    if let Some(active) = &session.active_panel_id {
        out.extend_from_slice(br#","activePanelId":"#);
        json::string(&mut out, active);
    }
    if let Some(active_rec) = &session.active_recorder_view_id {
        out.extend_from_slice(br#","activeRecorderViewId":"#);
        json::string(&mut out, active_rec);
    }
    out.push(b'}');
    drop(profiles);
    out
}

// MARK: - Batched Tab Placement with STITCH_EXTENSION_TAB_INDEX_SHIFT

/// Applies a snapshot of tab placements atomically via `stitch_profile_place_tabs_for_mute`.
///
/// Automatically detects neighbor tabs whose `index` shifted within the same window and tags them
/// with `STITCH_EXTENSION_TAB_INDEX_SHIFT` to avoid spurious `tabs.onMoved` events.
pub fn place_tabs(profile: u64, placements_json: &[u8], mute_reply_raw: u64) -> bool {
    let Ok(Value::Array(items)) = json::parse(placements_json) else {
        return false;
    };
    let mut incoming: Vec<(u64, PlacedTab)> = Vec::with_capacity(items.len());
    for item in items {
        let Some(view) = item
            .get("view")
            .and_then(Value::as_f64)
            .filter(|&v| v > 0.0 && v.is_finite())
        else {
            continue;
        };
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "validated positive handle"
        )]
        let view = view as u64;
        let window = item.get("window").and_then(Value::as_i64).unwrap_or(0);
        let index = item.get("index").and_then(Value::as_i64).unwrap_or(0);
        let opener = item.get("opener").and_then(Value::as_i64).unwrap_or(-1);
        let group = item.get("group").and_then(Value::as_i64).unwrap_or(-1);
        let split_view = item.get("splitView").and_then(Value::as_i64).unwrap_or(-1);
        let flags = item.get("flags").and_then(Value::as_i64).unwrap_or(0);
        incoming.push((
            view,
            PlacedTab {
                window: i32::try_from(window).unwrap_or(0),
                index: i32::try_from(index).unwrap_or(0),
                opener: i32::try_from(opener).unwrap_or(-1),
                group: i32::try_from(group).unwrap_or(-1),
                split_view: i32::try_from(split_view).unwrap_or(-1),
                flags: u32::try_from(flags).unwrap_or(0),
            },
        ));
    }

    place(profile, incoming, mute_reply_raw)
}

/// Tells the engine where the loaded tabs of `profile` are, those that changed alone. A change of the muted flag
/// silences the page, on behalf of the extension whose call `mute_reply_raw` is.
pub fn place(profile: u64, incoming: Vec<(u64, PlacedTab)>, mute_reply_raw: u64) -> bool {
    let batch = compute_placement_batch(profile, &incoming, mute_reply_raw != 0);
    if batch.is_empty() {
        return true;
    }

    // SAFETY: `batch` slice is readable for its length during the call.
    let status = unsafe {
        stitch_embed::stitch_profile_place_tabs_for_mute(
            StitchProfile { raw: profile },
            batch.as_ptr(),
            batch.len(),
            StitchReply {
                raw: mute_reply_raw,
            },
        )
    };
    if status == StitchStatus::Ok {
        let mut profiles = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(state) = profiles.as_mut().and_then(|map| map.get_mut(&profile)) {
            let live_views: HashSet<u64> = incoming.iter().map(|&(v, _)| v).collect();
            state.last_placements.retain(|v, _| live_views.contains(v));
            for (view, placed) in incoming {
                state.last_placements.insert(view, placed);
            }
        }
        drop(profiles);
        true
    } else {
        false
    }
}

/// Computes the minimal `StitchTabPlacement` batch for `incoming`, tagging shifted neighbors with
/// `STITCH_EXTENSION_TAB_INDEX_SHIFT`.
fn compute_placement_batch(
    profile: u64,
    incoming: &[(u64, PlacedTab)],
    force_all_changed: bool,
) -> Vec<StitchTabPlacement> {
    let profiles = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(state) = profiles.as_ref().and_then(|map| map.get(&profile)) else {
        return incoming
            .iter()
            .map(|&(view, placed)| StitchTabPlacement {
                view: StitchView { raw: view },
                tab: placed.to_raw(false),
            })
            .collect();
    };

    // Identify tabs whose index changed within the same window. If multiple tabs shifted by the
    // same delta (+/- 1) because another tab moved, inserted, or closed, mark shifted neighbors.
    let mut moved_in_window: HashMap<i32, Vec<(u64, i32, i32)>> = HashMap::new();
    let mut window_has_structural_change: HashSet<i32> = HashSet::new();
    let incoming_views: HashSet<u64> = incoming.iter().map(|&(v, _)| v).collect();
    for (&prev_view, prev_tab) in &state.last_placements {
        if !incoming_views.contains(&prev_view) {
            window_has_structural_change.insert(prev_tab.window);
        }
    }
    for &(view, tab) in incoming {
        match state.last_placements.get(&view) {
            None => {
                window_has_structural_change.insert(tab.window);
            }
            Some(prev) if prev.window != tab.window => {
                window_has_structural_change.insert(prev.window);
                window_has_structural_change.insert(tab.window);
            }
            Some(prev) if prev.index != tab.index => {
                moved_in_window
                    .entry(tab.window)
                    .or_default()
                    .push((view, prev.index, tab.index));
            }
            _ => {}
        }
    }

    // For a pure intra-window move (no add/remove/cross-window move), the single tab with the
    // largest index jump is the moved tab; neighbors shifting by 1 get STITCH_EXTENSION_TAB_INDEX_SHIFT.
    // For a structural change (insert/remove), every remaining tab that shifted by +/- 1 is a neighbor.
    let mut shifted_views: HashSet<u64> = HashSet::new();
    for (window, moves) in &moved_in_window {
        if window_has_structural_change.contains(window) {
            for &(view, old_idx, new_idx) in moves {
                if (new_idx - old_idx).abs() == 1 {
                    shifted_views.insert(view);
                }
            }
        } else if moves.len() >= 2 {
            // Find the primary moved tab (largest |delta|; if tied, e.g. 2-tab swap, pick the first).
            let primary = moves
                .iter()
                .max_by_key(|&&(_, old_idx, new_idx)| (new_idx - old_idx).abs())
                .map(|&(v, _, _)| v);
            for &(view, old_idx, new_idx) in moves {
                if Some(view) != primary && (new_idx - old_idx).abs() == 1 {
                    shifted_views.insert(view);
                }
            }
        }
    }

    let mut batch = Vec::new();
    for &(view, tab) in incoming {
        let prev = state.last_placements.get(&view);
        if !force_all_changed && prev == Some(&tab) {
            continue;
        }
        let is_shift =
            shifted_views.contains(&view) || (tab.flags & STITCH_EXTENSION_TAB_INDEX_SHIFT != 0);
        batch.push(StitchTabPlacement {
            view: StitchView { raw: view },
            tab: tab.to_raw(is_shift),
        });
    }
    drop(profiles);
    batch
}

// MARK: - Chrome Web Store confirmation

/// Resolves a pending `webstorePrivate.beginInstallWithManifest3` prompt.
pub fn webstore_confirm(profile: u64, ext_id: &str, reply_raw: u64, approved: bool) -> bool {
    let mut profiles = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(state) = profiles.as_mut().and_then(|map| map.get_mut(&profile)) else {
        drop(profiles);
        let _ = answer_reply(reply_raw, true, "\"unknown_error\"");
        return false;
    };
    if approved {
        let Some(pending) = state.webstore_pending.get_mut(ext_id) else {
            drop(profiles);
            let _ = answer_reply(reply_raw, true, "\"unknown_error\"");
            return false;
        };
        pending.approved = true;
        drop(profiles);
        let _ = answer_reply(reply_raw, true, "\"\"");
        true
    } else {
        state.webstore_pending.remove(ext_id);
        drop(profiles);
        let _ = answer_reply(reply_raw, true, "\"user_cancelled\"");
        true
    }
}

/// Returns whether `ext_id` has an approved `beginInstallWithManifest3` in `profile` (for tests).
#[cfg(test)]
fn has_webstore_approval(profile: u64, ext_id: &str) -> bool {
    let profiles = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
    profiles
        .as_ref()
        .and_then(|map| map.get(&profile))
        .and_then(|s| s.webstore_pending.get(ext_id))
        .is_some_and(|p| p.approved)
}

// MARK: - Event Dispatch (STITCH_EVENT_EXTENSION_CALL / STITCH_EVENT_EXTENSION_NOTICE)

fn parse_webstore_manifest(details: &Value<'_>) -> Result<PendingWebStoreInstall, &'static str> {
    let raw_manifest = details
        .get("manifest")
        .and_then(Value::as_str)
        .ok_or("manifest_error")?;
    if raw_manifest.len() > MAX_MANIFEST_BYTES {
        return Err("manifest_error");
    }
    let parsed = json::parse(raw_manifest.as_bytes()).map_err(|_| "manifest_error")?;
    let mv = parsed
        .get("manifest_version")
        .and_then(Value::as_i64)
        .or_else(|| {
            parsed
                .get("manifest_version")
                .and_then(Value::as_str)
                .and_then(|s| s.parse().ok())
        })
        .unwrap_or(0);
    if mv != 3 {
        return Err("manifest_error");
    }
    let localized_name = details
        .get("localizedName")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let manifest_name = parsed
        .get("name")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let raw_name = localized_name.or(manifest_name).ok_or("manifest_error")?;
    let name: String = raw_name
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(75)
        .collect();
    let version = parsed
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("0.0.0")
        .to_owned();
    let icon_url = details
        .get("iconUrl")
        .or_else(|| details.get("iconData"))
        .and_then(Value::as_str)
        .filter(|u| u.starts_with("https://") || u.starts_with("data:image/"))
        .unwrap_or_default()
        .to_owned();

    let permissions: Vec<String> = parsed
        .get("permissions")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();

    let mut seen_hosts = HashSet::new();
    let mut host_permissions = Vec::new();
    if let Some(arr) = parsed.get("host_permissions").and_then(Value::as_array) {
        for item in arr.iter().filter_map(Value::as_str) {
            if seen_hosts.insert(item.to_owned()) {
                host_permissions.push(item.to_owned());
            }
        }
    }
    if let Some(scripts) = parsed.get("content_scripts").and_then(Value::as_array) {
        for script in scripts {
            if let Some(matches) = script.get("matches").and_then(Value::as_array) {
                for item in matches.iter().filter_map(Value::as_str) {
                    if seen_hosts.insert(item.to_owned()) {
                        host_permissions.push(item.to_owned());
                    }
                }
            }
        }
    }
    if let Some(matches) = parsed
        .get("externally_connectable")
        .and_then(|ec| ec.get("matches"))
        .and_then(Value::as_array)
    {
        for item in matches.iter().filter_map(Value::as_str) {
            if seen_hosts.insert(item.to_owned()) {
                host_permissions.push(item.to_owned());
            }
        }
    }

    Ok(PendingWebStoreInstall {
        name,
        version,
        icon_url,
        permissions,
        host_permissions,
        approved: false,
    })
}

fn handle_webstore_call(profile: u64, reply_raw: u64, method: &str, args: &[Value<'_>]) -> Vec<u8> {
    match method {
        "webstorePrivate.beginInstallWithManifest3" => {
            let Some(details) = args.first() else {
                let _ = answer_reply(reply_raw, true, "\"invalid_id\"");
                return Vec::new();
            };
            let id = details.get("id").and_then(Value::as_str).unwrap_or("");
            if !valid_extension_id(id) {
                let _ = answer_reply(reply_raw, true, "\"invalid_id\"");
                return Vec::new();
            }
            let review = match parse_webstore_manifest(details) {
                Ok(review) => review,
                Err(code) => {
                    let mut quoted = Vec::with_capacity(code.len() + 2);
                    json::string(&mut quoted, code);
                    let _ = answer_reply(
                        reply_raw,
                        true,
                        std::str::from_utf8(&quoted).unwrap_or("\"manifest_error\""),
                    );
                    return Vec::new();
                }
            };
            {
                let mut profiles = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
                let Some(state) = profiles.as_mut().and_then(|map| map.get_mut(&profile)) else {
                    drop(profiles);
                    let _ = answer_reply(reply_raw, true, "\"feature_disabled\"");
                    return Vec::new();
                };
                if state.extensions.contains_key(id)
                    || state.extensions.values().any(|e| e.stitch_id == id)
                {
                    drop(profiles);
                    let _ = answer_reply(reply_raw, true, "\"already_installed\"");
                    return Vec::new();
                }
                // One agreed to whose page left before it asked for the package starts over.
                if state.webstore_pending.get(id).is_some_and(|p| !p.approved) {
                    drop(profiles);
                    let _ = answer_reply(reply_raw, true, "\"install_in_progress\"");
                    return Vec::new();
                }
                if state.webstore_pending.len() >= MAX_PENDING_WEBSTORE {
                    drop(profiles);
                    let _ = answer_reply(reply_raw, true, "\"install_in_progress\"");
                    return Vec::new();
                }
                state.webstore_pending.insert(id.to_owned(), review.clone());
            }

            let mut out = Vec::with_capacity(256);
            out.extend_from_slice(br#"{"action":"webstoreBeginInstall","id":"#);
            json::string(&mut out, id);
            out.extend_from_slice(br#","name":"#);
            json::string(&mut out, &review.name);
            out.extend_from_slice(br#","version":"#);
            json::string(&mut out, &review.version);
            out.extend_from_slice(br#","iconUrl":"#);
            json::string(&mut out, &review.icon_url);
            out.extend_from_slice(br#","permissions":["#);
            for (i, perm) in review.permissions.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                json::string(&mut out, perm);
            }
            out.extend_from_slice(br#"],"hostPermissions":["#);
            for (i, host) in review.host_permissions.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                json::string(&mut out, host);
            }
            out.extend_from_slice(b"]}");
            out
        }
        "webstorePrivate.completeInstall" => {
            let id = args.first().and_then(Value::as_str).unwrap_or("");
            if !valid_extension_id(id) {
                let _ = answer_reply(reply_raw, false, "Invalid extension id.");
                return Vec::new();
            }
            let approved = {
                let mut profiles = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
                profiles
                    .as_mut()
                    .and_then(|map| map.get_mut(&profile))
                    .is_some_and(|state| {
                        let ok = state.webstore_pending.get(id).is_some_and(|p| p.approved);
                        if ok {
                            state.webstore_pending.remove(id);
                        }
                        ok
                    })
            };
            if !approved {
                let _ = answer_reply(reply_raw, false, "Install was not approved by user.");
                return Vec::new();
            }
            let mut out = Vec::with_capacity(96);
            out.extend_from_slice(br#"{"action":"webstoreCompleteInstall","id":"#);
            json::string(&mut out, id);
            out.push(b'}');
            out
        }
        "management.uninstall" => {
            let id = args.first().and_then(Value::as_str).unwrap_or("");
            if !valid_extension_id(id) {
                let _ = answer_reply(reply_raw, false, "Invalid extension id.");
                return Vec::new();
            }
            let show_confirm = args
                .get(1)
                .and_then(|o| o.get("showConfirmDialog"))
                .and_then(|v| match v {
                    Value::Bool(b) => Some(*b),
                    _ => None,
                })
                .unwrap_or(false);
            let mut out = Vec::with_capacity(128);
            out.extend_from_slice(
                br#"{"action":"managementUninstall","caller":"chrome-webstore","id":"#,
            );
            json::string(&mut out, id);
            out.extend_from_slice(br#","showConfirmDialog":"#);
            out.extend_from_slice(if show_confirm { b"true" } else { b"false" });
            out.push(b'}');
            out
        }
        "management.setEnabled" => {
            let id = args.first().and_then(Value::as_str).unwrap_or("");
            if !valid_extension_id(id) {
                let _ = answer_reply(reply_raw, false, "Invalid extension id.");
                return Vec::new();
            }
            let enabled = args.get(1) == Some(&Value::Bool(true));
            let mut out = Vec::with_capacity(128);
            out.extend_from_slice(
                br#"{"action":"managementSetEnabled","caller":"chrome-webstore","id":"#,
            );
            json::string(&mut out, id);
            out.extend_from_slice(br#","enabled":"#);
            out.extend_from_slice(if enabled { b"true" } else { b"false" });
            out.push(b'}');
            out
        }
        _ => {
            let _ = answer_reply(
                reply_raw,
                false,
                &format!("Access to {method} is not allowed in this context."),
            );
            Vec::new()
        }
    }
}

/// Translates direct `history.*` and `bookmarks.*` Stitch extension calls into `handler::Core`
/// actions and answers Stitch directly without bouncing to Swift.
fn try_handle_core_data_call(
    core: &Core,
    reply_raw: u64,
    method: &str,
    args: &[Value<'_>],
) -> bool {
    let mut payload = Vec::with_capacity(128);
    payload.extend_from_slice(br#"{"action":"#);
    json::string(&mut payload, method);
    payload.extend_from_slice(br#","payload":"#);

    match method {
        "history.search"
        | "history.getVisits"
        | "history.addUrl"
        | "history.deleteUrl"
        | "history.deleteRange"
        | "bookmarks.create" => {
            if let Some(first) = args.first() {
                payload.extend_from_slice(first.to_string().as_bytes());
            } else {
                payload.extend_from_slice(b"{}");
            }
        }
        "history.deleteAll" | "bookmarks.getTree" => {
            payload.extend_from_slice(b"{}");
        }
        "bookmarks.get" => match args.first() {
            Some(Value::String(id)) => {
                payload.extend_from_slice(br#"{"id":"#);
                json::string(&mut payload, id);
                payload.push(b'}');
            }
            Some(Value::Array(ids)) => {
                payload.extend_from_slice(br#"{"ids":"#);
                payload.extend_from_slice(Value::Array(ids.clone()).to_string().as_bytes());
                payload.push(b'}');
            }
            _ => payload.extend_from_slice(b"{}"),
        },
        "bookmarks.getChildren"
        | "bookmarks.getSubTree"
        | "bookmarks.remove"
        | "bookmarks.removeTree" => {
            let id = args.first().and_then(Value::as_str).unwrap_or("");
            payload.extend_from_slice(br#"{"id":"#);
            json::string(&mut payload, id);
            payload.push(b'}');
        }
        "bookmarks.getRecent" => {
            let n = args.first().and_then(Value::as_i64).unwrap_or(0);
            payload.extend_from_slice(br#"{"numberOfItems":"#);
            payload.extend_from_slice(n.to_string().as_bytes());
            payload.push(b'}');
        }
        "bookmarks.search" => match args.first() {
            Some(Value::String(query)) => {
                payload.extend_from_slice(br#"{"query":"#);
                json::string(&mut payload, query);
                payload.push(b'}');
            }
            Some(obj @ Value::Object(_)) => {
                payload.extend_from_slice(obj.to_string().as_bytes());
            }
            _ => payload.extend_from_slice(b"{}"),
        },
        "bookmarks.move" | "bookmarks.update" => {
            let id = args.first().and_then(Value::as_str).unwrap_or("");
            payload.extend_from_slice(br#"{"id":"#);
            json::string(&mut payload, id);
            if let Some(Value::Object(entries)) = args.get(1) {
                for (k, v) in entries {
                    payload.push(b',');
                    json::string(&mut payload, k);
                    payload.push(b':');
                    payload.extend_from_slice(v.to_string().as_bytes());
                }
            }
            payload.push(b'}');
        }
        _ => return false,
    }
    payload.push(b'}');

    let reply = core.handle(&payload);
    if reply.starts_with(br#"{"error":"#) {
        let err_msg = json::parse(&reply)
            .ok()
            .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_owned))
            .unwrap_or_else(|| "Extension store operation failed.".to_owned());
        let _ = answer_reply(reply_raw, false, &err_msg);
    } else if reply.is_empty() {
        let _ = answer_reply(reply_raw, true, "null");
    } else {
        let text = std::str::from_utf8(&reply).unwrap_or("null");
        let _ = answer_reply(reply_raw, true, text);
    }
    true
}

fn handle_devtools_notice(
    state: &mut ProfileState,
    extension_id: &str,
    method: &str,
    args: &[Value<'_>],
) -> Vec<u8> {
    let first = args.first().unwrap_or(&Value::Null);
    let mut target_tab_id = first
        .get("tabId")
        .and_then(Value::as_i64)
        .and_then(|n| i32::try_from(n).ok())
        .filter(|&t| t > 0);

    // If tabId is omitted (e.g. sidebarSetHeight, panelShow, openResource, recorder.*), find the
    // DevTools session owning the referenced panel/pane/button/view, or the sole open session.
    if target_tab_id.is_none() {
        let panel_id = first.get("panelId").and_then(Value::as_str);
        let pane_id = first.get("paneId").and_then(Value::as_str);
        let button_id = first.get("buttonId").and_then(Value::as_str);
        let view_id = first.get("viewId").and_then(Value::as_str);
        for (&tab_id, dt) in &state.devtools {
            let matched = panel_id.is_some_and(|pid| dt.panels.iter().any(|p| p.panel_id == pid))
                || pane_id.is_some_and(|pid| dt.sidebars.iter().any(|s| s.pane_id == pid))
                || button_id.is_some_and(|bid| dt.buttons.iter().any(|b| b.button_id == bid))
                || view_id.is_some_and(|vid| dt.recorder_views.iter().any(|v| v.view_id == vid));
            if matched {
                target_tab_id = Some(tab_id);
                break;
            }
        }
        if target_tab_id.is_none() && state.devtools.len() == 1 {
            target_tab_id = state.devtools.keys().next().copied();
        }
    }

    let tab_id = target_tab_id.unwrap_or(-1);
    if let Some(dt) = state.devtools.get_mut(&tab_id) {
        match method {
            "devtools.panels.create" => {
                let panel_id = first
                    .get("panelId")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let url = first
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                if !panel_id.is_empty()
                    && url.starts_with("chrome-extension://")
                    && dt.panels.len() < MAX_DEVTOOLS_ITEMS
                {
                    dt.panels.push(DevToolsPanel {
                        panel_id,
                        extension_id: extension_id.to_owned(),
                        tab_id,
                        title: first
                            .get("title")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                        icon_path: first
                            .get("iconPath")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                        page_path: first
                            .get("pagePath")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                        url,
                    });
                }
            }
            "devtools.panels.createSidebarPane" => {
                let pane_id = first
                    .get("paneId")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                if !pane_id.is_empty() && dt.sidebars.len() < MAX_DEVTOOLS_ITEMS {
                    dt.sidebars.push(DevToolsSidebarPane {
                        pane_id,
                        host_panel: first
                            .get("hostPanel")
                            .and_then(Value::as_str)
                            .unwrap_or("elements")
                            .to_owned(),
                        extension_id: extension_id.to_owned(),
                        title: first
                            .get("title")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                        height: String::new(),
                        expression: None,
                        json_object: None,
                        root_title: String::new(),
                        page_url: None,
                    });
                }
            }
            "devtools.panels.sidebarSetHeight" => {
                let pane_id = first.get("paneId").and_then(Value::as_str).unwrap_or("");
                if let Some(pane) = dt.sidebars.iter_mut().find(|s| s.pane_id == pane_id) {
                    first
                        .get("height")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .clone_into(&mut pane.height);
                }
            }
            "devtools.panels.sidebarSetExpression" => {
                let pane_id = first.get("paneId").and_then(Value::as_str).unwrap_or("");
                if let Some(pane) = dt.sidebars.iter_mut().find(|s| s.pane_id == pane_id) {
                    pane.expression = first
                        .get("expression")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    pane.json_object = None;
                    pane.page_url = None;
                    first
                        .get("rootTitle")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .clone_into(&mut pane.root_title);
                }
            }
            "devtools.panels.sidebarSetObject" => {
                let pane_id = first.get("paneId").and_then(Value::as_str).unwrap_or("");
                if let Some(pane) = dt.sidebars.iter_mut().find(|s| s.pane_id == pane_id) {
                    pane.json_object = first
                        .get("jsonObject")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    pane.expression = None;
                    pane.page_url = None;
                    first
                        .get("rootTitle")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .clone_into(&mut pane.root_title);
                }
            }
            "devtools.panels.sidebarSetPage" => {
                let pane_id = first.get("paneId").and_then(Value::as_str).unwrap_or("");
                let url = first
                    .get("url")
                    .and_then(Value::as_str)
                    .filter(|u| u.starts_with("chrome-extension://"));
                if let (Some(pane), Some(url)) =
                    (dt.sidebars.iter_mut().find(|s| s.pane_id == pane_id), url)
                {
                    pane.page_url = Some(url.to_owned());
                    pane.expression = None;
                    pane.json_object = None;
                }
            }
            "devtools.panels.panelShow" => {
                let panel_id = first.get("panelId").and_then(Value::as_str).unwrap_or("");
                if !panel_id.is_empty() {
                    dt.active_panel_id = Some(panel_id.to_owned());
                }
            }
            "devtools.panels.createStatusBarButton" => {
                let button_id = first
                    .get("buttonId")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                if !button_id.is_empty() && dt.buttons.len() < MAX_DEVTOOLS_ITEMS {
                    dt.buttons.push(DevToolsStatusButton {
                        button_id,
                        panel_id: first
                            .get("panelId")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                        extension_id: extension_id.to_owned(),
                        icon_path: first
                            .get("iconPath")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                        tooltip_text: first
                            .get("tooltipText")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                        disabled: first.get("disabled") == Some(&Value::Bool(true)),
                    });
                }
            }
            "devtools.panels.buttonUpdate" => {
                let button_id = first.get("buttonId").and_then(Value::as_str).unwrap_or("");
                if let Some(btn) = dt.buttons.iter_mut().find(|b| b.button_id == button_id) {
                    if let Some(icon) = first.get("iconPath").and_then(Value::as_str) {
                        icon.clone_into(&mut btn.icon_path);
                    }
                    if let Some(tip) = first.get("tooltipText").and_then(Value::as_str) {
                        tip.clone_into(&mut btn.tooltip_text);
                    }
                    if let Some(Value::Bool(disabled)) = first.get("disabled") {
                        btn.disabled = *disabled;
                    }
                }
            }
            "devtools.recorder.registerPlugin" => {
                if dt.recorder_plugins.len() < MAX_DEVTOOLS_ITEMS {
                    dt.recorder_plugins.push(DevToolsRecorderPlugin {
                        extension_id: extension_id.to_owned(),
                        name: first
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                        media_type: first
                            .get("mediaType")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                    });
                }
            }
            "devtools.recorder.createView" => {
                let view_id = first
                    .get("viewId")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let url = first
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                if !view_id.is_empty()
                    && url.starts_with("chrome-extension://")
                    && dt.recorder_views.len() < MAX_DEVTOOLS_ITEMS
                {
                    dt.recorder_views.push(DevToolsRecorderView {
                        view_id,
                        extension_id: extension_id.to_owned(),
                        title: first
                            .get("title")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                        page_path: first
                            .get("pagePath")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                        url,
                    });
                }
            }
            "devtools.recorder.viewShow" => {
                let view_id = first.get("viewId").and_then(Value::as_str).unwrap_or("");
                if !view_id.is_empty() {
                    dt.active_recorder_view_id = Some(view_id.to_owned());
                }
            }
            "devtools.panels.openResource" => {}
            _ => return Vec::new(),
        }
    }

    let mut out = Vec::with_capacity(256);
    out.extend_from_slice(br#"{"action":"devtoolsNotice","method":"#);
    json::string(&mut out, method);
    out.extend_from_slice(br#","extensionId":"#);
    json::string(&mut out, extension_id);
    out.extend_from_slice(br#","tabId":"#);
    if tab_id >= 0 {
        json::integer(&mut out, tab_id.cast_unsigned().into());
    } else {
        out.extend_from_slice(b"-1");
    }
    out.extend_from_slice(br#","data":"#);
    out.extend_from_slice(first.to_string().as_bytes());
    out.push(b'}');
    out
}

fn resolve_side_panel_url(
    ext: &LoadedExtension,
    sp: Option<&ExtensionSidePanel>,
    tab_id: Option<i32>,
) -> Option<String> {
    let tab_opt = tab_id.and_then(|t| sp.and_then(|s| s.tabs.get(&t)));
    let global_opt = sp.and_then(|s| s.global.as_ref());
    let enabled = tab_opt
        .and_then(|o| o.enabled)
        .or_else(|| global_opt.and_then(|o| o.enabled))
        .unwrap_or_else(|| ext.side_panel_default_path.is_some());
    if !enabled {
        return None;
    }
    let path = tab_opt
        .and_then(|o| o.path.as_deref())
        .or_else(|| global_opt.and_then(|o| o.path.as_deref()))
        .or(ext.side_panel_default_path.as_deref())?;
    let safe = safe_relative_path(path)?;
    if ext.stitch_id.is_empty() {
        return None;
    }
    Some(format!("chrome-extension://{}/{safe}", ext.stitch_id))
}

fn handle_side_panel_notice(
    state: &mut ProfileState,
    extension_id: &str,
    method: &str,
    args: &[Value<'_>],
) -> Vec<u8> {
    let first = args.first().unwrap_or(&Value::Null);
    let sp = state
        .side_panels
        .entry(extension_id.to_owned())
        .or_default();
    match method {
        "sidePanel.setOptions" => {
            let tab_id = first
                .get("tabId")
                .and_then(Value::as_i64)
                .and_then(|n| i32::try_from(n).ok());
            let path = first
                .get("path")
                .and_then(Value::as_str)
                .and_then(safe_relative_path);
            let enabled = first.get("enabled").and_then(|v| match v {
                Value::Bool(b) => Some(*b),
                _ => None,
            });
            if let Some(tab_id) = tab_id {
                if sp.tabs.len() < MAX_SIDE_PANEL_TABS || sp.tabs.contains_key(&tab_id) {
                    let entry = sp.tabs.entry(tab_id).or_insert_with(|| SidePanelOption {
                        path: None,
                        enabled: Some(true),
                    });
                    if let Some(p) = path {
                        entry.path = Some(p);
                    }
                    if let Some(e) = enabled {
                        entry.enabled = Some(e);
                    }
                }
            } else {
                let entry = sp.global.get_or_insert(SidePanelOption {
                    path: None,
                    enabled: Some(true),
                });
                if let Some(p) = path {
                    entry.path = Some(p);
                }
                if let Some(e) = enabled {
                    entry.enabled = Some(e);
                }
            }
        }
        "sidePanel.setPanelBehavior" => {
            if let Some(Value::Bool(open_on_click)) = first.get("openPanelOnActionClick") {
                sp.open_on_action_click = *open_on_click;
            }
        }
        "sidePanel.open" | "sidePanel.close" => {}
        _ => return Vec::new(),
    }

    let tab_id = first
        .get("tabId")
        .and_then(Value::as_i64)
        .and_then(|n| i32::try_from(n).ok());
    let window_id = first
        .get("windowId")
        .and_then(Value::as_i64)
        .and_then(|n| i32::try_from(n).ok());
    let resolved_url = state
        .extensions
        .get(extension_id)
        .and_then(|ext| resolve_side_panel_url(ext, state.side_panels.get(extension_id), tab_id));
    let open_on_click = state
        .side_panels
        .get(extension_id)
        .is_some_and(|s| s.open_on_action_click);

    let mut out = Vec::with_capacity(256);
    out.extend_from_slice(br#"{"action":"sidePanelNotice","method":"#);
    json::string(&mut out, method);
    out.extend_from_slice(br#","extensionId":"#);
    json::string(&mut out, extension_id);
    out.extend_from_slice(br#","openPanelOnActionClick":"#);
    out.extend_from_slice(if open_on_click { b"true" } else { b"false" });
    if let Some(url) = resolved_url {
        out.extend_from_slice(br#","url":"#);
        json::string(&mut out, &url);
    }
    if let Some(t) = tab_id {
        out.extend_from_slice(br#","tabId":"#);
        out.extend_from_slice(t.to_string().as_bytes());
    }
    if let Some(w) = window_id {
        out.extend_from_slice(br#","windowId":"#);
        out.extend_from_slice(w.to_string().as_bytes());
    }
    out.push(b'}');
    out
}

/// Returns JSON `{"openOnActionClick":bool,"enabled":bool,"url":string|null}` for `lilo_id`.
pub fn side_panel_info_json(profile: u64, lilo_id: &str, tab_id: Option<i32>) -> Vec<u8> {
    let profiles = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(state) = profiles.as_ref().and_then(|map| map.get(&profile)) else {
        return br#"{"openOnActionClick":false,"enabled":false,"url":null}"#.to_vec();
    };
    let sp = state.side_panels.get(lilo_id);
    let open_on_click = sp.is_some_and(|s| s.open_on_action_click);
    let url = state
        .extensions
        .get(lilo_id)
        .and_then(|ext| resolve_side_panel_url(ext, sp, tab_id));
    drop(profiles);
    let mut out = Vec::with_capacity(128);
    out.extend_from_slice(br#"{"openOnActionClick":"#);
    out.extend_from_slice(if open_on_click { b"true" } else { b"false" });
    out.extend_from_slice(br#","enabled":"#);
    out.extend_from_slice(if url.is_some() { b"true" } else { b"false" });
    out.extend_from_slice(br#","url":"#);
    if let Some(url) = url {
        json::string(&mut out, &url);
    } else {
        out.extend_from_slice(b"null");
    }
    out.push(b'}');
    out
}

/// Central Rust router for `STITCH_EVENT_EXTENSION_CALL` and `STITCH_EVENT_EXTENSION_NOTICE`.
///
/// Returns either an empty buffer (completely handled in Rust, including replying to Stitch) or a
/// compact JSON UI directive for the thin Swift AppKit presentation glue.
#[expect(
    clippy::too_many_arguments,
    reason = "matches StitchEvent extension fields directly"
)]
pub fn handle_event(
    profile: u64,
    core: Option<&Core>,
    is_notice: bool,
    reply_raw: u64,
    caller_stitch_id: &str,
    method: &str,
    args_json: &str,
    tab: i32,
) -> Vec<u8> {
    let parsed_args = json::parse(args_json.as_bytes()).ok();
    let args: &[Value<'_>] = parsed_args
        .as_ref()
        .and_then(Value::as_array)
        .unwrap_or(&[]);

    // 1. Profile privacy preference notices (empty extension id).
    if is_notice && caller_stitch_id.is_empty() {
        let mut profiles = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(state) = profiles.as_mut().and_then(|map| map.get_mut(&profile)) {
            let mode = args.first().map(Value::to_string);
            let controlled = args.get(1) == Some(&Value::Bool(true));
            match method {
                "privacy.cookieControls" => {
                    state.privacy.cookie_mode = mode;
                    state.privacy.cookie_controlled = controlled;
                }
                "privacy.safeBrowsing" => {
                    state.privacy.safety_mode = mode;
                    state.privacy.safety_controlled = controlled;
                }
                _ => {}
            }
        }
        drop(profiles);
        return Vec::new();
    }

    // 2. Host-verified Chrome Web Store calls (`chrome-webstore`).
    if caller_stitch_id == "chrome-webstore" {
        if is_notice {
            return Vec::new();
        }
        return handle_webstore_call(profile, reply_raw, method, args);
    }

    // 3. Resolve Stitch extension ID to Lilo extension ID from our trusted profile map.
    let lilo_id = {
        let profiles = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
        profiles
            .as_ref()
            .and_then(|map| map.get(&profile))
            .and_then(|s| s.lilo_id_for_stitch(caller_stitch_id).map(str::to_owned))
    };
    let Some(lilo_id) = lilo_id else {
        if !is_notice {
            let _ = answer_reply(reply_raw, false, &format!("{method} is not available"));
        }
        return Vec::new();
    };

    // 4. Direct Rust data-store calls (`history.*`, `bookmarks.*`) answered in-process.
    if !is_notice
        && let Some(core) = core
        && try_handle_core_data_call(core, reply_raw, method, args)
    {
        return Vec::new();
    }

    // 5. Notices owned by Rust state machines (`action.openPopup`, `sidePanel.*`, `devtools.*`).
    if is_notice {
        if method == "action.openPopup" {
            let Some(details) = args.first() else {
                return Vec::new();
            };
            let popup = details.get("popup").and_then(Value::as_str).unwrap_or("");
            let expected_prefix = format!("chrome-extension://{caller_stitch_id}/");
            // Fail-closed: only open popup URLs belonging to the calling extension.
            if !popup.starts_with(&expected_prefix) {
                return Vec::new();
            }
            let window_id = details
                .get("windowId")
                .and_then(Value::as_i64)
                .unwrap_or(-1);
            let tab_id = details
                .get("tabId")
                .and_then(Value::as_i64)
                .unwrap_or_else(|| i64::from(tab));
            let incognito = details.get("incognito") == Some(&Value::Bool(true));
            let mut out = Vec::with_capacity(256);
            out.extend_from_slice(br#"{"action":"openPopup","extensionId":"#);
            json::string(&mut out, &lilo_id);
            out.extend_from_slice(br#","url":"#);
            json::string(&mut out, popup);
            out.extend_from_slice(br#","windowId":"#);
            out.extend_from_slice(window_id.to_string().as_bytes());
            out.extend_from_slice(br#","tabId":"#);
            out.extend_from_slice(tab_id.to_string().as_bytes());
            out.extend_from_slice(br#","incognito":"#);
            out.extend_from_slice(if incognito { b"true" } else { b"false" });
            out.push(b'}');
            return out;
        }
        if method.starts_with("devtools.") {
            let mut profiles = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
            let res = profiles
                .as_mut()
                .and_then(|map| map.get_mut(&profile))
                .map(|state| handle_devtools_notice(state, &lilo_id, method, args))
                .unwrap_or_default();
            drop(profiles);
            return res;
        }
        if method.starts_with("sidePanel.") {
            let mut profiles = PROFILES.lock().unwrap_or_else(PoisonError::into_inner);
            let res = profiles
                .as_mut()
                .and_then(|map| map.get_mut(&profile))
                .map(|state| handle_side_panel_notice(state, &lilo_id, method, args))
                .unwrap_or_default();
            drop(profiles);
            return res;
        }
    }

    // 6. Forward remaining UI/window/tab calls & notices to thin Swift glue with resolved Lilo ID.
    let mut out = Vec::with_capacity(96);
    out.extend_from_slice(br#"{"action":"forward","extensionId":"#);
    json::string(&mut out, &lilo_id);
    out.push(b'}');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_profile_id() -> u64 {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(900_000);
        NEXT.fetch_add(1, Ordering::Relaxed)
    }

    #[test]
    fn resume_flag_is_set_only_for_regular_startup_never_incognito_or_fresh_install() {
        let flags = UserFlags {
            file_access: true,
            incognito: true,
            user_scripts: true,
        };
        assert_eq!(
            compute_load_flags(flags, true, false),
            STITCH_EXTENSION_FILE_ACCESS
                | STITCH_EXTENSION_INCOGNITO
                | STITCH_EXTENSION_USER_SCRIPTS
                | STITCH_EXTENSION_RESUME
        );
        // Fresh install on regular profile omits STITCH_EXTENSION_RESUME.
        assert_eq!(
            compute_load_flags(flags, false, false),
            STITCH_EXTENSION_FILE_ACCESS
                | STITCH_EXTENSION_INCOGNITO
                | STITCH_EXTENSION_USER_SCRIPTS
        );
        // Private/incognito profile NEVER sets STITCH_EXTENSION_RESUME even if requested.
        assert_eq!(
            compute_load_flags(flags, true, true),
            STITCH_EXTENSION_FILE_ACCESS
                | STITCH_EXTENSION_INCOGNITO
                | STITCH_EXTENSION_USER_SCRIPTS
        );
    }

    #[test]
    fn chrome_webstore_begin_confirm_cancel_complete_uninstall_and_set_enabled() {
        let profile = test_profile_id();
        register_profile(profile, false, None);
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let manifest = r#"{"manifest_version":3,"name":"React DevTools","version":"5.0.0","permissions":["tabs","storage"],"host_permissions":["https://example.com/*"]}"#;
        let begin_args = format!(
            r#"[{{"id":"{id}","localizedName":"React DevTools","iconUrl":"https://lh3.googleusercontent.com/icon.png","manifest":{}}}]"#,
            String::from_utf8({
                let mut b = Vec::new();
                json::string(&mut b, manifest);
                b
            })
            .unwrap()
        );

        // 1. completeInstall before beginInstall approval is refused (fail-closed).
        let unapproved = handle_event(
            profile,
            None,
            false,
            0,
            "chrome-webstore",
            "webstorePrivate.completeInstall",
            &format!(r#"["{id}"]"#),
            -1,
        );
        assert!(
            unapproved.is_empty(),
            "unapproved completeInstall must fail closed"
        );

        // 2. beginInstallWithManifest3 produces a native install confirmation directive.
        let begin_dir = handle_event(
            profile,
            None,
            false,
            0,
            "chrome-webstore",
            "webstorePrivate.beginInstallWithManifest3",
            &begin_args,
            -1,
        );
        let parsed = json::parse(&begin_dir).expect("json directive");
        assert_eq!(
            parsed.get("action").and_then(Value::as_str),
            Some("webstoreBeginInstall")
        );
        assert_eq!(parsed.get("id").and_then(Value::as_str), Some(id));
        assert_eq!(
            parsed.get("name").and_then(Value::as_str),
            Some("React DevTools")
        );

        // 3. Cancel drops pending install and blocks completeInstall.
        assert!(webstore_confirm(profile, id, 0, false));
        assert!(!has_webstore_approval(profile, id));
        assert!(
            handle_event(
                profile,
                None,
                false,
                0,
                "chrome-webstore",
                "webstorePrivate.completeInstall",
                &format!(r#"["{id}"]"#),
                -1,
            )
            .is_empty()
        );

        // 4. Begin again -> Approve -> completeInstall succeeds and consumes approval.
        let begin_again = handle_event(
            profile,
            None,
            false,
            0,
            "chrome-webstore",
            "webstorePrivate.beginInstallWithManifest3",
            &begin_args,
            -1,
        );
        assert!(!begin_again.is_empty());
        assert!(webstore_confirm(profile, id, 0, true));
        assert!(has_webstore_approval(profile, id));
        // The page left before it asked for the package: another one asks anew.
        let store = "chrome-webstore";
        let begin = "webstorePrivate.beginInstallWithManifest3";
        let anew = handle_event(profile, None, false, 0, store, begin, &begin_args, -1);
        assert!(!anew.is_empty());
        assert!(!has_webstore_approval(profile, id));
        assert!(webstore_confirm(profile, id, 0, true));
        let complete = handle_event(
            profile,
            None,
            false,
            0,
            "chrome-webstore",
            "webstorePrivate.completeInstall",
            &format!(r#"["{id}"]"#),
            -1,
        );
        let complete_parsed = json::parse(&complete).expect("complete directive");
        assert_eq!(
            complete_parsed.get("action").and_then(Value::as_str),
            Some("webstoreCompleteInstall")
        );
        assert!(!has_webstore_approval(profile, id), "approval is one-shot");

        // 5. management.uninstall & management.setEnabled produce clean directives.
        let uninstall = handle_event(
            profile,
            None,
            false,
            0,
            "chrome-webstore",
            "management.uninstall",
            &format!(r#"["{id}",{{"showConfirmDialog":true}}]"#),
            -1,
        );
        let u_parsed = json::parse(&uninstall).expect("uninstall directive");
        assert_eq!(
            u_parsed.get("action").and_then(Value::as_str),
            Some("managementUninstall")
        );
        assert_eq!(u_parsed.get("showConfirmDialog"), Some(&Value::Bool(true)));

        let set_enabled = handle_event(
            profile,
            None,
            false,
            0,
            "chrome-webstore",
            "management.setEnabled",
            &format!(r#"["{id}",false]"#),
            -1,
        );
        let e_parsed = json::parse(&set_enabled).expect("setEnabled directive");
        assert_eq!(
            e_parsed.get("action").and_then(Value::as_str),
            Some("managementSetEnabled")
        );
        assert_eq!(e_parsed.get("enabled"), Some(&Value::Bool(false)));

        unregister_profile(profile);
    }

    #[test]
    fn devtools_notices_track_panels_sidebars_buttons_recorder_and_clean_up_on_close() {
        let profile = test_profile_id();
        register_profile(profile, false, None);
        let ext_id = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        {
            let mut profiles = PROFILES.lock().unwrap();
            let state = profiles.as_mut().unwrap().get_mut(&profile).unwrap();
            state.extensions.insert(
                ext_id.to_owned(),
                LoadedExtension {
                    path: "/tmp/react-devtools".to_owned(),
                    version: "1.0".to_owned(),
                    flags: UserFlags::default(),
                    access: SiteAccessConfig::All,
                    stitch_id: ext_id.to_owned(),
                    devtools_page: Some("devtools.html".to_owned()),
                    side_panel_default_path: None,
                },
            );
            state.devtools.insert(42, DevToolsTabSession::default());
            drop(profiles);
        }

        let create_panel = format!(
            r#"[{{"panelId":"panel-1","tabId":42,"title":"Components","iconPath":"icon.png","pagePath":"panel.html","url":"chrome-extension://{ext_id}/panel.html"}}]"#
        );
        let dir = handle_event(
            profile,
            None,
            true,
            0,
            ext_id,
            "devtools.panels.create",
            &create_panel,
            -1,
        );
        assert!(String::from_utf8_lossy(&dir).contains(r#""action":"devtoolsNotice""#));

        let _ = handle_event(
            profile,
            None,
            true,
            0,
            ext_id,
            "devtools.panels.createSidebarPane",
            r#"[{"paneId":"sidebar-1","hostPanel":"elements","tabId":42,"title":"Props"}]"#,
            -1,
        );
        let _ = handle_event(
            profile,
            None,
            true,
            0,
            ext_id,
            "devtools.panels.sidebarSetHeight",
            r#"[{"paneId":"sidebar-1","height":"240px"}]"#,
            -1,
        );
        let _ = handle_event(
            profile,
            None,
            true,
            0,
            ext_id,
            "devtools.panels.sidebarSetObject",
            r#"[{"paneId":"sidebar-1","jsonObject":"{\"a\":1}","rootTitle":"State"}]"#,
            -1,
        );
        let _ = handle_event(
            profile,
            None,
            true,
            0,
            ext_id,
            "devtools.panels.createStatusBarButton",
            r#"[{"panelId":"panel-1","buttonId":"btn-1","iconPath":"b.png","tooltipText":"Inspect","disabled":false}]"#,
            -1,
        );
        let _ = handle_event(
            profile,
            None,
            true,
            0,
            ext_id,
            "devtools.panels.buttonUpdate",
            r#"[{"buttonId":"btn-1","iconPath":"b2.png","tooltipText":"Paused","disabled":true}]"#,
            -1,
        );
        let _ = handle_event(
            profile,
            None,
            true,
            0,
            ext_id,
            "devtools.panels.panelShow",
            r#"[{"panelId":"panel-1"}]"#,
            -1,
        );
        let _ = handle_event(
            profile,
            None,
            true,
            0,
            ext_id,
            "devtools.recorder.registerPlugin",
            r#"[{"name":"Replay","mediaType":"application/json"}]"#,
            -1,
        );

        let snapshot = String::from_utf8(devtools_state_json(profile, 42)).unwrap();
        assert!(snapshot.contains(r#""title":"Components""#), "{snapshot}");
        assert!(snapshot.contains(r#""height":"240px""#), "{snapshot}");
        assert!(snapshot.contains(r#""rootTitle":"State""#), "{snapshot}");
        assert!(snapshot.contains(r#""tooltipText":"Paused""#), "{snapshot}");
        assert!(snapshot.contains(r#""disabled":true"#), "{snapshot}");
        assert!(
            snapshot.contains(r#""activePanelId":"panel-1""#),
            "{snapshot}"
        );
        assert!(snapshot.contains(r#""name":"Replay""#), "{snapshot}");

        // Close destroys session and drops all state (zero cost when DevTools is closed).
        devtools_close(profile, 42);
        let after_close = String::from_utf8(devtools_state_json(profile, 42)).unwrap();
        assert_eq!(
            after_close,
            r#"{"panels":[],"sidebars":[],"buttons":[],"recorderPlugins":[],"recorderViews":[]}"#
        );

        unregister_profile(profile);
    }

    #[test]
    fn action_open_popup_validates_extension_origin_and_preserves_incognito() {
        let profile = test_profile_id();
        register_profile(profile, false, None);
        let ext_id = "cccccccccccccccccccccccccccccccc";
        {
            let mut profiles = PROFILES.lock().unwrap();
            profiles
                .as_mut()
                .unwrap()
                .get_mut(&profile)
                .unwrap()
                .extensions
                .insert(
                    ext_id.to_owned(),
                    LoadedExtension {
                        path: "/tmp/ext".to_owned(),
                        version: "1.0".to_owned(),
                        flags: UserFlags {
                            incognito: true,
                            ..UserFlags::default()
                        },
                        access: SiteAccessConfig::All,
                        stitch_id: ext_id.to_owned(),
                        devtools_page: None,
                        side_panel_default_path: None,
                    },
                );
        }

        // Cross-extension / spoofed popup URL is dropped (fail-closed).
        let spoofed = handle_event(
            profile,
            None,
            true,
            0,
            ext_id,
            "action.openPopup",
            r#"[{"popup":"chrome-extension://dddddddddddddddddddddddddddddddd/popup.html","windowId":2,"tabId":9,"incognito":true}]"#,
            9,
        );
        assert!(spoofed.is_empty(), "cross-extension popup must be rejected");

        // Own popup URL in private window succeeds and preserves incognito=true.
        let valid = handle_event(
            profile,
            None,
            true,
            0,
            ext_id,
            "action.openPopup",
            &format!(
                r#"[{{"popup":"chrome-extension://{ext_id}/popup.html","windowId":2,"tabId":9,"incognito":true}}]"#
            ),
            9,
        );
        let parsed = json::parse(&valid).expect("popup directive");
        assert_eq!(
            parsed.get("action").and_then(Value::as_str),
            Some("openPopup")
        );
        assert_eq!(parsed.get("incognito"), Some(&Value::Bool(true)));
        assert_eq!(parsed.get("windowId").and_then(Value::as_i64), Some(2));
        assert_eq!(parsed.get("tabId").and_then(Value::as_i64), Some(9));

        unregister_profile(profile);
    }

    #[test]
    fn data_event_publishing_is_fail_closed_for_private_visits_and_private_profiles() {
        let regular = test_profile_id();
        let private = test_profile_id();
        register_profile(regular, false, None);
        register_profile(private, true, None);
        PUBLISHED_TEST_EVENTS.lock().unwrap().clear();

        // Private visit on regular profile MUST NOT publish history.onVisited.
        assert!(!publish_data_event(
            regular,
            "history.onVisited",
            r#"[{"id":"1","url":"https://secret.example/"}]"#,
            true
        ));
        // Private profile MUST NOT publish history.onVisited or sessions.onChanged.
        assert!(!publish_data_event(
            private,
            "history.onVisited",
            r#"[{"id":"2","url":"https://secret.example/"}]"#,
            false
        ));
        assert!(!publish_data_event(
            private,
            "sessions.onChanged",
            "[]",
            false
        ));
        // Unknown event name is rejected.
        assert!(!publish_data_event(
            regular,
            "tabs.onArbitrary",
            "[]",
            false
        ));

        // Non-private visit on regular profile passes guard and reaches publish layer.
        // (Status from Stitch is Gone for synthetic handle, so we check PUBLISHED_TEST_EVENTS.)
        let _ = publish_data_event(
            regular,
            "history.onVisited",
            r#"[{"id":"3","url":"https://example.com/"}]"#,
            false,
        );
        let recorded: Vec<_> = PUBLISHED_TEST_EVENTS
            .lock()
            .unwrap()
            .iter()
            .filter(|(p, _, _)| *p == regular || *p == private)
            .cloned()
            .collect();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].0, regular);
        assert_eq!(recorded[0].1, "history.onVisited");
        assert!(recorded[0].2.contains("https://example.com/"));

        unregister_profile(regular);
        unregister_profile(private);
    }

    #[test]
    fn place_tabs_marks_shifted_neighbors_with_index_shift_flag() {
        let profile = test_profile_id();
        register_profile(profile, false, None);
        let tab = |index: i32| PlacedTab {
            window: 1,
            index,
            opener: -1,
            group: -1,
            split_view: -1,
            flags: 0,
        };
        {
            let mut profiles = PROFILES.lock().unwrap();
            let state = profiles.as_mut().unwrap().get_mut(&profile).unwrap();
            state.last_placements.insert(10, tab(0));
            state.last_placements.insert(20, tab(1));
            state.last_placements.insert(30, tab(2));
            drop(profiles);
        }

        // Move tab 30 from index 2 to index 0: tabs 10 and 20 merely shifted +1.
        let batch =
            compute_placement_batch(profile, &[(30, tab(0)), (10, tab(1)), (20, tab(2))], false);
        assert_eq!(batch.len(), 3);
        let flags_of = |view: u64| batch.iter().find(|p| p.view.raw == view).unwrap().tab.flags;
        assert_eq!(
            flags_of(30) & STITCH_EXTENSION_TAB_INDEX_SHIFT,
            0,
            "moved tab must emit onMoved"
        );
        assert_ne!(
            flags_of(10) & STITCH_EXTENSION_TAB_INDEX_SHIFT,
            0,
            "shifted neighbor 10 suppresses spurious onMoved"
        );
        assert_ne!(
            flags_of(20) & STITCH_EXTENSION_TAB_INDEX_SHIFT,
            0,
            "shifted neighbor 20 suppresses spurious onMoved"
        );

        unregister_profile(profile);
    }
}
