use super::{Browser, Result, json};
use lilo_core::handler::tabs::format_id;
use lilo_store::tabs::{Field, Id, Tabs};
use std::path::Path;

pub fn navigate(b: &Browser<'_>) -> Result<()> {
    let url = std::env::var("LILO_TEST_PENDING")?;
    b.command("navigate", &json::parse(&format!(r#"{{"url":"{url}"}}"#))?)
}

pub fn run(dir: &Path, home: Id, first: Id, saved: Id, initial: u32, enlarged: u32) -> Result<()> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let pending = format!("http://{}/waiting", listener.local_addr()?);
    let status = std::process::Command::new(std::env::current_exe()?)
        .env("LILO_TEST_PARENT", std::process::id().to_string())
        .env("LILO_TEST_PENDING", &pending)
        .env("LILO_TEST_HOME", format_id(home))
        .env("LILO_TEST_TAB", format_id(first))
        .env("LILO_TEST_SAVED", format_id(saved))
        .env("LILO_TEST_WIDTH", enlarged.to_string())
        .env("LILO_TEST_DEFAULT", initial.to_string())
        .status()?;
    assert!(status.success(), "relaunch failed: {status}");

    let tabs = Tabs::open(dir, 0)?;
    let tab = tabs.node(home).unwrap().tab().unwrap();
    assert_eq!(
        tab.get(Field::Url),
        Some(pending.as_str()),
        "shutdown restored the previous URL"
    );
    Ok(())
}
