//! What extensions know of the past: the pages closed and visited, and what they may clear of it.
use super::{Answer, Caller, Id, NULL, Value, answer_reply, failed, number, object, string};
use lilo_core::page::opens;
use lilo_store::{
    import::host,
    tabs::{Field, Section},
};
use std::sync::{Arc, Mutex, PoisonError};
use stitch_sdk::{DataKinds, ProfileHandle, SiteData, json};

/// Chrome's most closed tabs, and most visited pages.
const CLOSED: usize = 25;
const TOP: &[u8] = br#"{"action":"topVisited","payload":{"limit":20}}"#;

/// What `browsingData` clears, whether of chosen origins too, and what the engine calls it.
const DATA: [(&str, bool, Option<DataKinds>); 14] = [
    ("appcache", true, None),
    ("cache", true, Some(DataKinds::CACHE)),
    ("cacheStorage", true, Some(DataKinds::STORAGE)),
    ("cookies", true, Some(DataKinds::COOKIES)),
    ("downloads", false, None),
    ("fileSystems", true, Some(DataKinds::STORAGE)),
    ("formData", false, None),
    ("history", false, None),
    ("indexedDB", true, Some(DataKinds::STORAGE)),
    ("localStorage", true, Some(DataKinds::STORAGE)),
    ("passwords", false, None),
    ("pluginData", true, None),
    ("serviceWorkers", true, Some(DataKinds::STORAGE)),
    ("webSQL", true, None),
];

/// A page closed that can come back.
pub(super) struct Closed {
    pub entry: u64,
    space: Id,
    at: i64,
    url: String,
    title: String,
}

impl Closed {
    /// Chrome's `Session`.
    fn session(&self, index: usize) -> Value<'static> {
        let title = if self.title.is_empty() {
            &self.url
        } else {
            &self.title
        };
        let mut tab = vec![
            ("sessionId", string(&self.entry.to_string())),
            ("url", string(&self.url)),
            ("title", string(title)),
            (
                "index",
                Value::Int(i32::try_from(index).unwrap_or(i32::MAX)),
            ),
            ("windowId", Value::Int(-1)),
        ];
        let flags = ["pinned", "active", "highlighted", "selected", "incognito"];
        tab.extend(flags.map(|flag| (flag, Value::Bool(false))));
        #[expect(clippy::cast_precision_loss, reason = "a JavaScript number")]
        let at = (self.at / 1000) as f64;
        object(vec![
            ("lastModified", Value::Number(at)),
            ("tab", object(tab)),
        ])
    }
}

/// Answers the call once the last clear it waits for ends.
struct Clearing {
    reply: u64,
    failure: Mutex<Option<String>>,
}

impl Clearing {
    fn fail(&self, error: String) {
        let mut failure = self.failure.lock().unwrap_or_else(PoisonError::into_inner);
        failure.get_or_insert(error);
    }

    fn clear(
        self: &Arc<Self>,
        session: ProfileHandle,
        kinds: DataKinds,
        site: Option<&str>,
        since: i64,
    ) {
        let held = Arc::clone(self);
        let done = move |cleared: Result<(), String>| {
            if let Err(error) = cleared {
                held.fail(error);
            }
        };
        if let Err(error) = session.clear_data(kinds, site, since, done) {
            self.fail(error.to_string());
        }
    }
}

impl Drop for Clearing {
    fn drop(&mut self) {
        let failure = self
            .failure
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        let failure = failure.take();
        answer_reply(
            self.reply,
            failure.is_none(),
            failure.as_deref().unwrap_or(NULL),
        );
    }
}

fn all_data(value: impl Fn(&str) -> bool) -> Value<'static> {
    object(
        DATA.iter()
            .map(|(name, ..)| (*name, Value::Bool(value(name))))
            .collect(),
    )
}

/// The hosts of the origins `options` names under `key`.
fn hosts(options: &Value<'_>, key: &str) -> Result<Option<Vec<String>>, String> {
    let Some(origins) = options.get(key).and_then(Value::as_array) else {
        return Ok(None);
    };
    let origins = origins.iter().map(|origin| {
        let origin = origin.as_str().unwrap_or_default();
        host(origin).ok_or_else(|| format!("'{origin}' is not a valid origin."))
    });
    origins.collect::<Result<_, _>>().map(Some)
}

