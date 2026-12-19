//! Each window's chrome page: lilo-core posts the sidebar's events to it (`stateSeq`-numbered) and drains
//! pure-data UI commands directly through `stitch_sdk::app` (V8 <-> Rust in 2 hops), forwarding only
//! AppKit-only actions to the Swift host. Pages live on the Stitch thread, as does this.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{c_int, c_void};
use std::ptr;

#[cfg(not(test))]
use stitch_sdk::app::UiPageHandle;
use stitch_sdk::app::{App, AppBuilder, CommandError, Plugin};
#[cfg(test)]
use stitch_sdk::app::{splice_state_seq, wire};
use stitch_sdk::json::{self, Value};

use crate::{LiloApp, LiloCore, LiloSettings, handler};

const RECEIVE: &str = "__liloHost.receive";

/// Sentinel errors returned by Rust command plugins to hand a message back to Swift or defer it during boot.
const FALLBACK: &str = "\0fallback";
const DEFER: &str = "\0defer";

/// Settings keys whose changes trigger AppKit, WebKit, content-blocker or menu side effects in Swift.
const SWIFT_SETTING_KEYS: &[&str] = &[
    "pinnedExtensions",
    "contentBlockerEnabled",
    "contentBlockerAllowedDomains",
    "hiddenElements",
    "sendGPC",
    "preventCrossSiteTracking",
    "httpsOnly",
    "minimumFontSize",
    "fullRefreshRate",
    "autoplayPolicy",
    "lifecyclePreset",
    "tabPosition",
    "addressPlacement",
    "autoDeviceSwitching",
    "meetingCard",
    "folderAutoLockMinutes",
    "locale",
    "theme",
    "appIcon",
    "seasonalAppIcon",
    "showDevelopMenu",
    "littleWindowHotKey",
    "agentControlEnabled",
    "blockerTrackers",
    "blockerCookieNotices",
    "blockerAnnoyances",
    "blockerBadware",
    "blockerRegional",
];

fn needs_swift_setting_hook(key: &str) -> bool {
    key.starts_with("terminal") || SWIFT_SETTING_KEYS.contains(&key)
}

#[derive(Debug, Default)]
struct Window {
    page: u64,
    seq: u64,
    hidden: bool,
    skipped: bool,
    scratch: String,
    /// True for full browser windows (not Little windows), which receive `settingsLoaded` broadcasts.
    receives_settings: bool,
}

/// Scoped dispatch state active only during a synchronous `dispatch_one` call on the Stitch thread.
#[derive(Clone, Copy)]
struct DispatchCtx {
    window: u64,
    core: *const handler::Core,
    settings: *const LiloSettings,
    app: *const handler::app::AppCore,
    raw_ptr: *const u8,
    raw_len: usize,
}

impl DispatchCtx {
    const EMPTY: Self = Self {
        window: 0,
        core: ptr::null(),
        settings: ptr::null(),
        app: ptr::null(),
        raw_ptr: ptr::null(),
        raw_len: 0,
    };

    /// # Safety
    /// Valid only while `CtxGuard` is alive for the current `dispatch_one` call.
    unsafe fn core<'a>(self) -> Result<&'a handler::Core, String> {
        if self.core.is_null() {
            return Err(DEFER.to_owned());
        }
        // SAFETY: `lilo_chrome_drain` / `lilo_chrome_flush` borrows `*core` for the call duration.
        Ok(unsafe { &*self.core })
    }

    /// # Safety
    /// Valid only while `CtxGuard` is alive for the current `dispatch_one` call.
    unsafe fn settings<'a>(self) -> Result<&'a LiloSettings, String> {
        if self.settings.is_null() {
            return Err(DEFER.to_owned());
        }
        // SAFETY: `lilo_chrome_drain` / `lilo_chrome_flush` borrows `*settings` for the call duration.
        Ok(unsafe { &*self.settings })
    }

    /// # Safety
    /// Valid only while `CtxGuard` is alive for the current `dispatch_one` call.
    unsafe fn app<'a>(self) -> Result<&'a handler::app::AppCore, String> {
        if self.app.is_null() {
            return Err(DEFER.to_owned());
        }
        // SAFETY: `lilo_chrome_drain` / `lilo_chrome_flush` borrows `*app` for the call duration.
        Ok(unsafe { &*self.app })
    }

    /// # Safety
    /// Valid only while `CtxGuard` is alive for the current `dispatch_one` call.
    const unsafe fn raw<'a>(self) -> &'a [u8] {
        // SAFETY: points to the `json` slice passed to `dispatch_one` for its call duration.
        unsafe { crate::bytes(self.raw_ptr, self.raw_len) }
    }
}

struct CtxGuard(DispatchCtx);

impl CtxGuard {
    fn enter(ctx: DispatchCtx) -> Self {
        let prev = CTX.replace(ctx);
        Self(prev)
    }
}

impl Drop for CtxGuard {
    fn drop(&mut self) {
        CTX.set(self.0);
    }
}

thread_local! {
    static WINDOWS: RefCell<HashMap<u64, Window>> = RefCell::default();
    /// Pure-data commands buffered by Stitch page handle during boot, surviving `coreWindow` 0 -> N assignment.
    static PENDING: RefCell<HashMap<u64, Vec<(String, String)>>> = RefCell::default();
    static CTX: Cell<DispatchCtx> = const { Cell::new(DispatchCtx::EMPTY) };
    static APP: RefCell<App> = RefCell::new(build_app());
}

fn payload_of<'v>(message: &'v Value<'_>) -> &'v Value<'v> {
    message.get("payload").unwrap_or(&Value::Null)
}

struct SettingsPlugin;

impl Plugin for SettingsPlugin {
    fn name(&self) -> &'static str {
        "lilo-settings"
    }

    fn setup(&mut self, app: &mut AppBuilder) {
        app.allow_channel("lilo")
            .command("lilo", "getSettings", |_action, _msg, out| {
                // SAFETY: called synchronously under `CtxGuard`.
                let settings = unsafe { CTX.get().settings() }?;
                settings.write_loaded_json(out);
                Ok(())
            })
            .command("lilo", "setSetting", |_action, msg, _out| {
                let payload = payload_of(msg);
                let Some(key) = payload.get("key").and_then(Value::as_str) else {
                    return Ok(());
                };
                if needs_swift_setting_hook(key) {
                    return Err(FALLBACK.to_owned());
                }
                let Some(value) = payload.get("value").and_then(Value::as_str) else {
                    return Ok(());
                };
                // SAFETY: called synchronously under `CtxGuard`.
                let settings = unsafe { CTX.get().settings() }?;
                if settings.set_with_defaults(key, value) {
                    let mut event = Vec::with_capacity(256);
                    settings.write_loaded_json(&mut event);
                    broadcast_full_windows(&event);
                }
                Ok(())
            });
    }
}

struct PermissionsPlugin;

impl Plugin for PermissionsPlugin {
    fn name(&self) -> &'static str {
        "lilo-permissions"
    }

    fn setup(&mut self, app: &mut AppBuilder) {
        app.allow_channel("lilo")
            .command("lilo", "getSitePermissions", |_action, msg, out| {
                // SAFETY: called synchronously under `CtxGuard`.
                let core = unsafe { CTX.get().core() }?;
                let origin = payload_of(msg).get("origin").and_then(Value::as_str);
                core.permissions_state(origin, out);
                Ok(())
            })
            .command("lilo", "setSitePermission", |_action, msg, out| {
                let payload = payload_of(msg);
                let (Some(origin), Some(kind)) = (
                    payload.get("origin").and_then(Value::as_str),
                    payload.get("type").and_then(Value::as_str),
                ) else {
                    return Ok(());
                };
                let allow = payload.get("allow").is_some_and(Value::truthy);
                if !allow && handler::permissions::needs_swift_revoke(kind) {
                    // Denying capture or location triggers `onSitePermissionRevoked` on live WebKit views in Swift.
                    return Err(FALLBACK.to_owned());
                }
                // SAFETY: called synchronously under `CtxGuard`.
                let core = unsafe { CTX.get().core() }?;
                core.set_permission(origin, kind, allow);
                core.permissions_state(None, out);
                Ok(())
            })
            .command("lilo", "revokeSitePermission", |_action, msg, out| {
                let Some(id) = payload_of(msg).get("id").and_then(Value::as_str) else {
                    return Ok(());
                };
                if let Some((kind, _)) = id.split_once(' ')
                    && handler::permissions::needs_swift_revoke(kind)
                {
                    // Revoking capture or location triggers `onSitePermissionRevoked` on live WebKit views in Swift.
                    return Err(FALLBACK.to_owned());
                }
                // SAFETY: called synchronously under `CtxGuard`.
                let core = unsafe { CTX.get().core() }?;
                let _ = core.revoke_permission(id);
                core.permissions_state(None, out);
                Ok(())
            });
    }
}

struct DownloadsPlugin;

