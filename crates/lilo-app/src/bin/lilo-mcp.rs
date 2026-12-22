//! The MCP server agents start: it reaches the Lilo of its data folder.
use lilo_app::Package;
use std::{env, io, path::PathBuf};

fn main() {
    let named = |name| env::var_os(name).filter(|value| !value.is_empty());
    let folder = named("LILO_APP_SUPPORT_DIR")
        .or_else(|| named("LILO_PROFILE"))
        .map(PathBuf::from);
    let folder = folder.or_else(|| Some(env::home_dir()?.join(Package::open().ok()?.data)));
    let conversation = named("LILO_CONVERSATION").and_then(|token| token.into_string().ok());
    lilo_core::agents::bridge::run(
        &folder.unwrap_or_default(),
        conversation,
        io::stdin(),
        io::stdout(),
    );
}
