//! Lilo's Rust stores behind a C interface, for the Swift app (`include/lilo_core.h`).
#![allow(unsafe_code, reason = "the C interface")]

use std::ffi::{OsStr, c_int, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr;
use std::sync::{Mutex, PoisonError};

use lilo_store::settings::Settings;
use stitch_sdk::json::{self, Value};

pub mod chrome;
pub mod extensions;
pub mod handler;
pub mod page;
pub mod session;
// Linked for its C interface, which the app calls through the same static library.
use stitch_embed as _;

#[derive(Debug)]
pub struct LiloSettings {
    store: Settings,
    defaults: Mutex<Vec<(String, String)>>,
}

impl LiloSettings {
    /// Writes `{"event":"settingsLoaded","settings":{...}}`, splicing defaults for keys not stored.
    pub(crate) fn write_loaded_json(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(br#"{"event":"settingsLoaded","settings":{"#);
        let mut any = false;
        self.store.each(|key, value| {
            if any {
                out.push(b',');
            }
            any = true;
            json::string(out, key);
            out.push(b':');
            json::string(out, value);
        });
        let defaults = self.defaults.lock().unwrap_or_else(PoisonError::into_inner);
        for (key, value) in defaults.iter() {
            if self.store.get(key, |stored| stored.is_none()) {
                if any {
                    out.push(b',');
                }
                any = true;
                json::string(out, key);
                out.push(b':');
                json::string(out, value);
            }
        }
        drop(defaults);
        out.extend_from_slice(b"}}");
    }

    /// Returns the Agents space UUIDs stored under `agentsSpaceId` (comma-separated).
    pub(crate) fn agents_space_ids(&self) -> Vec<lilo_store::tabs::Id> {
        self.store.get("agentsSpaceId", |stored| {
            stored.map_or_else(Vec::new, |raw| {
                raw.split(',').filter_map(handler::tabs::parse_id).collect()
            })
        })
    }

    /// True unless `searchSuggestions` is explicitly stored as `"false"` (matches `SettingsStore.searchSuggestions`).
    pub(crate) fn search_suggestions_enabled(&self) -> bool {
        self.store
            .get("searchSuggestions", |stored| stored != Some("false"))
    }

    /// Updates `key` to `value` respecting registered defaults; returns true when the effective value changed.
    pub(crate) fn set_with_defaults(&self, key: &str, value: &str) -> bool {
        let default = self
            .defaults
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone());
        let same = self.store.get(key, |stored| {
            stored
                .or(default.as_deref())
                .is_some_and(|cur| cur == value)
        });
        if same {
            return false;
        }
        if default
            .as_deref()
            .is_some_and(|fallback| value.is_empty() || value == fallback)
        {
            self.store.set(key, None);
        } else {
            self.store.set(key, Some(value));
        }
        session::changed(&self.store, key);
        true
    }
}

struct Context(*mut c_void);

// SAFETY: lilo_core_open's caller vouches that its context may be used from any thread.
unsafe impl Send for Context {}

impl Context {
    const fn get(&self) -> *mut c_void {
        self.0
    }
}

/// Told of each change a message made, on the thread that ran it: `length` bytes of JSON at `json`.
pub type Changed = extern "C" fn(context: *mut c_void, json: *const u8, length: usize);

#[derive(Debug)]
pub struct LiloCore(handler::Core);

/// Bytes Rust owns, given back with lilo_core_free.
#[repr(C)]
#[derive(Debug)]
pub struct LiloBytes {
    pub start: *mut u8,
    pub length: usize,
}

// SAFETY: lilo_core_open's caller vouches that its context may be used from any thread, at once.
unsafe impl Sync for Context {}

/// `length` bytes at `start`, which may be null when `length` is 0.
///
/// # Safety
/// A non-zero `length` names that many readable bytes at `start`, unchanged for `'a`.
const unsafe fn bytes<'a>(start: *const u8, length: usize) -> &'a [u8] {
    if length == 0 {
        return &[];
    }
    // SAFETY: the caller's contract.
    unsafe { std::slice::from_raw_parts(start, length) }
}

/// # Safety
/// `settings` comes from lilo_settings_open and is not closed; `key` names `key_len` readable bytes.
unsafe fn key<'a>(
    settings: *const LiloSettings,
    key: *const u8,
    key_len: usize,
) -> Option<(&'a Settings, &'a str)> {
    // SAFETY: the caller's contract.
    let settings = unsafe { &(*settings).store };
    // SAFETY: the caller's contract.
    let key = std::str::from_utf8(unsafe { bytes(key, key_len) }).ok()?;
    Some((settings, key))
}

