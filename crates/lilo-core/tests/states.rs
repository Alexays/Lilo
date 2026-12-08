//! The pages' saved states through the C interface, as the Swift app calls it.
#![allow(unsafe_code, reason = "calls the C interface")]

use lilo_core::{
    LiloBytes, lilo_core_close, lilo_core_free, lilo_core_handle, lilo_core_load_states,
    lilo_core_open, lilo_core_put_states,
};

const extern "C" fn ignore(_: *mut std::ffi::c_void, _: *const u8, _: usize) {}

fn pack(pairs: &[(&str, &[u8])]) -> Vec<u8> {
    let mut packed = Vec::new();
    for (tab, blob) in pairs {
        packed.extend_from_slice(&u32::try_from(tab.len()).unwrap().to_le_bytes());
        packed.extend_from_slice(&u32::try_from(blob.len()).unwrap().to_le_bytes());
        packed.extend_from_slice(tab.as_bytes());
        packed.extend_from_slice(blob);
    }
    packed
}

fn load(dir: &[u8], space: &str) -> Vec<u8> {
    let mut reply = LiloBytes {
        start: std::ptr::null_mut(),
        length: 0,
    };
    // SAFETY: the path and space are readable and the reply writable.
    let error = unsafe {
        lilo_core_load_states(
            dir.as_ptr(),
            dir.len(),
            space.as_ptr(),
            space.len(),
            &raw mut reply,
        )
    };
    assert_eq!(error, 0);
    // SAFETY: a reply of lilo_core_load_states, freed once copied.
    let bytes = unsafe { std::slice::from_raw_parts(reply.start, reply.length) }.to_vec();
    // SAFETY: as above.
    unsafe { lilo_core_free(reply) };
    bytes
}

#[test]
fn states_put_through_a_core_load_from_its_directory_alone() {
    let dir = std::env::temp_dir().join(format!("lilo-core-states-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.as_os_str().as_encoded_bytes();
    let mut error = 0;
    // SAFETY: the path is readable, the callback ignores its context, the error is writable.
    let core = unsafe {
        lilo_core_open(
            path.as_ptr(),
            path.len(),
            ignore,
            std::ptr::null_mut(),
            &raw mut error,
        )
    };
    assert!(!core.is_null(), "open failed: errno {error}");
    let space = "00000000-0000-4000-8000-000000000001";
    let states = pack(&[("tab-a", b"state a"), ("tab-b", &[0, 1, 2, 255])]);
    // SAFETY: open, and the space and states readable.
    let put = |packed: &[u8], import: bool| unsafe {
        lilo_core_put_states(
            core,
            space.as_ptr(),
            space.len(),
            packed.as_ptr(),
            packed.len(),
            import,
        )
    };
    assert_eq!(put(&states, false), 0);
    let loaded = load(path, space);
    assert_eq!(loaded.len(), states.len());
    assert!(loaded.windows(7).any(|window| window == b"state a"));
    assert_eq!(
        put(&pack(&[("tab-b", b"older")]), true),
        0,
        "a space written takes no import"
    );
    assert_eq!(load(path, space).len(), states.len());

    let retain = br#"{"action":"states.retain","payload":{"spaces":[]}}"#;
    let mut reply = LiloBytes {
        start: std::ptr::null_mut(),
        length: 0,
    };
    // SAFETY: open, the message readable and the reply writable.
    unsafe { lilo_core_handle(core, retain.as_ptr(), retain.len(), &raw mut reply) };
    assert_eq!(reply.length, 0, "no reply, no error");
    // SAFETY: a reply of lilo_core_handle.
    unsafe { lilo_core_free(reply) };
    assert!(load(path, space).is_empty());
    // SAFETY: open, and no call follows.
    unsafe { lilo_core_close(core) };
    std::fs::remove_dir_all(dir).unwrap();
}
