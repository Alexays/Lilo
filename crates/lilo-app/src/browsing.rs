//! What the user clears of the profile's browsing, and what a page's certificate allows.
use super::{
    App, Host, Id, Rc, Result, Value, ViewHandle, addons, chrome, history::host_of, host, json,
    profiles::Profile, tabs, words::say,
};
use lilo_core::{outside::outside, session};
use stitch_sdk::{DataKinds, Navigate, SiteData};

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

fn listed(sites: &[SiteData]) -> Vec<u8> {
    let mut out = br#"{"event":"websiteDataLoaded","sites":["#.to_vec();
    for (at, site) in sites.iter().enumerate() {
        out.extend_from_slice(if at == 0 {
            br#"{"name":"#
        } else {
            br#",{"name":"#
        });
        json::string(&mut out, &site.site);
        let kinds = [
            (site.cache, r#""cache""#),
            (site.cookies, r#""cookies""#),
            (site.storage, r#""storage""#),
        ];
        let kinds = kinds.iter().filter(|(size, _)| *size > 0);
        let kinds: Vec<_> = kinds.map(|(_, kind)| *kind).collect();
        out.extend_from_slice(format!(r#","kinds":[{}]}}"#, kinds.join(",")).as_bytes());
    }
    out.extend_from_slice(b"]}");
    out
}

fn ders(chain: &[impl AsRef<[u8]>]) -> Vec<&[u8]> {
    chain.iter().map(AsRef::as_ref).collect()
}

impl App {
    /// Changes the zoom of a site by `delta` percent, 0 for the usual one, and tells the windows that show it.
    pub(super) fn adjust_zoom(
        &self,
        profile: &Rc<Profile>,
        private: Option<Id>,
        site: &str,
        delta: i32,
    ) -> Result<()> {
        let factor = profile.core.adjust_zoom(private, site, delta)?;
        let event = format!(r#"{{"event":"zoomChanged","level":{factor}}}"#);
        for window in self.windows() {
            let state = window.page().view().map(ViewHandle::state).transpose()?;
            if state.is_some_and(|state| host(state.url()).as_deref() == Some(site))
                && private == window.private_space()
                && Rc::ptr_eq(&window.profile(), profile)
            {
                chrome::send(window.id, event.as_bytes());
            }
        }
        Ok(())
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
        let Some(web) = self.profile.borrow().web_handle() else {
            return self.cleared(failure.as_deref(), false);
        };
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
        self.website_data();
        let told = failure.unwrap_or("Browsing data cleared");
        self.completed("clearBrowsingData", told, failure.is_none());
    }

    /// Lists the sites with data, and how much the profile keeps.
    pub(super) fn website_data(&self) {
        let window = self.id;
        let done = move |sites: std::result::Result<Vec<SiteData>, String>| {
            addons::with_window(window, |host| {
                let storage = sites.as_ref().ok();
                let storage = storage.map(|sites| sites.iter().map(|site| site.storage).sum());
                chrome::send(window, &host.core().browsing_data_sizes(storage));
                if let Ok(sites) = sites {
                    chrome::send(window, &listed(&sites));
                }
                Ok(())
            });
        };
        let Some(web) = self.profile.borrow().web_handle() else {
            chrome::send(window, &self.core().browsing_data_sizes(None));
            return;
        };
        if web.website_data(done).is_err() {
            chrome::send(window, &self.core().browsing_data_sizes(None));
        }
    }

    pub(super) fn remove_website_data(&self, site: &str) -> Result<()> {
        let window = self.id;
        let done = move |removed: std::result::Result<(), String>| {
            addons::with_window(window, |host| {
                host.website_data();
                Ok(removed?)
            });
        };
        let Some(web) = self.profile.borrow().web_handle() else {
            return Ok(());
        };
        web.clear_data(DataKinds::ALL, Some(site), 0, done)?;
        Ok(())
    }

    pub(super) fn certificate(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let Some(view) = self.page().view() else {
            return Ok(());
        };
        let state = view.state()?;
        let Some(shown) = state.certificate() else {
            if action == "showTabSecurityInfo"
                && let Some(site) = host_of(state.url())
            {
                let window = self.id;
                view.certificate_chain(move |chain| {
                    addons::with_window(window, |host| {
                        // None is kept once the connection closed: there is nothing to show.
                        if let Ok(chain) = chain {
                            let _ = outside().show_certificate(&host.window, &ders(&chain), &site);
                        }
                        Ok(())
                    });
                })?;
            }
            return Ok(());
        };
        if action == "showTabSecurityInfo" {
            // Refused while a sheet is open, which is no error to tell.
            let _ = outside().show_certificate(&self.window, &ders(shown.chain), shown.host);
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

#[test]
fn website_data_lists_the_kinds_each_site_has() {
    let site = |site: &str, cookies, storage| SiteData {
        site: site.into(),
        cookies,
        storage,
        cache: 0,
    };
    let sites = [site("a.example", 2, 4096), site("b.example", 0, 1)];
    let event = String::from_utf8(listed(&sites)).unwrap();
    let rows = r#"[{"name":"a.example","kinds":["cookies","storage"]},{"name":"b.example","kinds":["storage"]}]"#;
    assert_eq!(
        event,
        format!(r#"{{"event":"websiteDataLoaded","sites":{rows}}}"#)
    );
}