impl Caller<'_> {
    /// The pages closed in the regular spaces, the last first. None in a private session.
    pub(super) fn closed(&self) -> Vec<Closed> {
        if self.private.is_some() {
            return Vec::new();
        }
        self.profile.core.with_tabs(|tabs| {
            let closed = tabs.recently_closed().rev().filter_map(|closed| {
                let [placed] = closed.tabs.as_slice() else {
                    return None;
                };
                let space = tabs.space(placed.space)?;
                let text = |field| placed.tab.get(field).unwrap_or_default().to_owned();
                let returns = !space.props.private
                    && closed.window.is_none()
                    && placed.section == Section::Unpinned
                    && tabs.node(placed.id).is_none()
                    && opens(&text(Field::Url));
                returns.then(|| Closed {
                    entry: closed.id,
                    space: placed.space,
                    at: closed.at,
                    url: text(Field::Url),
                    title: text(Field::Title),
                })
            });
            closed.collect()
        })
    }

    pub(super) fn sessions(&self, method: &str, args: &[Value<'_>]) -> Answer {
        let closed = self.closed();
        match method {
            // No other device shares its tabs with Lilo.
            "sessions.getDevices" => Ok(Some("[]".into())),
            "sessions.getRecentlyClosed" => {
                let most = args
                    .first()
                    .and_then(|filter| number(filter.get("maxResults")));
                let most = most.map_or(CLOSED, |most| usize::try_from(most).unwrap_or(0));
                let closed = closed.iter().take(most.min(CLOSED)).enumerate();
                let closed = closed.map(|(at, page)| page.session(at)).collect();
                Ok(Some(Value::Array(closed).to_string()))
            }
            "sessions.restore" => {
                let wanted = args.first().and_then(Value::as_str);
                let wanted = |page: &Closed| wanted.is_none_or(|id| page.entry.to_string() == id);
                let at = closed.iter().position(wanted);
                let at = at.ok_or("There are no recently closed sessions.")?;
                let window = self.app.window_on(closed[at].space).map_err(failed)?;
                let window = window.ok_or("No window is open")?;
                window.reopen(Some(closed[at].entry)).map_err(failed)?;
                Ok(Some(closed[at].session(at).to_string()))
            }
            _ => Err(format!("{method} is not available")),
        }
    }

    pub(super) fn top_sites(&self) -> Answer {
        let found = self.profile.core.handle(TOP);
        let found = json::parse(&found).map_err(failed)?;
        let sites = found.as_array().unwrap_or_default().iter().map(|page| {
            let text = |key| string(page.get(key).and_then(Value::as_str).unwrap_or_default());
            object(vec![("url", text("url")), ("title", text("title"))])
        });
        Ok(Some(Value::Array(sites.collect()).to_string()))
    }

    pub(super) fn browsing_data(&self, method: &str, args: &[Value<'_>], reply: u64) -> Answer {
        let options = args.first().unwrap_or(&Value::Null);
        let asked = method.strip_prefix("browsingData.remove");
        let Some(asked) = asked else {
            let origins = [
                ("unprotectedWeb", true),
                ("protectedWeb", false),
                ("extension", false),
            ];
            let origins = object(origins.map(|(key, on)| (key, Value::Bool(on))).into());
            let options = vec![("originTypes", origins), ("since", Value::Int(0))];
            return Ok(Some(
                object(vec![
                    ("options", object(options)),
                    (
                        "dataToRemove",
                        all_data(|name| matches!(name, "cache" | "cookies" | "history")),
                    ),
                    ("dataRemovalPermitted", all_data(|_| true)),
                ])
                .to_string(),
            ));
        };
        let has = |name: &str| {
            let chosen = args.get(1).and_then(|data| data.get(name));
            name.eq_ignore_ascii_case(asked)
                || asked.is_empty() && chosen == Some(&Value::Bool(true))
        };
        let (only, but) = (
            hosts(options, "origins")?,
            hosts(options, "excludeOrigins")?,
        );
        if only.is_some() && but.is_some() {
            return Err("Don't set both 'origins' and 'excludeOrigins' at the same time.".into());
        }
        let chosen: Vec<_> = DATA.iter().filter(|(name, ..)| has(name)).collect();
        if (only.is_some() || but.is_some()) && chosen.iter().any(|(_, by_origin, _)| !by_origin) {
            return Err("At least one data type doesn't support filtering by origin.".into());
        }
        let since = options
            .get("since")
            .and_then(Value::as_f64)
            .unwrap_or_default()
            .max(0.);
        #[expect(clippy::cast_possible_truncation, reason = "a date in milliseconds")]
        let since = since as i64;
        let core = &self.profile.core;
        if self.private.is_none() && has("history") {
            core.clear_history(since).map_err(failed)?;
        }
        if has("downloads") {
            #[expect(clippy::cast_precision_loss, reason = "a date in seconds")]
            let since = since as f64 / 1000.;
            for row in core.downloads(self.private) {
                if row.started >= since && !matches!(&*row.state, "inProgress" | "paused") {
                    #[expect(clippy::cast_precision_loss, reason = "a JavaScript number")]
                    self.command("eraseDownload", Value::Number(row.id as f64));
                }
            }
        }
        // Chrome clears the web's data unless the call names only other origins.
        let web = options
            .get("originTypes")
            .and_then(|types| types.get("unprotectedWeb"));
        let kinds = chosen.iter().filter_map(|(.., kind)| *kind);
        let kinds = kinds.reduce(|all, kind| all | kind);
        let web = options.get("originTypes").is_none() || web == Some(&Value::Bool(true));
        let Some(kinds) = kinds.filter(|_| web) else {
            return Ok(Some(NULL.into()));
        };
        let session = self
            .app
            .profiles
            .session(self.profile, self.private)
            .map_err(failed)?;
        let clearing = Arc::new(Clearing {
            reply,
            failure: Mutex::default(),
        });
        match (only, but) {
            (Some(sites), _) => {
                for site in &sites {
                    clearing.clear(session, kinds, Some(site), since);
                }
            }
            (None, None) => clearing.clear(session, kinds, None, since),
            (None, Some(kept)) => {
                let listed = move |sites: Result<Vec<SiteData>, String>| match sites {
                    Ok(sites) => {
                        for SiteData { site, .. } in &sites {
                            let within = |host: &String| {
                                let rest = host.strip_suffix(site.as_str());
                                rest.is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
                            };
                            if !kept.iter().any(within) {
                                clearing.clear(session, kinds, Some(site), since);
                            }
                        }
                    }
                    Err(error) => clearing.fail(error),
                };
                session.website_data(listed).map_err(failed)?;
            }
        }
        Ok(None)
    }
}