impl Plugin for DownloadsPlugin {
    fn name(&self) -> &'static str {
        "lilo-downloads"
    }

    fn setup(&mut self, app: &mut AppBuilder) {
        app.allow_channel("lilo")
            .command("lilo", "requestDownloadsSnapshot", |_action, msg, out| {
                let ctx = CTX.get();
                // SAFETY: called synchronously under `CtxGuard`.
                let core = unsafe { ctx.core() }?;
                if !core.downloads_snapshot_json(ctx.window, payload_of(msg), out) {
                    // An in-progress download needs live speed/ETA augmentation from Swift's DownloadManager.
                    return Err(FALLBACK.to_owned());
                }
                Ok(())
            })
            .command("lilo", "eraseDownload", |_action, msg, _out| {
                let Some(id) = payload_of(msg).get("id").and_then(Value::as_i64) else {
                    return Ok(());
                };
                let ctx = CTX.get();
                // SAFETY: called synchronously under `CtxGuard`.
                let core = unsafe { ctx.core() }?;
                let Some(windows) = core.erase_private_download_direct(ctx.window, id) else {
                    // Non-private downloads emit `chrome.downloads.onErased`; active/interrupted ones need task/file cleanup.
                    return Err(FALLBACK.to_owned());
                };
                if !windows.is_empty() {
                    let event = format!(r#"{{"event":"downloadErased","id":{id}}}"#);
                    for window in windows {
                        send(window, event.as_bytes());
                    }
                }
                Ok(())
            });
    }
}

struct ZoomPlugin;

impl Plugin for ZoomPlugin {
    fn name(&self) -> &'static str {
        "lilo-zoom"
    }

    fn setup(&mut self, app: &mut AppBuilder) {
        app.allow_channel("lilo")
            .command("lilo", "getZoomLevels", |_action, _msg, out| {
                // SAFETY: called synchronously under `CtxGuard`.
                let core = unsafe { CTX.get().core() }?;
                out.extend_from_slice(&core.handle(br#"{"action":"zoom.state","payload":{}}"#));
                Ok(())
            });
    }
}

struct ArchivePlugin;

impl Plugin for ArchivePlugin {
    fn name(&self) -> &'static str {
        "lilo-archive"
    }

    fn setup(&mut self, app: &mut AppBuilder) {
        app.allow_channel("lilo")
            .command("lilo", "loadArchivedTabs", |_action, _msg, out| {
                let ctx = CTX.get();
                // SAFETY: called synchronously under `CtxGuard`.
                let core = unsafe { ctx.core() }?;
                if let Some((space, private)) = core.shown_space(ctx.window) {
                    out.extend_from_slice(&core.archive_state_json(ctx.window, space, private));
                } else {
                    out.extend_from_slice(br#"{"event":"archivedTabs","tabs":[],"favicons":{}}"#);
                }
                Ok(())
            })
            .command("lilo", "clearArchivedTabs", |_action, _msg, _out| {
                let ctx = CTX.get();
                // SAFETY: called synchronously under `CtxGuard`.
                let core = unsafe { ctx.core() }?;
                let Some((space, private)) = core.shown_space(ctx.window) else {
                    return Ok(());
                };
                let mut clear_msg = br#"{"action":"archive.clear","payload":{"space":"#.to_vec();
                handler::tabs::write_id(&mut clear_msg, space);
                clear_msg.extend_from_slice(b"}}");
                let _ = core.handle(&clear_msg);
                for window in core.windows_showing(space) {
                    let event = core.archive_state_json(window, space, private);
                    send(window, &event);
                }
                Ok(())
            });
    }
}

/// Splices `"window":<ctx.window>,` into the raw JSON object on `core` channel and runs it in `lilo-core`,
/// optionally forwarding any non-error JSON event reply back to the calling chrome page.
fn forward_core_with_window(reply_out: Option<&mut Vec<u8>>) -> Result<(), String> {
    let ctx = CTX.get();
    // SAFETY: called synchronously under `CtxGuard`.
    let core = unsafe { ctx.core() }?;
    // SAFETY: called synchronously under `CtxGuard`.
    let raw = unsafe { ctx.raw() };
    if raw.first() != Some(&b'{') {
        return Ok(());
    }
    let mut msg = Vec::with_capacity(raw.len() + 32);
    msg.extend_from_slice(br#"{"window":"#);
    json::integer(&mut msg, ctx.window);
    msg.push(b',');
    msg.extend_from_slice(&raw[1..]);
    let reply = core.handle(&msg);
    if let Some(out) = reply_out
        && !reply.is_empty()
        && !reply.starts_with(br#"{"error":"#)
    {
        out.extend_from_slice(&reply);
    }
    Ok(())
}

struct HistoryPlugin;

impl Plugin for HistoryPlugin {
    fn name(&self) -> &'static str {
        "lilo-history"
    }

    fn setup(&mut self, app: &mut AppBuilder) {
        app.allow_channel("core");
        for action in [
            "loadHistoryPage",
            "loadHistoryDiff",
            "deleteHistoryRows",
            "deleteHistorySite",
            "closeHistoryPage",
        ] {
            app.command("core", action, |_action, _msg, out| {
                forward_core_with_window(Some(out))
            });
        }
    }
}

struct SearchPlugin;

impl Plugin for SearchPlugin {
    fn name(&self) -> &'static str {
        "lilo-search"
    }

    fn setup(&mut self, app: &mut AppBuilder) {
        app.allow_channel("core").allow_channel("lilo");
        for action in [
            "searchCandidates",
            "searchHistory",
            "getRecentHistory",
            "deleteHistoryEntry",
        ] {
            app.command("core", action, |_action, _msg, out| {
                forward_core_with_window(Some(out))
            });
        }
        // Short-circuit empty, disabled, or custom-engine suggestion requests in 2 hops; only real HTTP fetches fall back to Swift.
        app.command("lilo", "searchSuggestions", |_action, msg, out| {
            let payload = payload_of(msg);
            let Some(query) = payload.get("query").and_then(Value::as_str) else {
                return Ok(());
            };
            let engine = payload
                .get("engine")
                .and_then(Value::as_str)
                .unwrap_or("google");
            let known_engine = matches!(engine, "google" | "bing" | "brave" | "duckduckgo");
            // SAFETY: called synchronously under `CtxGuard`.
            let enabled = unsafe { CTX.get().settings() }
                .map_or(true, LiloSettings::search_suggestions_enabled);
            if !enabled || query.trim().is_empty() || !known_engine {
                out.extend_from_slice(br#"{"event":"searchSuggestions","query":"#);
                json::string(out, query);
                out.extend_from_slice(br#","suggestions":[]}"#);
                return Ok(());
            }
            Err(FALLBACK.to_owned())
        });
        // Chrome omnibox keyword mode requires a space after the keyword: drop no-space inputs in Rust without Swift fan-out.
        for action in [
            "omniboxInputStarted",
            "omniboxInputChanged",
            "omniboxInputEntered",
            "omniboxDeleteSuggestion",
        ] {
            app.command("lilo", action, |_action, msg, _out| {
                let query = payload_of(msg)
                    .get("query")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if query.trim().contains(' ') {
                    return Err(FALLBACK.to_owned());
                }
                Ok(())
            });
        }
    }
}

struct BookmarksPlugin;

impl Plugin for BookmarksPlugin {
    fn name(&self) -> &'static str {
        "lilo-bookmarks"
    }

    fn setup(&mut self, app: &mut AppBuilder) {
        app.allow_channel("lilo");
        for action in ["bookmarkTab", "unbookmarkTab"] {
            app.command("lilo", action, |action, msg, _out| {
                let payload = payload_of(msg);
                let Some(id) = payload
                    .get("id")
                    .and_then(Value::as_str)
                    .and_then(handler::tabs::parse_id)
                else {
                    return Ok(());
                };
                let ctx = CTX.get();
                // SAFETY: called synchronously under `CtxGuard`.
                let core = unsafe { ctx.core() }?;
                if !core.can_bookmark_directly(ctx.window, id) {
                    // Closed bookmarks (undo toast), split panes (layout), and agent folders fall back to Swift.
                    return Err(FALLBACK.to_owned());
                }
                core.bookmark_tab_directly(id, action == "bookmarkTab");
                Ok(())
            });
        }
    }
}

struct SpacesPlugin;

impl SpacesPlugin {
    /// Applies a pure-metadata space mutation (icon/color/name/material/colorMode/updateSpace) in `AppCore`,
    /// syncs the active profile's `Core` space props, and broadcasts `spaceUpdated` to full windows.
    fn apply_metadata_update(payload: &Value<'_>) -> Result<(), String> {
        let Some(id) = payload
            .get("id")
            .and_then(Value::as_str)
            .and_then(handler::tabs::parse_id)
        else {
            return Ok(());
        };
        let ctx = CTX.get();
        // SAFETY: called synchronously under `CtxGuard`.
        let app_core = unsafe { ctx.app() }?;
        let Some(current_profile) = app_core.space_profile(id) else {
            return Ok(());
        };
        // SAFETY: called synchronously under `CtxGuard`.
        let agents =
            unsafe { ctx.settings() }.map_or_else(|_| Vec::new(), LiloSettings::agents_space_ids);
        if !agents.contains(&id)
            && payload
                .get("profileId")
                .and_then(Value::as_str)
                .and_then(handler::tabs::parse_id)
                .is_some_and(|target| target != current_profile)
        {
            return Err(FALLBACK.to_owned());
        }
        // SAFETY: called synchronously under `CtxGuard`.
        let core = unsafe { ctx.core() }?;
        if !core.has_space(id) {
            // Cross-profile space edit: Swift loads the target profile's store to sync its space props.
            return Err(FALLBACK.to_owned());
        }
        let mut event = Vec::with_capacity(256);
        if let Some(updated) = app_core.update_space_direct(payload, &mut event) {
            core.put_space_props(updated.id, updated.props);
            broadcast_full_windows(&event);
        }
        Ok(())
    }
}

impl Plugin for SpacesPlugin {
    fn name(&self) -> &'static str {
        "lilo-spaces"
    }

    fn setup(&mut self, app: &mut AppBuilder) {
        app.allow_channel("core")
            .command("core", "moveSpace", |_action, msg, _out| {
                let payload = payload_of(msg);
                let Some(id) = payload
                    .get("id")
                    .and_then(Value::as_str)
                    .and_then(handler::tabs::parse_id)
                else {
                    return Ok(());
                };
                #[expect(clippy::cast_possible_truncation, reason = "space indices fit in i64")]
                let Some(to_index) = payload
                    .get("toIndex")
                    .and_then(Value::as_f64)
                    .filter(|n| n.is_finite())
                    .map(|n| usize::try_from(n as i64).unwrap_or(0))
                else {
                    return Ok(());
                };
                let ctx = CTX.get();
                // SAFETY: called synchronously under `CtxGuard`.
                let app_core = unsafe { ctx.app() }?;
                // SAFETY: called synchronously under `CtxGuard`.
                let agents = unsafe { ctx.settings() }
                    .map_or_else(|_| Vec::new(), LiloSettings::agents_space_ids);
                let mut event = Vec::with_capacity(256);
                if app_core.move_space_direct(id, to_index, &agents, &mut event) {
                    broadcast_full_windows(&event);
                }
                Ok(())
            })
            .command("core", "reorderSpaces", |_action, msg, _out| {
                let ids: Vec<lilo_store::tabs::Id> = payload_of(msg)
                    .get("ids")
                    .and_then(Value::as_array)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|v| v.as_str().and_then(handler::tabs::parse_id))
                    .collect();
                if ids.is_empty() {
                    return Ok(());
                }
                let ctx = CTX.get();
                // SAFETY: called synchronously under `CtxGuard`.
                let app_core = unsafe { ctx.app() }?;
                // SAFETY: called synchronously under `CtxGuard`.
                let agents = unsafe { ctx.settings() }
                    .map_or_else(|_| Vec::new(), LiloSettings::agents_space_ids);
                let mut event = Vec::with_capacity(256);
                if app_core.reorder_spaces_direct(&ids, &agents, &mut event) {
                    broadcast_full_windows(&event);
                }
                Ok(())
            })
            .command("core", "updateSpace", |_action, msg, _out| {
                let payload = payload_of(msg);
                if payload
                    .get("newProfileName")
                    .and_then(Value::as_str)
                    .is_some_and(|name| !name.trim().is_empty())
                {
                    return Err(FALLBACK.to_owned());
                }
                Self::apply_metadata_update(payload)
            });
        for action in [
            "setSpaceIcon",
            "setSpaceColor",
            "setSpaceName",
            "setSpaceColorMode",
            "setSpaceMaterial",
        ] {
            app.command("core", action, |_action, msg, _out| {
                Self::apply_metadata_update(payload_of(msg))
            });
        }
    }
}