/// Copies `value` into `buffer` when it fits, and returns its length either way.
///
/// # Safety
/// `buffer` names `capacity` writable bytes.
const unsafe fn copy_out(value: &[u8], buffer: *mut u8, capacity: usize) -> usize {
    if value.len() <= capacity && !value.is_empty() {
        // SAFETY: the caller's contract, and `value` is no longer than `capacity`.
        unsafe { ptr::copy_nonoverlapping(value.as_ptr(), buffer, value.len()) };
    }
    value.len()
}

/// Opens the settings kept in the directory `dir` (path bytes), or null with `*error` set to the errno. A write that
/// failed reaches each core's change callback.
///
/// # Safety
/// `dir` names `dir_len` readable bytes, and `error` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_settings_open(
    dir: *const u8,
    dir_len: usize,
    error: *mut c_int,
) -> *mut LiloSettings {
    // SAFETY: the caller's contract.
    let dir = Path::new(OsStr::from_bytes(unsafe { bytes(dir, dir_len) }));
    match Settings::open(dir, "settings") {
        Ok((store, _)) => Box::into_raw(Box::new(LiloSettings {
            store,
            defaults: Mutex::default(),
        })),
        Err(failure) => {
            // SAFETY: the caller's contract.
            unsafe { error.write(failure.raw_os_error().unwrap_or(0)) };
            ptr::null_mut()
        }
    }
}

/// Writes what is still queued, then frees `settings`.
///
/// # Safety
/// `settings` comes from lilo_settings_open, is not closed, and no call on it runs or follows.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_settings_close(settings: *mut LiloSettings) {
    // SAFETY: the caller's contract.
    drop(unsafe { Box::from_raw(settings) });
}

/// The length of the value at `key`, copied into `buffer` when it is at most `capacity`; -1 when there is
/// none. A longer value copies nothing: call again with a buffer that long.
///
/// # Safety
/// `settings` comes from lilo_settings_open and is not closed; `key` names `key_len` readable bytes and
/// `buffer` `capacity` writable ones.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_settings_get(
    settings: *const LiloSettings,
    key: *const u8,
    key_len: usize,
    buffer: *mut u8,
    capacity: usize,
) -> isize {
    // SAFETY: the caller's contract.
    let Some((settings, key)) = (unsafe { self::key(settings, key, key_len) }) else {
        return -1;
    };
    // The copy runs under the store's lock: no value is read past it.
    settings.get(key, |value| {
        value.map_or(-1, |value| {
            // SAFETY: the caller's contract.
            unsafe { copy_out(value.as_bytes(), buffer, capacity) }.cast_signed()
        })
    })
}

/// Stores `value` at `key`; keys and values are UTF-8, others are dropped. Readers see it at once, the disk
/// on the log writer's thread, the Stitch sessions it drives with the call.
///
/// # Safety
/// `settings` comes from lilo_settings_open and is not closed; `key` names `key_len` readable bytes and
/// `value` `value_len`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_settings_set(
    settings: *const LiloSettings,
    key: *const u8,
    key_len: usize,
    value: *const u8,
    value_len: usize,
) {
    // SAFETY: the caller's contract.
    let Some((settings, key)) = (unsafe { self::key(settings, key, key_len) }) else {
        return;
    };
    // SAFETY: the caller's contract.
    if let Ok(value) = std::str::from_utf8(unsafe { bytes(value, value_len) }) {
        settings.set(key, Some(value));
        session::changed(settings, key);
    }
}

/// Removes `key`, as lilo_settings_set stores.
///
/// # Safety
/// `settings` comes from lilo_settings_open and is not closed; `key` names `key_len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_settings_remove(
    settings: *const LiloSettings,
    key: *const u8,
    key_len: usize,
) {
    // SAFETY: the caller's contract.
    if let Some((settings, key)) = unsafe { self::key(settings, key, key_len) } {
        settings.set(key, None);
        session::changed(settings, key);
    }
}

/// Compacts the settings' log: a migration's one write after its sets.
///
/// # Safety
/// `settings` comes from lilo_settings_open and is not closed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_settings_fold(settings: *const LiloSettings) {
    // SAFETY: the caller's contract.
    unsafe { &(*settings).store }.fold();
}

