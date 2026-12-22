//! The MCP server agents start: it reaches the Lilo of its data folder.
use lilo_app::Package;
use std::{env, io, os::fd::AsFd as _, path::PathBuf};

fn main() {
    let named = |name| env::var_os(name).filter(|value| !value.is_empty());
    let folder = named("LILO_APP_SUPPORT_DIR")
        .or_else(|| named("LILO_PROFILE"))
        .map(PathBuf::from);
    let folder = folder.or_else(|| Some(env::home_dir()?.join(Package::open().ok()?.data)));
    let conversation = named("LILO_CONVERSATION").and_then(|token| token.into_string().ok());
    let end = io::stdin().as_fd().try_clone_to_owned();
    lilo_core::agents::bridge::run(
        &folder.unwrap_or_default(),
        conversation,
        end.ok().map(Into::into),
        io::stdin(),
        io::stdout(),
    );
}