struct TabsPlugin;

impl Plugin for TabsPlugin {
    fn name(&self) -> &'static str {
        "lilo-tabs"
    }

    fn setup(&mut self, app: &mut AppBuilder) {
        app.allow_channel("core")
            .command("core", "renameTab", |_action, _msg, _out| {
                forward_core_with_window(None)
            })
            .command("core", "updateTabFolder", |_action, _msg, _out| {
                forward_core_with_window(None)
            })
            .command("core", "setTabFolderCollapsed", |_action, msg, _out| {
                if payload_of(msg).get("collapsed").is_some_and(Value::truthy) {
                    // Collapsing a folder discards its WebKit/Stitch engines in Swift.
                    return Err(FALLBACK.to_owned());
                }
                forward_core_with_window(None)
            });
    }
}

fn build_app() -> App {
    let mut builder = AppBuilder::new().receiver(RECEIVE);
    builder
        .plugin(SettingsPlugin)
        .plugin(PermissionsPlugin)
        .plugin(DownloadsPlugin)
        .plugin(ZoomPlugin)
        .plugin(ArchivePlugin)
        .plugin(HistoryPlugin)
        .plugin(SearchPlugin)
        .plugin(BookmarksPlugin)
        .plugin(SpacesPlugin)
        .plugin(TabsPlugin);
    builder.build()
}

/// Callback invoked for chrome messages that require the Swift/AppKit host (`channel`: 0 = `lilo`, 1 = `core`).
pub type Fallback =
    extern "C" fn(context: *mut c_void, channel: u32, json: *const u8, length: usize);

/// Makes the Stitch page `page` the chrome of lilo-core's window `window`, numbering from 1 again; 0 unlinks it.
#[unsafe(no_mangle)]
pub extern "C" fn lilo_chrome_attach(window: u64, page: u64) {
    let old_page = WINDOWS.with_borrow_mut(|windows| match page {
        0 => windows.remove(&window).map(|w| w.page),
        _ => windows
            .insert(
                window,
                Window {
                    page,
                    ..Window::default()
                },
            )
            .map(|w| w.page),
    });
    // Drop buffered boot commands only when a page is replaced or detached from every window.
    if let Some(old) = old_page
        && old != page
        && WINDOWS.with_borrow(|windows| windows.values().all(|w| w.page != old))
    {
        PENDING.with_borrow_mut(|pending| drop(pending.remove(&old)));
    }
}

/// Hides or shows `window`'s chrome; true when shown again after skipping an event: its host sends the whole state.
#[unsafe(no_mangle)]
pub extern "C" fn lilo_chrome_hide(window: u64, hidden: bool) -> bool {
    WINDOWS.with_borrow_mut(|windows| {
        windows.get_mut(&window).is_some_and(|window| {
            window.hidden = hidden;
            !hidden && std::mem::take(&mut window.skipped)
        })
    })
}

/// Drains queued messages from Stitch `page` (attached to `window`, which may be 0 during early boot), routing
/// pure-data commands straight through `stitch_sdk::app` (V8 <-> Rust in 2 hops) and forwarding AppKit-only
/// messages to `fallback` in order. When `defer_unready` is true, pure-data commands whose store (`core` or
/// `settings`) is still null are buffered by `page` until `lilo_chrome_flush` runs; otherwise they fall back to
/// Swift (e.g. Little windows). Returns 0 on success, or a non-zero error code if draining the Stitch page failed.
///
/// # Safety
/// Non-null `core` / `settings` must be open for the duration of the call; `fallback` and `context` must be valid
/// when `fallback` is non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_chrome_drain(
    page: u64,
    window: u64,
    core: *const LiloCore,
    settings: *const LiloSettings,
    app: *const LiloApp,
    defer_unready: bool,
    fallback: Option<Fallback>,
    context: *mut c_void,
) -> c_int {
    if page == 0 {
        return 0;
    }
    if defer_unready {
        WINDOWS.with_borrow_mut(|windows| {
            if let Some(entry) = windows.get_mut(&window) {
                entry.receives_settings = true;
            }
        });
    }
    #[cfg(not(test))]
    let drained = {
        let mut drained: Vec<(String, String)> = Vec::new();
        if let Err(err) = UiPageHandle::from_raw(page).drain_messages(|channel, json| {
            drained.push((channel.to_owned(), json.to_owned()));
        }) {
            return match err {
                stitch_sdk::Error::Gone => 1,
                stitch_sdk::Error::Invalid => 2,
                stitch_sdk::Error::Unsupported => 3,
                stitch_sdk::Error::Dead => 4,
            };
        }
        drained
    };
    #[cfg(test)]
    let drained: Vec<(String, String)> = Vec::new();
    let core_ptr = if core.is_null() {
        ptr::null()
    } else {
        // SAFETY: `core` is non-null and points to an open `LiloCore` for the call duration.
        unsafe { &raw const (*core).0 }
    };
    let app_ptr = if app.is_null() {
        ptr::null()
    } else {
        // SAFETY: `app` is non-null and points to an open `LiloApp` for the call duration.
        unsafe { &raw const (*app).0 }
    };
    dispatch_batch(
        window,
        page,
        core_ptr,
        settings,
        app_ptr,
        defer_unready,
        &drained,
        |ch, bytes| {
            if let Some(cb) = fallback {
                cb(context, ch, bytes.as_ptr(), bytes.len());
            }
        },
    );
    0
}