/// Gives the Stitch profile `profile` the settings' languages (`languages`, BCP 47 tags joined by newlines, most
/// preferred first), fonts and site policies, and keeps them in step with the settings until the profile is gone.
///
/// # Safety
/// `settings` comes from lilo_settings_open and is not closed; `languages` names `languages_len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_session_configure(
    settings: *const LiloSettings,
    profile: u64,
    languages: *const u8,
    languages_len: usize,
) {
    // SAFETY: the caller's contract.
    let settings = unsafe { &*settings };
    // SAFETY: the caller's contract.
    let languages = String::from_utf8_lossy(unsafe { bytes(languages, languages_len) });
    let languages = languages
        .lines()
        .filter(|tag| !tag.is_empty())
        .take(16)
        .map(str::to_owned)
        .collect();
    session::configure(&settings.store, profile, languages);
}

/// Lets the connections of the configured profile `profile` to `host` (UTF-8) through with the leaf certificate of
/// SHA-256 `leaf` despite the net error `error`, until the profile is gone.
///
/// # Safety
/// `settings` comes from lilo_settings_open and is not closed; `host` names `host_len` readable bytes and `leaf` 32.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_session_allow_certificate(
    settings: *const LiloSettings,
    profile: u64,
    host: *const u8,
    host_len: usize,
    error: i32,
    leaf: *const u8,
) {
    // SAFETY: the caller's contract.
    let settings = unsafe { &*settings };
    // SAFETY: the caller's contract.
    let (Ok(host), Ok(leaf)) = (
        std::str::from_utf8(unsafe { bytes(host, host_len) }),
        <[u8; 32]>::try_from(unsafe { bytes(leaf, 32) }),
    ) else {
        return;
    };
    session::allow_certificate(&settings.store, profile, host, error, leaf);
}

/// Hands the Stitch profile `profile` the website cookies a copy of the installed Lilo left for its Lilo profile folder
/// `folder` (UTF-8), once. Replies how many it was handed, or -1 when the import failed.
///
/// # Safety
/// `folder` names `folder_len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_session_import_cookies(
    profile: u64,
    folder: *const u8,
    folder_len: usize,
) -> i64 {
    // SAFETY: the caller's contract.
    let Ok(folder) = std::str::from_utf8(unsafe { bytes(folder, folder_len) }) else {
        return -1;
    };
    session::import_cookies(profile, Path::new(folder))
        .map_or(-1, |count| i64::try_from(count).unwrap_or(i64::MAX))
}

/// The Stitch profile `profile` is destroyed: lilo_session_configure's state of it goes.
#[unsafe(no_mangle)]
pub extern "C" fn lilo_session_end(profile: u64) {
    session::end(profile);
}

/// Every setting as one JSON object of strings: its length, copied into `buffer` when it is at most
/// `capacity`, as lilo_settings_get does.
///
/// # Safety
/// `settings` comes from lilo_settings_open and is not closed; `buffer` names `capacity` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_settings_all(
    settings: *const LiloSettings,
    buffer: *mut u8,
    capacity: usize,
) -> usize {
    let mut json = vec![b'{'];
    // SAFETY: the caller's contract.
    unsafe { &(*settings).store }.each(|key, value| {
        if json.len() > 1 {
            json.push(b',');
        }
        json::string(&mut json, key);
        json.push(b':');
        json::string(&mut json, value);
    });
    json.push(b'}');
    // SAFETY: the caller's contract.
    unsafe { copy_out(&json, buffer, capacity) }
}

/// Registers default key/value strings (as a JSON object) spliced into `settingsLoaded` when unset.
///
/// # Safety
/// `settings` comes from lilo_settings_open and is not closed; `json` names `length` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_settings_set_defaults(
    settings: *const LiloSettings,
    json_bytes: *const u8,
    length: usize,
) {
    // SAFETY: the caller's contract.
    let settings = unsafe { &*settings };
    // SAFETY: the caller's contract.
    let raw = unsafe { bytes(json_bytes, length) };
    let Ok(Value::Object(entries)) = json::parse(raw) else {
        return;
    };
    let mut pairs: Vec<(String, String)> = entries
        .into_iter()
        .filter_map(|(k, v)| Some((k.into_owned(), v.as_str()?.to_owned())))
        .collect();
    pairs.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    *settings
        .defaults
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = pairs;
}

