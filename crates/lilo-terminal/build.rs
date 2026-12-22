//! Links the libghostty-vt that `make vt-build` puts in `Vendor`, or the one in `GHOSTTY_VT_DIR`.
fn main() {
    println!("cargo::rerun-if-env-changed=GHOSTTY_VT_DIR");
    let dir = std::env::var("GHOSTTY_VT_DIR").unwrap_or_else(|_| {
        let root = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
        format!("{root}/../../Vendor/GhosttyVt.xcframework/macos-arm64_x86_64")
    });
    println!("cargo::rerun-if-changed={dir}/libghostty-vt.a");
    println!("cargo::rustc-link-search=native={dir}");
    println!("cargo::rustc-link-lib=static=ghostty-vt");
}
