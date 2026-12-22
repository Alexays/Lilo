//! Compiles the Shortcuts actions and the Focus filter of intents.json, which src/intents.rs answers.
use std::{env, path::Path};

fn main() {
    let out = env::var_os("OUT_DIR").expect("cargo names OUT_DIR");
    // scripts/package-app-rs.sh takes the system's description of them from OUT_DIR.
    let _ = stitch_swift::intents(Path::new("intents.json"), Path::new(&out));
}
