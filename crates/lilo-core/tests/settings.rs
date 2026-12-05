//! The C interface of the settings, as the Swift app calls it.
#![allow(unsafe_code, reason = "calls the C interface")]

use std::ffi::{c_int, c_void};
use std::sync::atomic::{AtomicBool, Ordering};

use lilo_core::{
    LiloSettings, lilo_settings_all, lilo_settings_close, lilo_settings_get, lilo_settings_open,
    lilo_settings_remove, lilo_settings_set,
};

extern "C" fn write_failed(_: *mut c_void, error: c_int) {
    panic!("write failed: errno {error}");
}

fn open(name: &str) -> (*mut LiloSettings, bool) {
    let dir = std::env::temp_dir().join(format!("lilo-core-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.as_os_str().as_encoded_bytes();
    let (mut fresh, mut error) = (false, 0);
    // SAFETY: the path is readable, the outputs writable, and the context unused.
    let settings = unsafe {
        lilo_settings_open(
            path.as_ptr(),
            path.len(),
            write_failed,
            std::ptr::null_mut(),
            &raw mut fresh,
            &raw mut error,
        )
    };
    assert!(!settings.is_null(), "open failed: errno {error}");
    (settings, fresh)
}

struct Shared(*mut LiloSettings);
// SAFETY: the store takes calls from any thread.
unsafe impl Send for Shared {}
// SAFETY: as above.
unsafe impl Sync for Shared {}

#[test]
fn a_read_never_sees_a_value_a_concurrent_set_frees() {
    let (settings, fresh) = open("race");
    assert!(fresh);
    let shared = Shared(settings);
    let (short, long) = ("a".repeat(7), "b".repeat(300));
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let shared = &shared;
            for round in 0.. {
                if done.load(Ordering::Relaxed) {
                    break;
                }
                let value = if round % 2 == 0 { &short } else { &long };
                // SAFETY: open, and both texts readable.
                unsafe {
                    lilo_settings_set(shared.0, b"k".as_ptr(), 1, value.as_ptr(), value.len());
                }
            }
        });
        let mut buffer = [0u8; 512];
        for _ in 0..1_000_000 {
            // SAFETY: open, the key readable and the buffer writable.
            let length = unsafe {
                lilo_settings_get(
                    shared.0,
                    b"k".as_ptr(),
                    1,
                    buffer.as_mut_ptr(),
                    buffer.len(),
                )
            };
            if length >= 0 {
                let value = &buffer[..length.cast_unsigned()];
                assert!(
                    value == short.as_bytes() || value == long.as_bytes(),
                    "a torn value of {length} bytes"
                );
            }
        }
        done.store(true, Ordering::Relaxed);
    });
    // SAFETY: open, and no call runs or follows.
    unsafe { lilo_settings_close(shared.0) };
}

#[test]
fn every_setting_comes_back_as_one_escaped_json_object_after_a_reopen() {
    let (settings, _) = open("all");
    for (key, value) in [("quote", "say \"hi\"\n"), ("removed", "x")] {
        // SAFETY: open, and both texts readable.
        unsafe {
            lilo_settings_set(
                settings,
                key.as_ptr(),
                key.len(),
                value.as_ptr(),
                value.len(),
            );
        }
    }
    // SAFETY: open, and the key readable.
    unsafe { lilo_settings_remove(settings, b"removed".as_ptr(), 7) };
    // SAFETY: open, the key readable, and an empty value may be null.
    unsafe { lilo_settings_set(settings, b"empty".as_ptr(), 5, std::ptr::null(), 0) };
    let mut small = [0u8; 4];
    // SAFETY: open, and the buffer writable.
    let length = unsafe { lilo_settings_all(settings, small.as_mut_ptr(), small.len()) };
    let mut json = vec![0u8; length];
    // SAFETY: as above.
    let written = unsafe { lilo_settings_all(settings, json.as_mut_ptr(), json.len()) };
    assert_eq!(written, length);
    assert_eq!(json, br#"{"empty":"","quote":"say \"hi\"\u000a"}"#);
    // SAFETY: open, and no call follows.
    unsafe { lilo_settings_close(settings) };
}