/// Replays pure-data chrome commands buffered for `page` during early boot once `core`, `settings` or `app` are ready,
/// forwarding any command that resolves to `FALLBACK` to `fallback`.
///
/// # Safety
/// Non-null `core` / `settings` / `app` must be open for the duration of the call; `fallback` and `context` must be
/// valid when `fallback` is non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_chrome_flush(
    page: u64,
    window: u64,
    core: *const LiloCore,
    settings: *const LiloSettings,
    app: *const LiloApp,
    fallback: Option<Fallback>,
    context: *mut c_void,
) {
    if page == 0 {
        return;
    }
    if !settings.is_null() {
        WINDOWS.with_borrow_mut(|windows| {
            if let Some(entry) = windows.get_mut(&window) {
                entry.receives_settings = true;
            }
        });
    }
    let pending = PENDING.with_borrow_mut(|pending| pending.remove(&page).unwrap_or_default());
    if pending.is_empty() {
        return;
    }
    let core_ptr = if core.is_null() {
        ptr::null()
    } else {
        // SAFETY: `core` is non-null and points to an open `LiloCore` for the call duration.
        unsafe { &raw const (*core).0 }
    };
    let app_ptr = if app.is_null() {
        ptr::null()
    } else {
        // SAFETY: `app` is non-null and points to an open `LiloApp` for the call duration.
        unsafe { &raw const (*app).0 }
    };
    dispatch_batch(
        window,
        page,
        core_ptr,
        settings,
        app_ptr,
        true,
        &pending,
        |ch, bytes| {
            if let Some(cb) = fallback {
                cb(context, ch, bytes.as_ptr(), bytes.len());
            }
        },
    );
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal dispatch helper mirrors lilo_chrome_drain inputs"
)]
fn dispatch_batch(
    window: u64,
    page: u64,
    core: *const handler::Core,
    settings: *const LiloSettings,
    app: *const handler::app::AppCore,
    defer_unready: bool,
    messages: &[(String, String)],
    mut on_fallback: impl FnMut(u32, &[u8]),
) {
    for (channel, json) in messages {
        let channel_id = u32::from(channel == "core");
        let outcome = {
            let _guard = CtxGuard::enter(DispatchCtx {
                window,
                core,
                settings,
                app,
                raw_ptr: json.as_ptr(),
                raw_len: json.len(),
            });
            APP.with_borrow_mut(|app| {
                app.registry_mut()
                    .dispatch(channel, json)
                    .map(|opt| opt.map(ToOwned::to_owned))
            })
        };
        match outcome {
            Ok(Some(reply)) => {
                if let Ok(text) = std::str::from_utf8(&reply) {
                    deliver(page, text);
                }
            }
            Err(CommandError::Failed(ref msg)) if msg == DEFER => {
                if defer_unready {
                    PENDING.with_borrow_mut(|pending| {
                        pending
                            .entry(page)
                            .or_default()
                            .push((channel.clone(), json.clone()));
                    });
                } else {
                    on_fallback(channel_id, json.as_bytes());
                }
            }
            Err(CommandError::Failed(ref msg)) if msg == FALLBACK => {
                on_fallback(channel_id, json.as_bytes());
            }
            Err(CommandError::UnknownAction) => {
                on_fallback(channel_id, json.as_bytes());
            }
            Ok(None)
            | Err(CommandError::Denied | CommandError::Malformed(_) | CommandError::Failed(_)) => {}
        }
    }
}

/// Posts `event`, a JSON object, to `window`'s chrome with the next `stateSeq`, after every call its host posted before;
/// a hidden chrome skips it.
pub fn post(window: u64, event: &[u8]) {
    let Ok(json) = std::str::from_utf8(event) else {
        return;
    };
    WINDOWS.with_borrow_mut(|windows| {
        let Some(window) = windows.get_mut(&window) else {
            return;
        };
        if window.hidden {
            window.skipped = true;
            return;
        }
        window.seq += 1;
        deliver_sequenced(window.page, json, window.seq, &mut window.scratch);
    });
}

/// Sends `event` to `window`'s chrome outside the sidebar's numbering, hidden or not: a hidden page runs it once shown.
pub fn send(window: u64, event: &[u8]) {
    let Ok(json) = std::str::from_utf8(event) else {
        return;
    };
    WINDOWS.with_borrow(|windows| {
        if let Some(window) = windows.get(&window) {
            deliver(window.page, json);
        }
    });
}

/// Broadcasts an app-wide event (`settingsLoaded`, `spaceUpdated`, `spacesReordered`) to every attached full
/// browser window (never Little windows).
fn broadcast_full_windows(event: &[u8]) {
    let Ok(json) = std::str::from_utf8(event) else {
        return;
    };
    WINDOWS.with_borrow(|windows| {
        for window in windows.values() {
            if window.receives_settings {
                deliver(window.page, json);
            }
        }
    });
}

/// Exposes the shared wire action field name used by the command router (re-exported for verification).
#[cfg(test)]
const fn wire_action_field() -> &'static str {
    wire::ACTION
}

#[cfg(not(test))]
fn deliver_sequenced(page: u64, event: &str, seq: u64, scratch: &mut String) {
    // A failed page fails its host's next call too, which loads it again.
    let _ = UiPageHandle::from_raw(page).emit_sequenced(0, RECEIVE, event, seq, scratch);
}

#[cfg(not(test))]
fn deliver(page: u64, event: &str) {
    let _ = UiPageHandle::from_raw(page).call_global(0, RECEIVE, event);
}

#[cfg(test)]
thread_local! {
    static POSTED: RefCell<Vec<(u64, String)>> = RefCell::default();
}

#[cfg(test)]
fn deliver_sequenced(page: u64, event: &str, seq: u64, scratch: &mut String) {
    splice_state_seq(event, seq, scratch);
    POSTED.with_borrow_mut(|posted| posted.push((page, scratch.clone())));
}

#[cfg(test)]
fn deliver(page: u64, event: &str) {
    POSTED.with_borrow_mut(|posted| posted.push((page, event.to_owned())));
}

