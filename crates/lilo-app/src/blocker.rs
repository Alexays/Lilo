//! The sites the content blocker leaves alone.
use super::{Host, Result, Value, chrome, json, page, parse_id};
use lilo_core::session;
use lilo_store::settings::Settings;
use stitch_sdk::Navigate;

const ALLOWED: &str = "contentBlockerAllowlist";

/// Adds a site to the list, or takes it off; the list as JSON.
fn toggle(settings: &Settings, host: &str) -> String {
    let mut sites = settings.get(ALLOWED, |stored| {
        let stored = json::parse(stored.unwrap_or("[]")).map(Value::into_owned);
        match stored {
            Ok(Value::Array(sites)) => sites,
            _ => Vec::new(),
        }
    });
    let count = sites.len();
    sites.retain(|site| site.as_str() != Some(host));
    if sites.len() == count {
        sites.push(Value::String(host.to_owned().into()));
    }
    let list = Value::Array(sites).to_string();
    settings.set(ALLOWED, Some(&list));
    list
}

impl Host {
    /// Runs a command about the content blocker; false for another.
    pub(super) fn blocker_action(&self, action: &str, payload: &Value<'_>) -> Result<bool> {
        if action != "toggleBlockerAllowlist" {
            return Ok(false);
        }
        let text = |key| payload.get(key).and_then(Value::as_str);
        let Some(host) = text("host").filter(|host| !host.is_empty()) else {
            return Ok(true);
        };
        let settings = &self.core().settings;
        let list = toggle(settings, host);
        // The sessions block by site as the setting says.
        session::changed(settings, ALLOWED);
        let event = format!(r#"{{"event":"blockerAllowlistChanged","allowlist":{list}}}"#);
        chrome::broadcast(event.as_bytes());
        chrome::broadcast(&self.core().handle(br#"{"action":"getSettings"}"#));
        let tab = text("reloadTabId").and_then(parse_id);
        if let Some(view) = tab.and_then(page::view) {
            view.navigate(Navigate::Reload)?;
        }
        Ok(true)
    }
}

#[test]
fn toggle_blocker_allowlist_adds_a_site_then_removes_it() {
    let dir = std::env::temp_dir().join(format!("lilo-blocker-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let settings = Settings::open(&dir, "settings").unwrap().0;
    assert_eq!(toggle(&settings, "a.example"), r#"["a.example"]"#);
    assert_eq!(
        toggle(&settings, "b.example"),
        r#"["a.example","b.example"]"#
    );
    assert_eq!(toggle(&settings, "a.example"), r#"["b.example"]"#);
    lilo_store::drain();
    std::fs::remove_dir_all(dir).unwrap();
}
