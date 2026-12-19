/* Lilo's Rust stores, for the Swift app. Each function's contract is the doc comment of its Rust definition in
 * crates/lilo-core/src (lib.rs, chrome.rs). In its own directory: Xcode copies every library's headers into one. */
#ifndef LILO_CORE_H
#define LILO_CORE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <sys/types.h>

typedef struct LiloSettings LiloSettings;

/* The settings kept in the directory `dir`, or NULL with *error set. */
LiloSettings *lilo_settings_open(const uint8_t *dir, size_t dir_len, int *error);
/* Writes what is still queued, then frees `settings`. */
void lilo_settings_close(LiloSettings *settings);
/* The value's length, copied into `buffer` when at most `capacity`; -1 when there is none. */
ssize_t lilo_settings_get(const LiloSettings *settings, const uint8_t *key, size_t key_len, uint8_t *buffer,
                          size_t capacity);
/* Stores `value` at `key`; an empty value may be NULL. */
void lilo_settings_set(const LiloSettings *settings, const uint8_t *key, size_t key_len, const uint8_t *value,
                       size_t value_len);
/* Removes `key`. */
void lilo_settings_remove(const LiloSettings *settings, const uint8_t *key, size_t key_len);
/* Compacts the settings' log. */
void lilo_settings_fold(const LiloSettings *settings);
/* Every setting as one JSON object of strings: its length, copied into `buffer` when at most `capacity`. */
size_t lilo_settings_all(const LiloSettings *settings, uint8_t *buffer, size_t capacity);
/* Registers default key/value strings (as a JSON object) spliced into `settingsLoaded` when unset. */
void lilo_settings_set_defaults(const LiloSettings *settings, const uint8_t *json, size_t length);
/* Keeps the Stitch profile `profile` in step with the settings: `languages` are BCP 47 tags joined by newlines. */
void lilo_session_configure(const LiloSettings *settings, uint64_t profile, const uint8_t *languages,
                            size_t languages_len);
/* Lets the profile's connections to `host` through with the 32-byte leaf SHA-256 `leaf` despite `error`. */
void lilo_session_allow_certificate(const LiloSettings *settings, uint64_t profile, const uint8_t *host,
                                    size_t host_len, int32_t error, const uint8_t *leaf);
/* Hands the Stitch profile `profile` the website cookies a copy of the installed Lilo left for its Lilo profile folder
 * `folder` (UTF-8), once: how many it was handed, or -1 when the import failed. */
int64_t lilo_session_import_cookies(uint64_t profile, const uint8_t *folder, size_t folder_len);
/* The Stitch profile `profile` is destroyed: what lilo_session_configure kept of it goes. */
void lilo_session_end(uint64_t profile);

typedef struct LiloCore LiloCore;

/* Bytes Rust owns, given back with lilo_core_free. */
typedef struct {
    uint8_t *start;
    size_t length;
} LiloBytes;

/* Told of each change a message made, on the thread that ran it, as JSON: {"visited":HistoryItem} or
 * {"removed":{"allHistory","urls"}}. */
typedef void (*LiloChanged)(void *context, const uint8_t *json, size_t length);

/* The stores of the profile kept in the directory `dir`, or NULL with *error set. */
LiloCore *lilo_core_open(const uint8_t *dir, size_t dir_len, LiloChanged changed, void *context, int *error);
/* Waits for the stores' background work, then frees `core`. */
void lilo_core_close(LiloCore *core);
/* Runs the {"action","payload"} JSON message, from any thread, and sets *reply: empty when there is none, {"error"}
 * when it failed. A History page's reply carries, after a NUL, a "site\turl\n" line per row for its favicons. */
void lilo_core_handle(const LiloCore *core, const uint8_t *message, size_t length, LiloBytes *reply);
/* Monotonic counter bumped when a direct Rust chrome plugin reorders tabs in `core`. */
uint64_t lilo_core_tabs_reorder_version(const LiloCore *core);
/* The user's decision on the permission type `kind` for `origin`, from memory: 1 allowed, 0 denied, -1 undecided. */
int lilo_core_permission(const LiloCore *core, const uint8_t *origin, size_t origin_len, const uint8_t *kind,
                         size_t kind_len);
/* The zoom kept for `host`, a private space's of `partition` over the profile's (none when partition_len is 0), from
 * memory; NaN when none. */
double lilo_core_zoom(const LiloCore *core, const uint8_t *host, size_t host_len, const uint8_t *partition,
                      size_t partition_len);