/// The events posted on this thread since the last take, with their page.
#[cfg(test)]
pub fn take_posted() -> Vec<(u64, String)> {
    POSTED.take()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handler::Core;
    use lilo_store::settings::Settings;
    use std::sync::Mutex;

    fn temp_dir(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("lilo-chrome-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn call(core: &Core, action: &str, payload: &str) -> String {
        let message = format!(r#"{{"action":"{action}","payload":{payload}}}"#);
        String::from_utf8(core.handle(message.as_bytes())).unwrap()
    }

    #[test]
    fn direct_routing_handles_settings_permissions_zoom_archive_and_rename() {
        assert_eq!(wire_action_field(), "action");
        let dir = temp_dir("direct");
        let core = Core::open(&dir, |_| {}).unwrap();
        let (store, _) = Settings::open(&dir, "settings").unwrap();
        let settings = LiloSettings {
            store,
            defaults: Mutex::new(vec![("agentSystemPrompt".into(), "lilo".into())]),
        };

        // Attach window 1 (full window) and window 2 (Little window, no settings broadcast).
        lilo_chrome_attach(1, 101);
        lilo_chrome_attach(2, 102);
        WINDOWS.with_borrow_mut(|w| {
            w.get_mut(&1).unwrap().receives_settings = true;
        });
        let _ = take_posted();

        // Setup space, pinned tab, archive, permission, zoom.
        let space = "11111111-1111-1111-1111-111111111111";
        let tab = "22222222-2222-2222-2222-222222222222";
        let unpinned = "33333333-3333-3333-3333-333333333333";
        call(&core, "spaces.put", &format!(r#"{{"id":"{space}"}}"#));
        call(
            &core,
            "windows.show",
            &format!(r#"{{"window":1,"space":"{space}"}}"#),
        );
        call(
            &core,
            "tabs.create",
            &format!(
                r#"{{"space":"{space}","tab":{{"id":"{tab}","url":"https://mail.example/","title":"Mail","isPinned":true}}}}"#
            ),
        );
        call(
            &core,
            "tabs.create",
            &format!(
                r#"{{"space":"{space}","tab":{{"id":"{unpinned}","url":"https://old.example/","title":"Old"}}}}"#
            ),
        );
        call(
            &core,
            "archive.add",
            &format!(r#"{{"space":"{space}","tabs":["{unpinned}"]}}"#),
        );
        call(
            &core,
            "zoom.set",
            r#"{"host":"example.com","zoom":1.25,"default":1}"#,
        );
        let _ = take_posted();

        let messages = vec![
            (
                "lilo".into(),
                r#"{"action":"getSettings","payload":{}}"#.into(),
            ),
            (
                "lilo".into(),
                r#"{"action":"setSetting","payload":{"key":"searchEngine","value":"brave"}}"#.into(),
            ),
            // AppKit-hooked setting must fall back to Swift.
            (
                "lilo".into(),
                r#"{"action":"setSetting","payload":{"key":"theme","value":"dark"}}"#.into(),
            ),
            (
                "lilo".into(),
                r#"{"action":"setSitePermission","payload":{"origin":"https://a.example","type":"notifications","allow":true}}"#.into(),
            ),
            // Denying a capture/location permission must fall back to Swift for `onSitePermissionRevoked`.
            (
                "lilo".into(),
                r#"{"action":"setSitePermission","payload":{"origin":"https://a.example","type":"camera","allow":false}}"#.into(),
            ),
            (
                "lilo".into(),
                r#"{"action":"getSitePermissions","payload":{}}"#.into(),
            ),
            (
                "lilo".into(),
                r#"{"action":"getZoomLevels","payload":{}}"#.into(),
            ),
            (
                "lilo".into(),
                r#"{"action":"loadArchivedTabs","payload":{}}"#.into(),
            ),
            (
                "lilo".into(),
                r#"{"action":"clearArchivedTabs","payload":{}}"#.into(),
            ),
            (
                "core".into(),
                format!(r#"{{"action":"renameTab","payload":{{"id":"{tab}","title":"Inbox"}}}}"#),
            ),
            // Unknown / AppKit action must fall back untouched.
            (
                "lilo".into(),
                r#"{"action":"toggleSidebar","payload":{}}"#.into(),
            ),
            // Denied channel is dropped, never forwarded.
            (
                "untrusted".into(),
                r#"{"action":"getSettings","payload":{}}"#.into(),
            ),
        ];

        let mut fallbacks: Vec<(u32, String)> = Vec::new();
        dispatch_batch(
            1,
            101,
            &raw const core,
            &raw const settings,
            ptr::null(),
            true,
            &messages,
            |ch, bytes| {
                fallbacks.push((ch, String::from_utf8_lossy(bytes).into_owned()));
            },
        );

        let posted = take_posted();
        // Window 2 (Little window) must never receive settingsLoaded broadcast.
        assert!(
            posted.iter().all(|(page, _)| *page == 101),
            "unexpected delivery to Little window: {posted:?}"
        );
        let events: Vec<&str> = posted.iter().map(|(_, json)| json.as_str()).collect();
        assert!(
            events[0].contains(r#""event":"settingsLoaded""#)
                && events[0].contains(r#""agentSystemPrompt":"lilo""#),
            "{events:?}"
        );
        assert!(
            events[1].contains(r#""event":"settingsLoaded""#)
                && events[1].contains(r#""searchEngine":"brave""#),
            "{events:?}"
        );
        assert!(
            events[2].contains(r#""event":"sitePermissionsLoaded""#)
                && events[2].contains(r#""origin":"https://a.example""#),
            "{events:?}"
        );
        assert!(
            events[3].contains(r#""event":"sitePermissionsLoaded""#),
            "{events:?}"
        );
        assert!(
            events[4].contains(r#""event":"zoomLevelsLoaded""#)
                && events[4].contains(r#""host":"example.com""#),
            "{events:?}"
        );
        assert!(
            events[5].contains(r#""event":"archivedTabs""#)
                && events[5].contains(r#""url":"https://old.example/""#),
            "{events:?}"
        );
        assert!(
            events[6].contains(r#""event":"archivedTabs","tabs":[]"#),
            "{events:?}"
        );
        assert!(
            events[7].contains(r#""event":"browserStatePatch""#)
                && events[7].contains(r#""customTitle":"Inbox""#),
            "{events:?}"
        );

        assert_eq!(fallbacks.len(), 3, "fallbacks: {fallbacks:?}");
        assert!(fallbacks[0].1.contains(r#""key":"theme""#));
        assert!(fallbacks[1].1.contains(r#""allow":false"#));
        assert!(fallbacks[2].1.contains(r#""action":"toggleSidebar""#));

        lilo_chrome_attach(1, 0);
        lilo_chrome_attach(2, 0);
        drop(settings);
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn early_boot_defers_pure_data_commands_until_flush_and_little_window_falls_back() {
        let dir = temp_dir("defer");
        let core = Core::open(&dir, |_| {}).unwrap();
        let (store, _) = Settings::open(&dir, "settings").unwrap();
        store.set("hideSpaceNames", Some("true"));
        let settings = LiloSettings {
            store,
            defaults: Mutex::default(),
        };

        lilo_chrome_attach(10, 201);
        let _ = take_posted();
        let boot = vec![
            (
                "lilo".into(),
                r#"{"action":"getSettings","payload":{}}"#.into(),
            ),
            (
                "lilo".into(),
                r#"{"action":"getZoomLevels","payload":{}}"#.into(),
            ),
        ];

        // Little window (`defer_unready = false`, null stores): falls back to Swift immediately.
        let mut little_fallbacks = Vec::new();
        dispatch_batch(
            10,
            201,
            ptr::null(),
            ptr::null(),
            ptr::null(),
            false,
            &boot,
            |_, b| {
                little_fallbacks.push(String::from_utf8_lossy(b).into_owned());
            },
        );
        assert_eq!(little_fallbacks.len(), 2);
        assert!(take_posted().is_empty());

        // Main window (`defer_unready = true`, null stores): buffered, not dropped or fell back.
        let mut main_fallbacks = Vec::new();
        dispatch_batch(
            10,
            201,
            ptr::null(),
            ptr::null(),
            ptr::null(),
            true,
            &boot,
            |_, b| {
                main_fallbacks.push(String::from_utf8_lossy(b).into_owned());
            },
        );
        assert!(main_fallbacks.is_empty());
        assert!(take_posted().is_empty());

        // Flush once stores are ready: replayed directly in Rust in order, even after coreWindow changes 0 -> 10.
        let pending = PENDING.with_borrow_mut(|p| p.remove(&201).unwrap_or_default());
        dispatch_batch(
            10,
            201,
            &raw const core,
            &raw const settings,
            ptr::null(),
            true,
            &pending,
            |_, _| {},
        );
        let posted = take_posted();
        assert_eq!(posted.len(), 2);
        assert!(posted[0].1.contains(r#""hideSpaceNames":"true""#));
        assert!(posted[1].1.contains(r#""event":"zoomLevelsLoaded""#));

        lilo_chrome_attach(10, 0);
        drop(settings);
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn history_plugin_routes_all_history_commands_directly_with_window_favicons_and_diffs() {
        let dir = temp_dir("history");
        let core = Core::open(&dir, |_| {}).unwrap();
        lilo_chrome_attach(15, 301);
        let space = "44444444-4444-4444-4444-444444444444";
        call(&core, "spaces.put", &format!(r#"{{"id":"{space}"}}"#));
        call(
            &core,
            "windows.show",
            &format!(r#"{{"window":15,"space":"{space}"}}"#),
        );
        call(
            &core,
            "visit",
            r#"{"url":"https://alpha.example/docs","title":"Alpha Docs"}"#,
        );
        call(
            &core,
            "visit",
            r#"{"url":"https://beta.example/home","title":"Beta Home"}"#,
        );
        call(
            &core,
            "favicons.put",
            r##"{"url":"https://alpha.example/","dataURL":"data:image/png;base64,QQ","color":"#112233"}"##,
        );
        let _ = take_posted();

        let batch = vec![
            (
                "core".into(),
                r#"{"action":"searchHistory","payload":{"query":"alpha"}}"#.into(),
            ),
            (
                "core".into(),
                r#"{"action":"getRecentHistory","payload":{}}"#.into(),
            ),
            (
                "core".into(),
                r#"{"action":"loadHistoryPage","payload":{"query":"","period":"all","requestId":3}}"#.into(),
            ),
        ];
        let mut fallbacks = Vec::new();
        dispatch_batch(
            15,
            301,
            &raw const core,
            ptr::null(),
            ptr::null(),
            false,
            &batch,
            |ch, b| {
                fallbacks.push((ch, String::from_utf8_lossy(b).into_owned()));
            },
        );
        assert!(fallbacks.is_empty(), "unexpected fallbacks: {fallbacks:?}");
        let posted = take_posted();
        assert_eq!(posted.len(), 3, "posted: {posted:?}");
        assert!(
            posted[0].1.contains(r#""event":"historyResults""#)
                && posted[0].1.contains(r#""query":"alpha""#)
                && posted[0]
                    .1
                    .contains(r#""alpha.example":"data:image/png;base64,QQ==""#),
            "{}",
            posted[0].1
        );
        assert!(
            posted[1].1.contains(r#""event":"historyResults""#)
                && posted[1].1.contains(r#""url":"https://beta.example/home""#),
            "{}",
            posted[1].1
        );
        assert!(
            posted[2].1.contains(r#""event":"historyPage""#)
                && posted[2].1.contains(r#""requestId":3"#)
                && posted[2].1.contains(r#""sidebar":{"today":2,"#),
            "{}",
            posted[2].1
        );

        // Extract alpha row pageId + dayStart for deleteHistoryRows, then verify diff, deleteSite, deleteEntry, close.
        let page_json = json::parse(&posted[2].1).unwrap();
        let rows = page_json.get("rows").and_then(Value::as_array).unwrap();
        let alpha_row = rows
            .iter()
            .find(|r| r.get("host").and_then(Value::as_str) == Some("alpha.example"))
            .unwrap();
        let page_id = alpha_row.get("pageId").and_then(Value::as_str).unwrap();
        let day_start = alpha_row.get("dayStart").and_then(Value::as_i64).unwrap();

        let mutations = vec![
            (
                "core".into(),
                format!(
                    r#"{{"action":"deleteHistoryRows","payload":{{"rows":[{{"pageId":"{page_id}","dayStart":{day_start}}}]}}}}"#
                ),
            ),
            (
                "core".into(),
                r#"{"action":"loadHistoryDiff","payload":{}}"#.into(),
            ),
            (
                "core".into(),
                r#"{"action":"deleteHistorySite","payload":{"host":"beta.example"}}"#.into(),
            ),
            (
                "core".into(),
                r#"{"action":"closeHistoryPage","payload":{}}"#.into(),
            ),
            // After closeHistoryPage, loadHistoryDiff produces nothing.
            (
                "core".into(),
                r#"{"action":"loadHistoryDiff","payload":{}}"#.into(),
            ),
        ];
        dispatch_batch(
            15,
            301,
            &raw const core,
            ptr::null(),
            ptr::null(),
            false,
            &mutations,
            |ch, b| {
                fallbacks.push((ch, String::from_utf8_lossy(b).into_owned()));
            },
        );
        assert!(fallbacks.is_empty(), "unexpected fallbacks: {fallbacks:?}");
        let diff_posted = take_posted();
        assert_eq!(diff_posted.len(), 1, "expected 1 diff: {diff_posted:?}");
        assert!(
            diff_posted[0].1.contains(r#""event":"historyDiff""#)
                && diff_posted[0].1.contains(r#""removed":[{"pageId":"#)
                && diff_posted[0].1.contains(r#""host":"alpha.example""#),
            "{}",
            diff_posted[0].1
        );

        // deleteHistoryEntry deletes a URL and immediately replies with refreshed historyResults.
        call(
            &core,
            "visit",
            r#"{"url":"https://gamma.example/","title":"Gamma"}"#,
        );
        let delete_entry = vec![(
            "core".into(),
            r#"{"action":"deleteHistoryEntry","payload":{"url":"https://gamma.example/","query":""}}"#.into(),
        )];
        dispatch_batch(
            15,
            301,
            &raw const core,
            ptr::null(),
            ptr::null(),
            false,
            &delete_entry,
            |ch, b| {
                fallbacks.push((ch, String::from_utf8_lossy(b).into_owned()));
            },
        );
        assert!(fallbacks.is_empty());
        let after_delete = take_posted();
        assert_eq!(after_delete.len(), 1);
        assert!(
            after_delete[0].1.contains(r#""event":"historyResults""#)
                && after_delete[0].1.contains(r#""results":[]"#),
            "{}",
            after_delete[0].1
        );

        lilo_chrome_attach(15, 0);
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bookmarks_folders_and_spaces_plugins_route_pure_data_directly_and_fallback_appkit_cases() {
        let dir = temp_dir("bookmarks-spaces");
        let core = Core::open(&dir, |_| {}).unwrap();
        let app_core = handler::app::AppCore::open(&dir).unwrap();
        let (store, _) = Settings::open(&dir, "settings").unwrap();
        let profile_a = "00000000-0000-0000-0000-0000000000A1";
        let profile_b = "00000000-0000-0000-0000-0000000000B2";
        let space_a = "11111111-1111-1111-1111-1111111111A1";
        let space_b = "11111111-1111-1111-1111-1111111111B2";
        let space_agents = "11111111-1111-1111-1111-1111111111C3";
        let space_other_profile = "11111111-1111-1111-1111-1111111111D4";
        let tab_open = "22222222-2222-2222-2222-222222222201";
        let tab_closed_bm = "22222222-2222-2222-2222-222222222202";
        let folder_id = "33333333-3333-3333-3333-333333333301";
        store.set("agentsSpaceId", Some(space_agents));
        let settings = LiloSettings {
            store,
            defaults: Mutex::default(),
        };

        // Create 4 spaces in AppCore; only profile_a's spaces live in `core`.
        for (id, profile, name) in [
            (space_a, profile_a, "Alpha"),
            (space_b, profile_a, "Beta"),
            (space_agents, profile_a, "Agents"),
            (space_other_profile, profile_b, "OtherProfile"),
        ] {
            app_core.handle(
                format!(
                    r#"{{"action":"createSpace","id":"{id}","profileId":"{profile}","payload":{{"name":"{name}"}}}}"#
                )
                .as_bytes(),
            );
        }
        call(&core, "spaces.put", &format!(r#"{{"id":"{space_a}"}}"#));
        call(&core, "spaces.put", &format!(r#"{{"id":"{space_b}"}}"#));
        call(
            &core,
            "spaces.put",
            &format!(r#"{{"id":"{space_agents}"}}"#),
        );
        call(
            &core,
            "windows.show",
            &format!(r#"{{"window":21,"space":"{space_a}"}}"#),
        );
        call(
            &core,
            "tabs.create",
            &format!(
                r#"{{"space":"{space_a}","tab":{{"id":"{tab_open}","url":"https://open.example/","title":"Open"}}}}"#
            ),
        );
        call(
            &core,
            "tabs.create",
            &format!(
                r#"{{"space":"{space_a}","tab":{{"id":"{tab_closed_bm}","url":"https://bm.example/","title":"BM","isBookmarked":true,"isClosed":true}}}}"#
            ),
        );
        call(
            &core,
            "folders.create",
            &format!(
                r##"{{"space":"{space_a}","section":"unpinned","folder":{{"id":"{folder_id}","name":"Old","color":"#5865f2","isCollapsed":true}}}}"##
            ),
        );

        // Attach window 21 (full), window 22 (second full), window 23 (Little window).
        lilo_chrome_attach(21, 501);
        lilo_chrome_attach(22, 502);
        lilo_chrome_attach(23, 503);
        WINDOWS.with_borrow_mut(|w| {
            w.get_mut(&21).unwrap().receives_settings = true;
            w.get_mut(&22).unwrap().receives_settings = true;
        });
        let _ = take_posted();

        let spaces_v0 = app_core.spaces_version();
        let reorder_v0 = core.tabs_reorder_version();

        let batch = vec![
            // Direct bookmark & unbookmark on open tab.
            (
                "lilo".into(),
                format!(r#"{{"action":"bookmarkTab","payload":{{"id":"{tab_open}"}}}}"#),
            ),
            (
                "lilo".into(),
                format!(r#"{{"action":"unbookmarkTab","payload":{{"id":"{tab_open}"}}}}"#),
            ),
            // Unbookmarking a closed bookmark must fall back to Swift (undo toast / recently closed).
            (
                "lilo".into(),
                format!(r#"{{"action":"unbookmarkTab","payload":{{"id":"{tab_closed_bm}"}}}}"#),
            ),
            // Pure-data folder rename & expand run directly; collapse falls back to Swift.
            (
                "core".into(),
                format!(
                    r##"{{"action":"updateTabFolder","payload":{{"id":"{folder_id}","name":"Renamed","color":"#112233"}}}}"##
                ),
            ),
            (
                "core".into(),
                format!(
                    r#"{{"action":"setTabFolderCollapsed","payload":{{"id":"{folder_id}","collapsed":false}}}}"#
                ),
            ),
            (
                "core".into(),
                format!(
                    r#"{{"action":"setTabFolderCollapsed","payload":{{"id":"{folder_id}","collapsed":true}}}}"#
                ),
            ),
            // Pure-data updateSpace in current profile runs directly & broadcasts to full windows only.
            (
                "core".into(),
                format!(
                    r#"{{"action":"updateSpace","payload":{{"id":"{space_a}","name":"Work","archiveAfterHours":48}}}}"#
                ),
            ),
            // updateSpace with newProfileName, profile switch, or cross-profile space falls back to Swift.
            (
                "core".into(),
                format!(
                    r#"{{"action":"updateSpace","payload":{{"id":"{space_a}","newProfileName":"NewProf"}}}}"#
                ),
            ),
            (
                "core".into(),
                format!(
                    r#"{{"action":"updateSpace","payload":{{"id":"{space_a}","profileId":"{profile_b}"}}}}"#
                ),
            ),
            (
                "core".into(),
                format!(
                    r#"{{"action":"updateSpace","payload":{{"id":"{space_other_profile}","name":"Cross"}}}}"#
                ),
            ),
            // moveSpace reorders directly and keeps Agents space after user spaces.
            (
                "core".into(),
                format!(r#"{{"action":"moveSpace","payload":{{"id":"{space_b}","toIndex":0}}}}"#),
            ),
            // Trying to move Agents space to index 0 snaps it back behind user spaces (no-op if unchanged).
            (
                "core".into(),
                format!(
                    r#"{{"action":"moveSpace","payload":{{"id":"{space_agents}","toIndex":0}}}}"#
                ),
            ),
        ];

        let mut fallbacks = Vec::new();
        dispatch_batch(
            21,
            501,
            &raw const core,
            &raw const settings,
            &raw const app_core,
            true,
            &batch,
            |ch, b| {
                fallbacks.push((ch, String::from_utf8_lossy(b).into_owned()));
            },
        );

        assert!(app_core.spaces_version() > spaces_v0);
        assert_eq!(core.tabs_reorder_version(), reorder_v0 + 2);

        let posted = take_posted();
        // Little window (page 503) must never receive spaceUpdated or spacesReordered broadcasts.
        assert!(
            posted.iter().all(|(page, _)| *page != 503),
            "unexpected broadcast to Little window: {posted:?}"
        );
        // Both full windows (501 and 502) received spaceUpdated and spacesReordered.
        let updated_pages: Vec<u64> = posted
            .iter()
            .filter(|(_, j)| {
                j.contains(r#""event":"spaceUpdated""#) && j.contains(r#""name":"Work""#)
            })
            .map(|(p, _)| *p)
            .collect();
        assert_eq!(updated_pages.len(), 2, "spaceUpdated: {posted:?}");
        assert!(updated_pages.contains(&501) && updated_pages.contains(&502));

        let reordered_events: Vec<&String> = posted
            .iter()
            .filter(|(_, j)| j.contains(r#""event":"spacesReordered""#))
            .map(|(_, j)| j)
            .collect();
        assert_eq!(reordered_events.len(), 2, "spacesReordered: {posted:?}");
        // Verify Beta moved before Alpha and Agents stayed after all user spaces.
        let reordered = json::parse(reordered_events[0]).unwrap();
        let ids: Vec<&str> = reordered
            .get("spaces")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .filter_map(|s| s.get("id").and_then(Value::as_str))
            .collect();
        assert_eq!(
            ids,
            vec![space_b, space_a, space_other_profile, space_agents],
            "spaces order: {ids:?}"
        );

        // Verify folder update & expand patches landed on page 501.
        assert!(
            posted
                .iter()
                .any(|(p, j)| *p == 501 && j.contains(r#""name":"Renamed""#)),
            "missing folder rename patch: {posted:?}"
        );
        assert!(
            posted
                .iter()
                .any(|(p, j)| *p == 501 && j.contains(r#""isCollapsed":false"#)),
            "missing folder expand patch: {posted:?}"
        );

        // Verify exact 5 AppKit fallbacks: closed unbookmark, folder collapse, newProfileName, profile switch, cross-profile.
        assert_eq!(fallbacks.len(), 5, "fallbacks: {fallbacks:?}");
        assert!(fallbacks[0].1.contains(tab_closed_bm));
        assert!(fallbacks[1].1.contains(r#""collapsed":true"#));
        assert!(fallbacks[2].1.contains("NewProf"));
        assert!(fallbacks[3].1.contains(profile_b));
        assert!(fallbacks[4].1.contains(space_other_profile));

        // Pure-data setSpaceIcon, setSpaceColor, and reorderSpaces run directly, bump spaces_version, and keep Agents last.
        let version_before = app_core.spaces_version();
        fallbacks.clear();
        dispatch_batch(
            21,
            501,
            &raw const core,
            &raw const settings,
            &raw const app_core,
            true,
            &[
                (
                    "core".into(),
                    format!(
                        r#"{{"action":"setSpaceIcon","payload":{{"id":"{space_a}","icon":"🚀"}}}}"#
                    ),
                ),
                (
                    "core".into(),
                    format!(
                        r##"{{"action":"setSpaceColor","payload":{{"id":"{space_a}","color":"#ff00aa"}}}}"##
                    ),
                ),
                (
                    "core".into(),
                    format!(
                        r#"{{"action":"reorderSpaces","payload":{{"ids":["{space_agents}","{space_a}","{space_b}"]}}}}"#
                    ),
                ),
            ],
            |ch, b| fallbacks.push((ch, String::from_utf8_lossy(b).into_owned())),
        );
        assert!(fallbacks.is_empty(), "unexpected fallbacks: {fallbacks:?}");
        assert_eq!(app_core.spaces_version(), version_before + 3);
        let direct_posted = take_posted();
        assert!(direct_posted.iter().all(|(p, _)| *p != 503));
        assert!(
            direct_posted
                .iter()
                .any(|(p, j)| *p == 501 && j.contains(r#""icon":"🚀""#))
        );
        assert!(
            direct_posted
                .iter()
                .any(|(p, j)| *p == 502 && j.contains(r##""color":"#ff00aa""##))
        );
        let reordered_json = direct_posted
            .iter()
            .find(|(_, j)| j.contains(r#""event":"spacesReordered""#))
            .map(|(_, j)| json::parse(j).unwrap())
            .unwrap();
        let final_ids: Vec<&str> = reordered_json
            .get("spaces")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .filter_map(|s| s.get("id").and_then(Value::as_str))
            .collect();
        assert_eq!(
            final_ids,
            vec![space_a, space_b, space_other_profile, space_agents]
        );

        lilo_chrome_attach(21, 0);
        lilo_chrome_attach(22, 0);
        lilo_chrome_attach(23, 0);
        drop(settings);
        drop(app_core);
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn downloads_and_expanded_permissions_plugins_route_pure_data_directly_and_fallback_side_effects()
     {
        let dir = temp_dir("downloads-permissions");
        let core = Core::open(&dir, |_| {}).unwrap();
        let normal_space = "55555555-5555-5555-5555-555555555501";
        let private_space = "55555555-5555-5555-5555-555555555502";
        call(
            &core,
            "spaces.put",
            &format!(r#"{{"id":"{normal_space}"}}"#),
        );
        call(
            &core,
            "spaces.put",
            &format!(r#"{{"id":"{private_space}","isPrivate":true}}"#),
        );
        call(
            &core,
            "windows.show",
            &format!(r#"{{"window":31,"space":"{normal_space}"}}"#),
        );
        call(
            &core,
            "windows.show",
            &format!(r#"{{"window":32,"space":"{private_space}"}}"#),
        );
        call(
            &core,
            "windows.show",
            &format!(r#"{{"window":33,"space":"{private_space}"}}"#),
        );
        lilo_chrome_attach(31, 601);
        lilo_chrome_attach(32, 602);
        lilo_chrome_attach(33, 603);
        let _ = take_posted();

        // Seed profile downloads (complete + paused) and private downloads (complete + interrupted).
        call(
            &core,
            "downloads.insert",
            r#"{"item":{"url":"https://a.example/file.zip","filename":"file.zip","destinationPath":"/tmp/file.zip","bytesReceived":100,"totalBytes":100,"state":"complete","startedAt":10,"endedAt":12,"fileMissing":false,"source":"wk"}}"#,
        );
        call(
            &core,
            "downloads.insert",
            r#"{"item":{"url":"https://b.example/doc.pdf","filename":"doc.pdf","destinationPath":"/tmp/doc.pdf","bytesReceived":50,"totalBytes":200,"state":"paused","startedAt":20,"fileMissing":false,"source":"url","resumeData":"AAEC"}}"#,
        );
        call(
            &core,
            "downloads.insert",
            &format!(
                r#"{{"partition":"{private_space}","item":{{"url":"https://p.example/done.txt","filename":"done.txt","destinationPath":"/tmp/done.txt","bytesReceived":5,"totalBytes":5,"state":"complete","startedAt":30,"fileMissing":false,"source":"wk"}}}}"#
            ),
        );
        call(
            &core,
            "downloads.insert",
            &format!(
                r#"{{"partition":"{private_space}","item":{{"url":"https://p.example/fail.bin","filename":"fail.bin","destinationPath":"/tmp/fail.bin","bytesReceived":1,"totalBytes":10,"state":"interrupted","startedAt":40,"fileMissing":false,"source":"wk"}}}}"#
            ),
        );

        // Window 31 (normal space): snapshot + filtered snapshot run directly; non-private erase falls back for chrome.downloads.onErased.
        let mut fallbacks = Vec::new();
        dispatch_batch(
            31,
            601,
            &raw const core,
            ptr::null(),
            ptr::null(),
            true,
            &[
                (
                    "lilo".into(),
                    r#"{"action":"requestDownloadsSnapshot","payload":{}}"#.into(),
                ),
                (
                    "lilo".into(),
                    r#"{"action":"requestDownloadsSnapshot","payload":{"query":["pdf"]}}"#.into(),
                ),
                (
                    "lilo".into(),
                    r#"{"action":"eraseDownload","payload":{"id":1}}"#.into(),
                ),
            ],
            |ch, b| fallbacks.push((ch, String::from_utf8_lossy(b).into_owned())),
        );
        let posted = take_posted();
        assert_eq!(posted.len(), 2, "posted: {posted:?}");
        assert!(
            posted[0].1.contains(r#""event":"downloadsSnapshot""#)
                && posted[0].1.contains(r#""filename":"doc.pdf""#)
                && posted[0].1.contains(r#""filename":"file.zip""#)
                && !posted[0].1.contains("destinationPath")
                && !posted[0].1.contains("resumeData"),
            "{}",
            posted[0].1
        );
        assert!(
            posted[1].1.contains(r#""filename":"doc.pdf""#)
                && !posted[1].1.contains(r#""filename":"file.zip""#),
            "{}",
            posted[1].1
        );
        assert_eq!(fallbacks.len(), 1);
        assert!(fallbacks[0].1.contains(r#""action":"eraseDownload""#));

        // Adding an inProgress download makes requestDownloadsSnapshot fall back to Swift for live speed/ETA.
        call(
            &core,
            "downloads.insert",
            r#"{"item":{"url":"https://c.example/live.iso","filename":"live.iso","destinationPath":"/tmp/live.iso","bytesReceived":10,"totalBytes":1000,"state":"inProgress","startedAt":50,"fileMissing":false,"source":"wk"}}"#,
        );
        fallbacks.clear();
        dispatch_batch(
            31,
            601,
            &raw const core,
            ptr::null(),
            ptr::null(),
            true,
            &[(
                "lilo".into(),
                r#"{"action":"requestDownloadsSnapshot","payload":{}}"#.into(),
            )],
            |ch, b| fallbacks.push((ch, String::from_utf8_lossy(b).into_owned())),
        );
        assert!(take_posted().is_empty());
        assert_eq!(fallbacks.len(), 1);

        // Window 32 (private space): snapshot sees private rows, erase complete broadcasts to 32 & 33, erase interrupted falls back.
        fallbacks.clear();
        dispatch_batch(
            32,
            602,
            &raw const core,
            ptr::null(),
            ptr::null(),
            true,
            &[
                (
                    "lilo".into(),
                    r#"{"action":"requestDownloadsSnapshot","payload":{}}"#.into(),
                ),
                (
                    "lilo".into(),
                    r#"{"action":"eraseDownload","payload":{"id":1}}"#.into(),
                ),
                (
                    "lilo".into(),
                    r#"{"action":"eraseDownload","payload":{"id":2}}"#.into(),
                ),
            ],
            |ch, b| fallbacks.push((ch, String::from_utf8_lossy(b).into_owned())),
        );
        let priv_posted = take_posted();
        assert_eq!(priv_posted.len(), 3, "priv_posted: {priv_posted:?}");
        assert!(
            priv_posted[0].1.contains(r#""filename":"done.txt""#)
                && !priv_posted[0].1.contains(r#""filename":"doc.pdf""#)
        );
        let erased_pages: Vec<u64> = priv_posted
            .iter()
            .filter(|(_, j)| j == r#"{"event":"downloadErased","id":1}"#)
            .map(|(p, _)| *p)
            .collect();
        assert_eq!(erased_pages.len(), 2);
        assert!(erased_pages.contains(&602) && erased_pages.contains(&603));
        assert_eq!(fallbacks.len(), 1);
        assert!(fallbacks[0].1.contains(r#""id":2"#));

        // Expanded PermissionsPlugin: per-origin filter, pure-data deny & revoke (notifications/popups), fallback for media/location.
        fallbacks.clear();
        dispatch_batch(
            31,
            601,
            &raw const core,
            ptr::null(),
            ptr::null(),
            true,
            &[
                (
                    "lilo".into(),
                    r#"{"action":"setSitePermission","payload":{"origin":"https://a.example","type":"notifications","allow":false}}"#.into(),
                ),
                (
                    "lilo".into(),
                    r#"{"action":"setSitePermission","payload":{"origin":"https://b.example","type":"popups","allow":true}}"#.into(),
                ),
                (
                    "lilo".into(),
                    r#"{"action":"getSitePermissions","payload":{"origin":"https://a.example"}}"#.into(),
                ),
                (
                    "lilo".into(),
                    r#"{"action":"revokeSitePermission","payload":{"id":"notifications https://a.example"}}"#.into(),
                ),
                (
                    "lilo".into(),
                    r#"{"action":"setSitePermission","payload":{"origin":"https://a.example","type":"location","allow":false}}"#.into(),
                ),
                (
                    "lilo".into(),
                    r#"{"action":"revokeSitePermission","payload":{"id":"microphone https://a.example"}}"#.into(),
                ),
            ],
            |ch, b| fallbacks.push((ch, String::from_utf8_lossy(b).into_owned())),
        );
        let perm_posted = take_posted();
        assert_eq!(perm_posted.len(), 4, "perm_posted: {perm_posted:?}");
        assert!(perm_posted[0].1.contains(r#""decision":"deny""#));
        assert!(
            perm_posted[2].1.contains(r#""origin":"https://a.example""#)
                && !perm_posted[2].1.contains(r#""origin":"https://b.example""#)
        );
        assert!(
            !perm_posted[3].1.contains(r#""origin":"https://a.example""#)
                && perm_posted[3].1.contains(r#""origin":"https://b.example""#)
        );
        assert_eq!(fallbacks.len(), 2, "perm fallbacks: {fallbacks:?}");
        assert!(fallbacks[0].1.contains(r#""type":"location""#));
        assert!(
            fallbacks[1]
                .1
                .contains(r#""id":"microphone https://a.example""#)
        );

        lilo_chrome_attach(31, 0);
        lilo_chrome_attach(32, 0);
        lilo_chrome_attach(33, 0);
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn search_plugin_ranks_candidates_short_circuits_suggestions_and_filters_omnibox() {
        let dir = temp_dir("search-plugin");
        let core = Core::open(&dir, |_| {}).unwrap();
        let (store, _) = Settings::open(&dir, "settings").unwrap();
        let settings = LiloSettings {
            store,
            defaults: Mutex::default(),
        };
        let space = "77777777-7777-7777-7777-777777777701";
        let open_tab = "77777777-7777-7777-7777-777777777710";
        call(&core, "spaces.put", &format!(r#"{{"id":"{space}"}}"#));
        call(
            &core,
            "windows.show",
            &format!(r#"{{"window":41,"space":"{space}"}}"#),
        );
        call(
            &core,
            "tabs.create",
            &format!(
                r#"{{"space":"{space}","tab":{{"id":"{open_tab}","url":"https://docs.example/rust","title":"Rust Guide"}}}}"#
            ),
        );
        call(
            &core,
            "visit",
            r#"{"url":"https://docs.example/rust-ref","title":"Rust Reference"}"#,
        );
        lilo_chrome_attach(41, 701);
        let _ = take_posted();

        let mut fallbacks = Vec::new();
        dispatch_batch(
            41,
            701,
            &raw const core,
            &raw const settings,
            ptr::null(),
            false,
            &[
                // Unified single-pass CommandBar candidate ranking on core channel.
                (
                    "core".into(),
                    r#"{"action":"searchCandidates","payload":{"query":"rust"}}"#.into(),
                ),
                // Empty and custom-engine searchSuggestions answer directly in 2 hops.
                (
                    "lilo".into(),
                    r#"{"action":"searchSuggestions","payload":{"query":"   ","engine":"google"}}"#
                        .into(),
                ),
                (
                    "lilo".into(),
                    r#"{"action":"searchSuggestions","payload":{"query":"rust","engine":"custom"}}"#
                        .into(),
                ),
                // Real network suggestion fetch falls back to SearchBridgeHandler.
                (
                    "lilo".into(),
                    r#"{"action":"searchSuggestions","payload":{"query":"rust","engine":"google"}}"#
                        .into(),
                ),
                // No-space omnibox input is dropped in Rust; keyword + space falls back to OmniboxBridgeHandler.
                (
                    "lilo".into(),
                    r#"{"action":"omniboxInputChanged","payload":{"sessionId":"s1","query":"gh"}}"#
                        .into(),
                ),
                (
                    "lilo".into(),
                    r#"{"action":"omniboxInputChanged","payload":{"sessionId":"s1","query":"gh lilo"}}"#
                        .into(),
                ),
            ],
            |ch, b| fallbacks.push((ch, String::from_utf8_lossy(b).into_owned())),
        );

        let posted = take_posted();
        assert_eq!(posted.len(), 3, "posted: {posted:?}");
        assert!(
            posted[0].1.contains(r#""event":"searchCandidates""#)
                && posted[0].1.contains(open_tab)
                && posted[0].1.contains("rust-ref"),
            "{}",
            posted[0].1
        );
        assert_eq!(
            posted[1].1,
            r#"{"event":"searchSuggestions","query":"   ","suggestions":[]}"#
        );
        assert_eq!(
            posted[2].1,
            r#"{"event":"searchSuggestions","query":"rust","suggestions":[]}"#
        );
        assert_eq!(fallbacks.len(), 2, "fallbacks: {fallbacks:?}");
        assert!(fallbacks[0].1.contains(r#""action":"searchSuggestions""#));
        assert!(fallbacks[1].1.contains(r#""query":"gh lilo""#));

        // Disabling searchSuggestions setting makes even known engines short-circuit in Rust.
        settings.store.set("searchSuggestions", Some("false"));
        fallbacks.clear();
        dispatch_batch(
            41,
            701,
            &raw const core,
            &raw const settings,
            ptr::null(),
            false,
            &[(
                "lilo".into(),
                r#"{"action":"searchSuggestions","payload":{"query":"rust","engine":"google"}}"#
                    .into(),
            )],
            |ch, b| fallbacks.push((ch, String::from_utf8_lossy(b).into_owned())),
        );
        assert!(fallbacks.is_empty());
        assert_eq!(
            take_posted()[0].1,
            r#"{"event":"searchSuggestions","query":"rust","suggestions":[]}"#
        );

        lilo_chrome_attach(41, 0);
        drop(settings);
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn flush_forwards_deferred_commands_that_fall_back_once_core_opens() {
        extern "C" fn capture(ctx: *mut c_void, ch: u32, json: *const u8, len: usize) {
            // SAFETY: `ctx` points to the test's local `Vec<(u32, String)>`.
            let out = unsafe { &mut *ctx.cast::<Vec<(u32, String)>>() };
            // SAFETY: `json` is valid for `len` bytes for the callback duration.
            let bytes = unsafe { std::slice::from_raw_parts(json, len) };
            out.push((ch, String::from_utf8_lossy(bytes).into_owned()));
        }

        let dir = std::env::temp_dir().join(format!("lilo-chrome-flush-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let core = LiloCore(Core::open(&dir, |_| {}).unwrap());
        call(
            &core.0,
            "downloads.insert",
            r#"{"item":{"url":"https://example.com/a.bin","filename":"a.bin","destinationPath":"/tmp/a.bin","bytesReceived":10,"totalBytes":100,"state":"inProgress","startedAt":1,"fileMissing":false,"source":"wk"}}"#,
        );

        lilo_chrome_attach(42, 702);
        let _ = take_posted();
        // Early boot: `core` is null, so `requestDownloadsSnapshot` is buffered in PENDING.
        let mut early_fallbacks = Vec::new();
        dispatch_batch(
            42,
            702,
            ptr::null(),
            ptr::null(),
            ptr::null(),
            true,
            &[(
                "lilo".into(),
                r#"{"action":"requestDownloadsSnapshot","payload":{}}"#.into(),
            )],
            |ch, b| early_fallbacks.push((ch, String::from_utf8_lossy(b).into_owned())),
        );
        assert!(early_fallbacks.is_empty());

        // Once `core` opens, the in-progress download requires Swift's live speed/ETA fallback.
        let mut flushed_fallbacks: Vec<(u32, String)> = Vec::new();
        // SAFETY: `core` and `flushed_fallbacks` are alive for the duration of the call.
        unsafe {
            lilo_chrome_flush(
                702,
                42,
                &raw const core,
                ptr::null(),
                ptr::null(),
                Some(capture),
                (&raw mut flushed_fallbacks).cast(),
            );
        }
        assert!(take_posted().is_empty());
        assert_eq!(flushed_fallbacks.len(), 1);
        assert_eq!(flushed_fallbacks[0].0, 0);
        assert!(
            flushed_fallbacks[0]
                .1
                .contains(r#""action":"requestDownloadsSnapshot""#)
        );

        lilo_chrome_attach(42, 0);
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
