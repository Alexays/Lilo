/* Lilo's Rust stores, for the Swift app. Each function's contract is the doc comment of its Rust definition in
 * crates/lilo-core/src/lib.rs. In its own directory: Xcode copies every library's headers into one. */
#ifndef LILO_CORE_H
#define LILO_CORE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <sys/types.h>

typedef struct LiloSettings LiloSettings;

/* Told on the store's thread of a write that failed, with its errno (0 when it has none). */
typedef void (*LiloWriteFailed)(void *context, int error);

/* The settings kept in the directory `dir`, or NULL with *error set; *fresh tells whether it held none. */
LiloSettings *lilo_settings_open(const uint8_t *dir, size_t dir_len, LiloWriteFailed write_failed, void *context,
                                 bool *fresh, int *error);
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
/* Writes every setting as one snapshot. */
void lilo_settings_fold(const LiloSettings *settings);
/* Every setting as one JSON object of strings: its length, copied into `buffer` when at most `capacity`. */
size_t lilo_settings_all(const LiloSettings *settings, uint8_t *buffer, size_t capacity);

#endif