/// Writes `{"event":"settingsLoaded","settings":{...}}` with defaults spliced in into `*reply`; free with lilo_core_free.
///
/// # Safety
/// `settings` comes from lilo_settings_open and is not closed; `reply` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_settings_loaded_json(
    settings: *const LiloSettings,
    reply: *mut LiloBytes,
) {
    // SAFETY: the caller's contract.
    let settings = unsafe { &*settings };
    let mut out = Vec::with_capacity(256);
    settings.write_loaded_json(&mut out);
    let out = Box::into_raw(out.into_boxed_slice());
    // SAFETY: the caller's contract.
    unsafe {
        reply.write(LiloBytes {
            start: out.cast(),
            length: out.len(),
        });
    }
}

/// Opens the stores of the profile kept in the directory `dir` (path bytes), or null with `*error` set to the errno.
///
/// # Safety
/// `dir` names `dir_len` readable bytes, `error` is writable, and `context` may be used from any thread, at once,
/// until lilo_core_close returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_core_open(
    dir: *const u8,
    dir_len: usize,
    changed: Changed,
    context: *mut c_void,
    error: *mut c_int,
) -> *mut LiloCore {
    // SAFETY: the caller's contract.
    let dir = Path::new(OsStr::from_bytes(unsafe { bytes(dir, dir_len) }));
    let context = Context(context);
    match handler::Core::open(dir, move |json| {
        changed(context.get(), json.as_ptr(), json.len());
    }) {
        Ok(core) => Box::into_raw(Box::new(LiloCore(core))),
        Err(failure) => {
            // SAFETY: the caller's contract.
            unsafe { error.write(failure.raw_os_error().unwrap_or(0)) };
            ptr::null_mut()
        }
    }
}

/// Waits for the stores' background work, then frees `core`.
///
/// # Safety
/// `core` comes from lilo_core_open, is not closed, and no call on it runs or follows.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_core_close(core: *mut LiloCore) {
    // SAFETY: the caller's contract.
    drop(unsafe { Box::from_raw(core) });
}

/// Runs the `{"action","payload"}` JSON message of `length` bytes at `message`, from any thread, and sets `*reply`
/// to its reply: empty when it has none, `{"error"}` when it failed.
///
/// # Safety
/// `core` comes from lilo_core_open and is not closed; `message` names `length` readable bytes and `reply` is
/// writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_core_handle(
    core: *const LiloCore,
    message: *const u8,
    length: usize,
    reply: *mut LiloBytes,
) {
    // SAFETY: the caller's contract.
    let core = unsafe { &(*core).0 };
    // SAFETY: the caller's contract.
    let out = Box::into_raw(
        core.handle(unsafe { bytes(message, length) })
            .into_boxed_slice(),
    );
    // SAFETY: the caller's contract.
    unsafe {
        reply.write(LiloBytes {
            start: out.cast(),
            length: out.len(),
        });
    }
}

/// Posts the loading, history and error of tab `tab`'s page (lilo_tab_page_attach), the 16 bytes of its UUID, to the
/// chrome, read from the engine; `lost` is the UTF-8 URL no page could be made for, which the tab shows lost while it has
/// none, empty for none. On the Stitch thread.
///
/// # Safety
/// `core` comes from lilo_core_open and is not closed; `tab` names 16 readable bytes and `lost` `lost_len`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_tab_page_changed(
    core: *const LiloCore,
    tab: *const u8,
    lost: *const u8,
    lost_len: usize,
) {
    // SAFETY: the caller's contract.
    let core = unsafe { &(*core).0 };
    // SAFETY: the caller's contract.
    let lost = std::str::from_utf8(unsafe { bytes(lost, lost_len) }).unwrap_or_default();
    // SAFETY: the caller's contract.
    core.page_changed(
        u128::from_be_bytes(unsafe { tab.cast::<[u8; 16]>().read_unaligned() }),
        lost,
    );
}

/// Monotonic counter bumped when a direct Rust chrome plugin reorders tabs in `core`.
///
/// # Safety
/// `core` comes from lilo_core_open and is not closed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_core_tabs_reorder_version(core: *const LiloCore) -> u64 {
    // SAFETY: the caller's contract.
    unsafe { &(*core).0 }.tabs_reorder_version()
}

/// The user's decision on the permission type `kind` for `origin`, both UTF-8, from memory: 1 allowed, 0 denied, -1
/// undecided.
///
/// # Safety
/// `core` comes from lilo_core_open and is not closed; `origin` names `origin_len` readable bytes and `kind`
/// `kind_len`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_core_permission(
    core: *const LiloCore,
    origin: *const u8,
    origin_len: usize,
    kind: *const u8,
    kind_len: usize,
) -> c_int {
    // SAFETY: the caller's contract.
    let core = unsafe { &(*core).0 };
    // SAFETY: the caller's contract.
    let origin = std::str::from_utf8(unsafe { bytes(origin, origin_len) });
    // SAFETY: the caller's contract.
    let kind = std::str::from_utf8(unsafe { bytes(kind, kind_len) });
    let (Ok(origin), Ok(kind)) = (origin, kind) else {
        return -1;
    };
    core.permission(origin, kind).map_or(-1, c_int::from)
}

