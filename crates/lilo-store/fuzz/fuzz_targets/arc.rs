#![no_main]

libfuzzer_sys::fuzz_target!(|bytes: &[u8]| {
    let _ = lilo_store::import::arc::sidebar(bytes, "Default", &["Default"]);
});