/* Sets *reply to the saved page states of `space`'s tabs in the profile directory `dir`, as (u32 tab length, u32 blob
 * length, tab, blob) pairs, and returns 0, or the errno. Needs no open core; the reply goes back with lilo_core_free. */
int lilo_core_load_states(const uint8_t *dir, size_t dir_len, const uint8_t *space, size_t space_len, LiloBytes *reply);
/* Makes the packed (tab, blob) pairs the saved page states of `space`'s tabs, writing only what changed, and returns 0,
 * or the errno. */
int lilo_core_put_states(const LiloCore *core, const uint8_t *space, size_t space_len, const uint8_t *packed,
                         size_t packed_len);
/* Frees a reply of lilo_core_handle, lilo_app_handle, lilo_import, lilo_core_load_states or lilo_settings_loaded_json. */
void lilo_core_free(LiloBytes bytes);
/* Writes `{"event":"settingsLoaded","settings":{...}}` with defaults spliced in into *reply; free with lilo_core_free. */
void lilo_settings_loaded_json(const LiloSettings *settings, LiloBytes *reply);

typedef struct LiloApp LiloApp;

/* The app's windows and spaces index kept in the directory `dir`, or NULL with *error set. */
LiloApp *lilo_app_open(const uint8_t *dir, size_t dir_len, int *error);
/* Waits for its log, then frees `app`. */
void lilo_app_close(LiloApp *app);
/* Runs the {"action","payload"} JSON message, from any thread, and sets *reply as lilo_core_handle does. */
void lilo_app_handle(const LiloApp *app, const uint8_t *message, size_t length, LiloBytes *reply);
/* Monotonic counter bumped on every space mutation in `app`. */
uint64_t lilo_app_spaces_version(const LiloApp *app);

/* Runs a reader of another browser's files, or copies another Lilo's folder in (lilo.copyIn), the {"action","payload"}
 * JSON message, from any thread, and sets *reply as lilo_core_handle does. Needs no open store. */
void lilo_import(const uint8_t *message, size_t length, LiloBytes *reply);
/* Stateless tab-lifecycle candidate selector/sorter backing TabLifecycleCoordinator; free *reply with lilo_core_free. */
void lilo_lifecycle_evaluate(const uint8_t *message, size_t length, LiloBytes *reply);

/* Makes the Stitch view `view` the page of the tab whose UUID is the 16 bytes at `tab`, in place of `replaced`; 0 forgets
 * the tab's page, ask and loss unless another view took `replaced`'s place. lilo-core reads the loading, history and
 * error the chrome shows from it. On the Stitch thread, as every lilo_tab_ call. */
void lilo_tab_page_attach(const uint8_t *tab, uint64_t view, uint64_t replaced);
/* Lilo asks the tab to load the UTF-8 URL `url`: it shows loading from now until its page's engine answers.
 * Navigates the tab's page, false when it has none or the engine refused; an empty `url` only marks the ask, for a page
 * being made to load it. */
bool lilo_tab_load(const uint8_t *tab, const uint8_t *url, size_t url_len);
/* The tab's page delivered an update of `changed`, STITCH_CHANGED_ bits: the first that tells its URL, loading, history or
 * error answers Lilo's ask, whether the load started, failed, stayed in the document or was refused. */
void lilo_tab_page_updated(const uint8_t *tab, uint32_t changed);
/* Whether the tab shows loading: a load Lilo asked the engine has not taken up yet, or its page's. */
bool lilo_tab_page_loading(const uint8_t *tab);
/* Posts the loading, history and error of the tab's page to the chrome, read from the engine; `lost` is the UTF-8 URL
 * no page could be made for, which the tab shows lost while it has none, empty for none. */
void lilo_tab_page_changed(const LiloCore *core, const uint8_t *tab, const uint8_t *lost, size_t lost_len);
/* Makes the Stitch page `page` the chrome of lilo-core's window `window`, 0 to unlink it: lilo-core posts the window's
 * sidebar events there, numbered. On the Stitch thread, as every lilo_chrome_ call. */
void lilo_chrome_attach(uint64_t window, uint64_t page);
/* Hides or shows `window`'s chrome; true when shown again after skipping an event: the host sends the whole state. */
bool lilo_chrome_hide(uint64_t window, bool hidden);
/* Fallback invoked by lilo_chrome_drain for messages that require the Swift/AppKit host (`channel`: 0 = lilo, 1 = core). */
typedef void (*LiloChromeFallback)(void *context, uint32_t channel, const uint8_t *json, size_t length);
/* Drains messages from Stitch `page` (attached to `window`, which may be 0 at boot) through lilo-core's stitch-sdk
 * command router (V8 <-> Rust in 2 hops), forwarding AppKit-only actions to `fallback`. Returns 0 on success. */