/// The zoom kept for the host `host`, UTF-8, from memory: the private space's of `partition` over the profile's, the
/// profile's alone when `partition_len` is 0; NaN when none.
///
/// # Safety
/// `core` comes from lilo_core_open and is not closed; `host` names `host_len` readable bytes and `partition`
/// `partition_len`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_core_zoom(
    core: *const LiloCore,
    host: *const u8,
    host_len: usize,
    partition: *const u8,
    partition_len: usize,
) -> f64 {
    // SAFETY: the caller's contract.
    let core = unsafe { &(*core).0 };
    // SAFETY: the caller's contract.
    let Ok(host) = std::str::from_utf8(unsafe { bytes(host, host_len) }) else {
        return f64::NAN;
    };
    // SAFETY: the caller's contract.
    let partition = std::str::from_utf8(unsafe { bytes(partition, partition_len) })
        .ok()
        .filter(|partition| !partition.is_empty());
    core.zoom(host, partition).unwrap_or(f64::NAN)
}

/// The `(name, blob)` pairs of `packed`: each a name length and a blob length (u32, little endian), the name, UTF-8,
/// then the blob. A torn or invalid pair ends them.
fn unpack(mut packed: &[u8]) -> Vec<(&str, &[u8])> {
    let mut pairs = Vec::new();
    while let Some(pair) = (|| {
        let length =
            |at: usize| Some(u32::from_le_bytes(packed.get(at..at + 4)?.try_into().ok()?) as usize);
        let (name, rest) = packed.get(8..)?.split_at_checked(length(0)?)?;
        let (blob, rest) = rest.split_at_checked(length(4)?)?;
        Some((std::str::from_utf8(name).ok()?, blob, rest))
    })() {
        pairs.push((pair.0, pair.1));
        packed = pair.2;
    }
    pairs
}

fn pack(pairs: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut packed = Vec::with_capacity(
        pairs
            .iter()
            .map(|(name, blob)| 8 + name.len() + blob.len())
            .sum(),
    );
    for (name, blob) in pairs {
        for length in [name.len(), blob.len()] {
            packed.extend_from_slice(&u32::try_from(length).unwrap_or(u32::MAX).to_le_bytes());
        }
        packed.extend_from_slice(name.as_bytes());
        packed.extend_from_slice(blob);
    }
    packed
}

/// The errno of a failure that has none.
const EIO: c_int = 5;

/// Sets `*reply` to the saved page states of `space`'s tabs in the profile directory `dir`, as lilo_core_put_states
/// takes them, and returns 0, or the errno. It reads the files alone: no core needs to be open.
///
/// # Safety
/// `dir` names `dir_len` readable bytes, `space` `space_len`, and `reply` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_core_load_states(
    dir: *const u8,
    dir_len: usize,
    space: *const u8,
    space_len: usize,
    reply: *mut LiloBytes,
) -> c_int {
    // SAFETY: the caller's contract.
    let dir = Path::new(OsStr::from_bytes(unsafe { bytes(dir, dir_len) }));
    // SAFETY: the caller's contract.
    let space = std::str::from_utf8(unsafe { bytes(space, space_len) }).unwrap_or_default();
    let packed = match lilo_store::states::load(dir, space) {
        Ok(states) => pack(&states),
        Err(error) => return error.raw_os_error().unwrap_or(EIO),
    };
    let out = Box::into_raw(packed.into_boxed_slice());
    // SAFETY: the caller's contract.
    unsafe {
        reply.write(LiloBytes {
            start: out.cast(),
            length: out.len(),
        });
    }
    0
}

/// Makes the `packed` `(tab, blob)` pairs the saved page states of `space`'s tabs, writing only the blobs that changed,
/// and returns 0, or the errno.
///
/// # Safety
/// `core` comes from lilo_core_open and is not closed; `space` names `space_len` readable bytes and `packed`
/// `packed_len`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_core_put_states(
    core: *const LiloCore,
    space: *const u8,
    space_len: usize,
    packed: *const u8,
    packed_len: usize,
) -> c_int {
    // SAFETY: the caller's contract.
    let core = unsafe { &(*core).0 };
    // SAFETY: the caller's contract.
    let Ok(space) = std::str::from_utf8(unsafe { bytes(space, space_len) }) else {
        return EIO;
    };
    // SAFETY: the caller's contract.
    let states = unpack(unsafe { bytes(packed, packed_len) });
    match core.put_states(space, &states, false) {
        Ok(()) => 0,
        Err(error) => error.raw_os_error().unwrap_or(EIO),
    }
}

