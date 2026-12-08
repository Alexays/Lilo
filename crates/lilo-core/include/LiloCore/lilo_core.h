/* Lilo's Rust stores, for the Swift app. Each function's contract is the doc comment of its Rust definition in
 * crates/lilo-core/src/lib.rs. In its own directory: Xcode copies every library's headers into one. */
#ifndef LILO_CORE_H
#define LILO_CORE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <sys/types.h>

typedef struct LiloSettings LiloSettings;

/* The settings kept in the directory `dir`, or NULL with *error set; *fresh tells whether it held none. */
LiloSettings *lilo_settings_open(const uint8_t *dir, size_t dir_len, bool *fresh, int *error);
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
 * or the errno. With `import`, fills a space never written with an older store's, synced. */
int lilo_core_put_states(const LiloCore *core, const uint8_t *space, size_t space_len, const uint8_t *packed,
                         size_t packed_len, bool import);
/* Frees a reply of lilo_core_handle, lilo_app_handle, lilo_import or lilo_core_load_states. */
void lilo_core_free(LiloBytes bytes);

typedef struct LiloApp LiloApp;

/* The app's windows and spaces index kept in the directory `dir`, or NULL with *error set. */
LiloApp *lilo_app_open(const uint8_t *dir, size_t dir_len, int *error);
/* Waits for its log, then frees `app`. */
void lilo_app_close(LiloApp *app);
/* Runs the {"action","payload"} JSON message, from any thread, and sets *reply as lilo_core_handle does. */
void lilo_app_handle(const LiloApp *app, const uint8_t *message, size_t length, LiloBytes *reply);

/* Runs a reader of another browser's files, the {"action","payload"} JSON message, from any thread, and sets *reply as
 * lilo_core_handle does. Needs no open store. */
void lilo_import(const uint8_t *message, size_t length, LiloBytes *reply);

#endif
