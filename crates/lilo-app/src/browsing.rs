//! What the user clears of the profile's browsing, and what a page's certificate allows.
use super::{Host, Result, Value, addons, chrome, tabs, words::say};
use lilo_core::session;
use stitch_sdk::{DataKinds, Navigate};

/// How far back a range reaches, in milliseconds; none for all time.
fn reach(range: Option<&str>) -> Option<i64> {
    match range {
        Some("hour") => Some(3_600_000),
        Some("day") => Some(86_400_000),
        Some("week") => Some(604_800_000),
        _ => None,
    }
}

/// What the engine forgets for the kinds chosen; the history is not its own.
fn engine_kinds(has: impl Fn(&str) -> bool) -> Option<DataKinds> {
    if has("siteData") {
        return Some(DataKinds::ALL);
    }
    let cookies = has("cookies").then_some(DataKinds::COOKIES);
    let cache = has("cache").then_some(DataKinds::CACHE);
    match (cookies, cache) {
        (Some(cookies), Some(cache)) => Some(cookies | cache),
        (cookies, cache) => cookies.or(cache),
    }
}

impl Host {
    /// Answers each request once, with the first failure: its dialog waits for that.
    pub(super) fn clear_browsing_data(&self, payload: &Value<'_>) {
        let kinds = payload.get("kinds").and_then(Value::as_array);
        let kinds = kinds.unwrap_or_default();
        let has = |kind: &str| kinds.iter().any(|known| known.as_str() == Some(kind));
        let reach = reach(payload.get("range").and_then(Value::as_str));
        let since = reach.map_or(0, |reach| tabs::now() - reach);
        let mut failure = None;
        if has("history")
            && let Err(error) = self.core().clear_history(since)
        {
            let told = say("Could not clear browsing history: %@");
            failure = Some(told.replace("%@", &error.to_string()));
        }
        // Permissions carry no date, so only clearing all time drops them.
        let permissions = has("siteData") && reach.is_none();
        let Some(kinds) = engine_kinds(has) else {
            return self.cleared(failure.as_deref(), false);
        };
        let window = self.id;
        let earlier = failure.clone();
        let failed = |error: &str| say("Could not clear browsing data: %@").replace("%@", error);
        let done = move |result: std::result::Result<(), String>| {
            addons::with_window(window, |host| {
                let forget = permissions && result.is_ok();
                let failure = earlier.or_else(|| result.err().map(|error| failed(&error)));
                host.cleared(failure.as_deref(), forget);
                Ok(())
            });
        };
        let web = self.profile.borrow().web.handle();
        if let Err(error) = web.clear_data(kinds, None, since, done) {
            let failure = failure.unwrap_or_else(|| failed(&error.to_string()));
            self.cleared(Some(&failure), false);
        }
    }

    fn cleared(&self, failure: Option<&str>, permissions: bool) {
        if permissions {
            self.core().clear_permissions();
            self.permissions("getSitePermissions", &Value::Null);
        }
        chrome::send(self.id, &self.core().browsing_data_sizes());
        let told = failure.unwrap_or("Browsing data cleared");
        self.completed("clearBrowsingData", told, failure.is_none());
    }

    pub(super) fn certificate(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let Some(view) = self.page().view() else {
            return Ok(());
        };
        let state = view.state()?;
        let Some(shown) = state.certificate() else {
            return Ok(());
        };
        if action == "showTabSecurityInfo" {
            // Refused while a sheet is open, which is no error to tell.
            let _ = self.window.show_certificate(shown.chain, shown.host);
            return Ok(());
        }
        let host = payload.get("host").and_then(Value::as_str);
        if shown.error != 0 && !shown.hsts && host == Some(shown.host) {
            let profile = self.session(self.private_space())?.raw();
            session::allow_certificate(profile, shown.host, shown.error, shown.leaf_sha256)?;
            view.navigate(Navigate::Reload)?;
        }
        Ok(())
    }
}

#[test]
fn clear_browsing_data_asks_the_engine_for_the_kinds_chosen() {
    let kinds = |chosen: &[&str]| engine_kinds(|kind| chosen.contains(&kind));
    assert_eq!(kinds(&[]), None);
    assert_eq!(kinds(&["history"]), None);
    assert_eq!(kinds(&["history", "cache"]), Some(DataKinds::CACHE));
    let both = DataKinds::COOKIES | DataKinds::CACHE;
    assert_eq!(kinds(&["cookies", "cache"]), Some(both));
    assert_eq!(kinds(&["cookies", "siteData"]), Some(DataKinds::ALL));
    assert_eq!(reach(Some("day")), Some(86_400_000));
    assert_eq!(reach(Some("all")), None);
}