#[derive(Debug)]
pub struct LiloApp(handler::app::AppCore);

/// Opens the app's windows and spaces index kept in the directory `dir` (path bytes), or null with `*error` set to the
/// errno.
///
/// # Safety
/// `dir` names `dir_len` readable bytes and `error` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_app_open(
    dir: *const u8,
    dir_len: usize,
    error: *mut c_int,
) -> *mut LiloApp {
    // SAFETY: the caller's contract.
    let dir = Path::new(OsStr::from_bytes(unsafe { bytes(dir, dir_len) }));
    match handler::app::AppCore::open(dir) {
        Ok(app) => Box::into_raw(Box::new(LiloApp(app))),
        Err(failure) => {
            // SAFETY: the caller's contract.
            unsafe { error.write(failure.raw_os_error().unwrap_or(0)) };
            ptr::null_mut()
        }
    }
}

/// Waits for its log, then frees `app`.
///
/// # Safety
/// `app` comes from lilo_app_open, is not closed, and no call on it runs or follows.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_app_close(app: *mut LiloApp) {
    // SAFETY: the caller's contract.
    drop(unsafe { Box::from_raw(app) });
}

/// Runs a message as lilo_core_handle does, on the app's store.
///
/// # Safety
/// `app` comes from lilo_app_open and is not closed; `message` names `length` readable bytes and `reply` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_app_handle(
    app: *const LiloApp,
    message: *const u8,
    length: usize,
    reply: *mut LiloBytes,
) {
    // SAFETY: the caller's contract.
    let app = unsafe { &(*app).0 };
    // SAFETY: the caller's contract.
    let out = Box::into_raw(
        app.handle(unsafe { bytes(message, length) })
            .into_boxed_slice(),
    );
    // SAFETY: the caller's contract.
    unsafe {
        reply.write(LiloBytes {
            start: out.cast(),
            length: out.len(),
        });
    }
}

/// Monotonic counter bumped on every space mutation in `app`.
///
/// # Safety
/// `app` comes from lilo_app_open and is not closed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_app_spaces_version(app: *const LiloApp) -> u64 {
    // SAFETY: the caller's contract.
    unsafe { &(*app).0 }.spaces_version()
}

/// Runs a reader of another browser's files, `{"action","payload"}` (see `lilo_store::import`), and sets `*reply` as
/// lilo_core_handle does. Needs no open store.
///
/// # Safety
/// `message` names `length` readable bytes and `reply` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_import(message: *const u8, length: usize, reply: *mut LiloBytes) {
    // SAFETY: the caller's contract.
    let out = Box::into_raw(handler::import(unsafe { bytes(message, length) }).into_boxed_slice());
    // SAFETY: the caller's contract.
    unsafe {
        reply.write(LiloBytes {
            start: out.cast(),
            length: out.len(),
        });
    }
}

/// Stateless tab-lifecycle candidate evaluator backing `TabLifecycleCoordinator` in Swift.
///
/// # Safety
/// `message` names `length` readable bytes and `reply` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_lifecycle_evaluate(
    message: *const u8,
    length: usize,
    reply: *mut LiloBytes,
) {
    // SAFETY: the caller's contract.
    let out = Box::into_raw(
        handler::lifecycle::evaluate_stateless(unsafe { bytes(message, length) })
            .into_boxed_slice(),
    );
    // SAFETY: the caller's contract.
    unsafe {
        reply.write(LiloBytes {
            start: out.cast(),
            length: out.len(),
        });
    }
}

/// Registers a Stitch profile handle with lilo-core's Rust extension host.
///
/// # Safety
/// `core` is null or a live `LiloCore` from `lilo_core_open`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_ext_profile_register(
    profile: u64,
    is_private: bool,
    core: *const LiloCore,
) {
    // SAFETY: caller upholds `core` validity when non-null.
    let core_ref = unsafe { core.as_ref() }.map(|c| &c.0);
    extensions::register_profile(profile, is_private, core_ref);
}

