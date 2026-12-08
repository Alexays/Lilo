#![no_main]

libfuzzer_sys::fuzz_target!(|bytes: &[u8]| {
    let _ = lilo_store::import::safari::bookmarks(bytes);
    let _ = lilo_store::import::safari::tabs(bytes);
    let _ = lilo_store::import::safari::cookies(bytes);
});