int lilo_chrome_drain(uint64_t page, uint64_t window, const LiloCore *core, const LiloSettings *settings,
                      const LiloApp *app, bool defer_unready, LiloChromeFallback fallback, void *context);
/* Replays pure-data chrome commands buffered for `page` during early boot once `core`, `settings` or `app` are ready,
 * forwarding any command that now requires Swift/AppKit handling to `fallback`. */
void lilo_chrome_flush(uint64_t page, uint64_t window, const LiloCore *core, const LiloSettings *settings,
                       const LiloApp *app, LiloChromeFallback fallback, void *context);

/* Registers a Stitch profile handle with lilo-core's Rust extension host. */
void lilo_ext_profile_register(uint64_t profile, bool is_private, const LiloCore *core);
/* Unregisters a Stitch profile handle and destroys its extension DevTools views. */
void lilo_ext_profile_unregister(uint64_t profile);
/* Synchronizes a Stitch profile's extensions from a JSON array of wanted extension specs. */
void lilo_ext_sync(uint64_t profile, const uint8_t *json_bytes, size_t length);
/* Reports STITCH_EVENT_DONE to the Rust extension host; returns true if `tag` belonged to it. */
bool lilo_ext_done(uint64_t profile, uint64_t tag, const uint8_t *stitch_id, size_t stitch_id_len, bool failed);
/* Returns whether `profile` has any loaded or loading extensions. */
bool lilo_ext_has_extensions(uint64_t profile);
/* Dispatches an extension event (action.onClicked, contextMenus.onClicked, etc.) to `lilo_id`. */
bool lilo_ext_send_event(uint64_t profile, const uint8_t *lilo_id, size_t lilo_id_len, const uint8_t *name,
                         size_t name_len, const uint8_t *args_json, size_t args_len);
/* Routes STITCH_EVENT_EXTENSION_CALL / STITCH_EVENT_EXTENSION_NOTICE through Rust; free *directive with lilo_core_free. */
void lilo_ext_handle_event(uint64_t profile, const LiloCore *core, bool is_notice, uint64_t reply_raw,
                           const uint8_t *caller_stitch_id, size_t caller_len, const uint8_t *method, size_t method_len,
                           const uint8_t *args_json, size_t args_len, int32_t tab, LiloBytes *directive);
/* Resolves a pending webstorePrivate.beginInstallWithManifest3 user confirmation. */
bool lilo_ext_webstore_confirm(uint64_t profile, const uint8_t *ext_id, size_t ext_id_len, uint64_t reply_raw,
                               bool approved);
/* Opens hidden STITCH_VIEW_DEVTOOLS pages for installed extensions with `devtools_page`. */
uint32_t lilo_ext_devtools_open(uint64_t profile, int32_t inspected_tab_id);
/* Destroys all STITCH_VIEW_DEVTOOLS pages and panels for `inspected_tab_id`. */
void lilo_ext_devtools_close(uint64_t profile, int32_t inspected_tab_id);
/* Writes current DevTools extension panels/sidebars/buttons/recorder JSON into *reply; free with lilo_core_free. */
void lilo_ext_devtools_state(uint64_t profile, int32_t inspected_tab_id, LiloBytes *reply);
/* Writes current side panel info JSON for `lilo_id` and `tab_id` (<0 for global) into *reply; free with lilo_core_free. */
void lilo_ext_side_panel_info(uint64_t profile, const uint8_t *lilo_id, size_t lilo_id_len, int32_t tab_id,
                              LiloBytes *reply);
/* Applies batched extension tab placements atomically with automatic STITCH_EXTENSION_TAB_INDEX_SHIFT. */
bool lilo_ext_place_tabs(uint64_t profile, const uint8_t *placements_json, size_t length, uint64_t mute_reply_raw);
/* Publishes a host data event via stitch_profile_publish_extension_data_event (fail-closed on private). */
bool lilo_ext_publish_data_event(uint64_t profile, const uint8_t *name, size_t name_len, const uint8_t *args_json,
                                 size_t args_len, bool is_private_source);
/* Discards a committed Stitch tab via stitch-sdk. */
bool lilo_ext_view_discard(uint64_t view);
/* Sets a Stitch view's zoom factor via stitch-sdk. */
bool lilo_ext_view_set_zoom(uint64_t view, float factor);
/* Destroys a placed Stitch view as part of closing its window (windows.onRemoved on last tab). */
bool lilo_ext_view_destroy_for_window_close(uint64_t view);

#endif