/// Unregisters a Stitch profile handle and destroys its extension DevTools views.
#[unsafe(no_mangle)]
pub extern "C" fn lilo_ext_profile_unregister(profile: u64) {
    extensions::unregister_profile(profile);
}

/// Synchronizes a Stitch profile's extensions from a JSON array of wanted extension specs.
///
/// # Safety
/// `json_bytes` names `length` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_ext_sync(profile: u64, json_bytes: *const u8, length: usize) {
    // SAFETY: the caller's contract.
    extensions::sync_extensions(profile, unsafe { bytes(json_bytes, length) });
}

/// Reports a `STITCH_EVENT_DONE` to the Rust extension host; returns true if `tag` belonged to it.
///
/// # Safety
/// `stitch_id` names `stitch_id_len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_ext_done(
    profile: u64,
    tag: u64,
    stitch_id: *const u8,
    stitch_id_len: usize,
    failed: bool,
) -> bool {
    // SAFETY: the caller's contract.
    let sid = std::str::from_utf8(unsafe { bytes(stitch_id, stitch_id_len) }).unwrap_or_default();
    extensions::handle_done(profile, tag, sid, failed)
}

/// Returns whether `profile` has any loaded or loading extensions.
#[unsafe(no_mangle)]
pub extern "C" fn lilo_ext_has_extensions(profile: u64) -> bool {
    extensions::has_extensions(profile)
}

/// Dispatches an extension event (`action.onClicked`, `contextMenus.onClicked`, etc.) to `lilo_id`.
///
/// # Safety
/// All byte pointers name readable slices for their lengths.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_ext_send_event(
    profile: u64,
    lilo_id: *const u8,
    lilo_id_len: usize,
    name: *const u8,
    name_len: usize,
    args_json: *const u8,
    args_len: usize,
) -> bool {
    // SAFETY: the caller's contract.
    let (Ok(id), Ok(name), Ok(args)) = (
        std::str::from_utf8(unsafe { bytes(lilo_id, lilo_id_len) }),
        std::str::from_utf8(unsafe { bytes(name, name_len) }),
        std::str::from_utf8(unsafe { bytes(args_json, args_len) }),
    ) else {
        return false;
    };
    extensions::send_event(profile, id, name, args)
}

/// Routes a `STITCH_EVENT_EXTENSION_CALL` or `STITCH_EVENT_EXTENSION_NOTICE` through Rust.
/// Writes an empty slice when handled completely in Rust, or a JSON UI directive into `*directive`.
///
/// # Safety
/// `core` is null or live; string pointers name readable slices; `directive` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_ext_handle_event(
    profile: u64,
    core: *const LiloCore,
    is_notice: bool,
    reply_raw: u64,
    caller_stitch_id: *const u8,
    caller_len: usize,
    method: *const u8,
    method_len: usize,
    args_json: *const u8,
    args_len: usize,
    tab: i32,
    directive: *mut LiloBytes,
) {
    // SAFETY: caller upholds `core` validity when non-null.
    let core_ref = unsafe { core.as_ref() }.map(|c| &c.0);
    // SAFETY: the caller's contract.
    let caller =
        std::str::from_utf8(unsafe { bytes(caller_stitch_id, caller_len) }).unwrap_or_default();
    // SAFETY: the caller's contract.
    let method = std::str::from_utf8(unsafe { bytes(method, method_len) }).unwrap_or_default();
    // SAFETY: the caller's contract.
    let args = std::str::from_utf8(unsafe { bytes(args_json, args_len) }).unwrap_or_default();
    let out = Box::into_raw(
        extensions::handle_event(
            profile, core_ref, is_notice, reply_raw, caller, method, args, tab,
        )
        .into_boxed_slice(),
    );
    // SAFETY: the caller's contract.
    unsafe {
        directive.write(LiloBytes {
            start: out.cast(),
            length: out.len(),
        });
    }
}

/// Resolves a pending `webstorePrivate.beginInstallWithManifest3` user confirmation.
///
/// # Safety
/// `ext_id` names `ext_id_len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_ext_webstore_confirm(
    profile: u64,
    ext_id: *const u8,
    ext_id_len: usize,
    reply_raw: u64,
    approved: bool,
) -> bool {
    // SAFETY: the caller's contract.
    let Ok(id) = std::str::from_utf8(unsafe { bytes(ext_id, ext_id_len) }) else {
        return false;
    };
    extensions::webstore_confirm(profile, id, reply_raw, approved)
}

/// Opens hidden `STITCH_VIEW_DEVTOOLS` pages for installed extensions with `devtools_page`.
#[unsafe(no_mangle)]
pub extern "C" fn lilo_ext_devtools_open(profile: u64, inspected_tab_id: i32) -> u32 {
    extensions::devtools_open(profile, inspected_tab_id)
}

/// Destroys all `STITCH_VIEW_DEVTOOLS` pages and panels for `inspected_tab_id`.
#[unsafe(no_mangle)]
pub extern "C" fn lilo_ext_devtools_close(profile: u64, inspected_tab_id: i32) {
    extensions::devtools_close(profile, inspected_tab_id);
}

/// Writes the current DevTools extension panels/sidebars/buttons/recorder JSON into `*reply`.
///
/// # Safety
/// `reply` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_ext_devtools_state(
    profile: u64,
    inspected_tab_id: i32,
    reply: *mut LiloBytes,
) {
    let out = Box::into_raw(
        extensions::devtools_state_json(profile, inspected_tab_id).into_boxed_slice(),
    );
    // SAFETY: the caller's contract.
    unsafe {
        reply.write(LiloBytes {
            start: out.cast(),
            length: out.len(),
        });
    }
}

/// Writes the current side panel info JSON for `lilo_id` and `tab_id` (<0 for global) into `*reply`.
///
/// # Safety
/// `lilo_id` names `lilo_id_len` readable bytes; `reply` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_ext_side_panel_info(
    profile: u64,
    lilo_id: *const u8,
    lilo_id_len: usize,
    tab_id: i32,
    reply: *mut LiloBytes,
) {
    // SAFETY: the caller's contract.
    let id = std::str::from_utf8(unsafe { bytes(lilo_id, lilo_id_len) }).unwrap_or_default();
    let out = Box::into_raw(
        extensions::side_panel_info_json(profile, id, (tab_id >= 0).then_some(tab_id))
            .into_boxed_slice(),
    );
    // SAFETY: the caller's contract.
    unsafe {
        reply.write(LiloBytes {
            start: out.cast(),
            length: out.len(),
        });
    }
}

/// Applies batched extension tab placements atomically with automatic `STITCH_EXTENSION_TAB_INDEX_SHIFT`.
///
/// # Safety
/// `placements_json` names `length` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_ext_place_tabs(
    profile: u64,
    placements_json: *const u8,
    length: usize,
    mute_reply_raw: u64,
) -> bool {
    // SAFETY: the caller's contract.
    extensions::place_tabs(
        profile,
        unsafe { bytes(placements_json, length) },
        mute_reply_raw,
    )
}

/// Publishes a host data event via `stitch_profile_publish_extension_data_event` (fail-closed on private).
///
/// # Safety
/// `name` and `args_json` name readable slices for their lengths.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_ext_publish_data_event(
    profile: u64,
    name: *const u8,
    name_len: usize,
    args_json: *const u8,
    args_len: usize,
    is_private_source: bool,
) -> bool {
    // SAFETY: the caller's contract.
    let (Ok(name), Ok(args)) = (
        std::str::from_utf8(unsafe { bytes(name, name_len) }),
        std::str::from_utf8(unsafe { bytes(args_json, args_len) }),
    ) else {
        return false;
    };
    extensions::publish_data_event(profile, name, args, is_private_source)
}

/// Discards a committed Stitch tab via `stitch-sdk`.
#[unsafe(no_mangle)]
pub extern "C" fn lilo_ext_view_discard(view: u64) -> bool {
    extensions::discard_view(view)
}

/// Sets a Stitch view's zoom factor via `stitch-sdk`.
#[unsafe(no_mangle)]
pub extern "C" fn lilo_ext_view_set_zoom(view: u64, factor: f32) -> bool {
    extensions::set_view_zoom(view, factor)
}

/// Destroys a placed Stitch view as part of closing its window (`windows.onRemoved` on last tab).
#[unsafe(no_mangle)]
pub extern "C" fn lilo_ext_view_destroy_for_window_close(view: u64) -> bool {
    extensions::destroy_view_for_window_close(view)
}

/// Frees a reply of lilo_core_handle, lilo_app_handle, lilo_import or lilo_lifecycle_evaluate.
///
/// # Safety
/// `bytes` is a reply of lilo_core_handle, lilo_app_handle or lilo_import, not freed yet.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lilo_core_free(bytes: LiloBytes) {
    // SAFETY: the caller's contract: a boxed slice of that length.
    drop(unsafe { Box::from_raw(ptr::slice_from_raw_parts_mut(bytes.start, bytes.length)) });
}
