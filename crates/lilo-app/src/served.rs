//! Pages of the app's own in a tab: a terminal, a repository's changes. A profile that keeps nothing serves them from
//! memory, apart from every web page.
use super::{
    EngineHandle, Id, OwnedProfile, ProfileConfig, ProfileHandle, Result, Value, WindowApp,
    changes, json, page, terminal::session::Session,
};
use lilo_core::handler::tabs::{format_id, parse_id};
use std::{
    cell::RefCell,
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};
use stitch_sdk::{AppRequest, AppResponse, ViewConfig, ViewState};

/// A terminal's page always has a request waiting, on one of the eight threads a profile answers with.
const VIEWS: usize = 6;

#[derive(Clone)]
pub enum Served {
    Terminal(Arc<Session>),
    Changes(Arc<changes::Changes>),
}

/// A page's hold on what it shows.
struct Viewer {
    served: Served,
    _place: Arc<()>,
}

impl Drop for Viewer {
    fn drop(&mut self) {
        if let Served::Terminal(session) = &self.served {
            session.leave();
        }
    }
}

struct Site {
    profile: OwnedProfile,
    origin: String,
    places: Arc<()>,
}

type Table = Arc<Mutex<HashMap<Id, Served>>>;

#[derive(Default)]
pub struct Pages {
    table: Table,
    sites: RefCell<Vec<Site>>,
}

pub fn response(kind: &str, body: impl Into<Vec<u8>>) -> AppResponse {
    let policy = "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:";
    AppResponse {
        status: 200,
        content_type: kind.to_owned(),
        headers: vec![("Content-Security-Policy".into(), policy.into())],
        body: body.into(),
    }
}

/// An answer without a body: 204 for nothing to say, 404 for nothing there.
pub fn empty(status: u16) -> AppResponse {
    let mut answer = response("text/plain", "");
    answer.status = status;
    answer
}

fn answer(table: &Table, request: &AppRequest) -> AppResponse {
    let (path, query) = request.path.split_once('?').unwrap_or((&request.path, ""));
    let script = "text/javascript; charset=utf-8";
    let style = "text/css; charset=utf-8";
    match path {
        "/terminal.js" => return response(script, include_str!("terminal/page.js")),
        "/terminal.css" => return response(style, include_str!("terminal/page.css")),
        "/changes.js" => return response(script, include_str!("changes/page.js")),
        "/changes.css" => return response(style, include_str!("changes/page.css")),
        _ => {}
    }
    let mut parts = path.trim_start_matches('/').splitn(2, '/');
    let id = parts.next().and_then(parse_id);
    let route = parts.next().unwrap_or_default();
    let table = table.lock().unwrap_or_else(PoisonError::into_inner);
    let served = id.and_then(|id| table.get(&id).cloned());
    drop(table);
    let ask = json::parse(&request.body).unwrap_or(Value::Null);
    match served {
        Some(Served::Terminal(session)) => super::terminal::answer(&session, route, &ask),
        Some(Served::Changes(changes)) => changes.answer(route, query, &ask),
        None => empty(404),
    }
}

impl Pages {
    /// The page of `served`, to go in the tab `id`.
    pub fn open(
        &self,
        engine: &EngineHandle,
        id: Id,
        served: Served,
        state: ViewState,
    ) -> Result<page::Hosted> {
        let mut sites = self.sites.borrow_mut();
        let free = |site: &Site| Arc::strong_count(&site.places) <= VIEWS;
        let at = if let Some(at) = sites.iter().position(free) {
            at
        } else {
            sites.push(self.site(engine)?);
            sites.len() - 1
        };
        let site = &sites[at];
        let url = format!("{}/{}", site.origin, format_id(id));
        let mut table = self.table.lock().unwrap_or_else(PoisonError::into_inner);
        table.insert(id, served.clone());
        drop(table);
        let viewer = Viewer {
            served,
            _place: Arc::clone(&site.places),
        };
        let config = ViewConfig::new(site.profile.handle(), &url, state);
        Ok(page::Hosted::own(&config, viewer)?)
    }

    fn site(&self, engine: &EngineHandle) -> Result<Site> {
        let languages = WindowApp::languages();
        let tags: Vec<&str> = languages.iter().map(String::as_str).collect();
        let mut config = ProfileConfig {
            languages: &tags,
            ..ProfileConfig::default()
        };
        config.options.remote = true;
        config.options.incognito = true;
        let profile = ProfileHandle::create_with(engine, &config, |_| {})?;
        let table = Arc::clone(&self.table);
        let origin = profile.serve_app(move |request| answer(&table, &request))?;
        Ok(Site {
            profile,
            origin,
            places: Arc::new(()),
        })
    }

    pub fn forget(&self, id: Id) {
        let mut table = self.table.lock().unwrap_or_else(PoisonError::into_inner);
        table.remove(&id);
    }

    /// Ends the profiles, their pages being gone.
    pub fn clear(&self) {
        let table = std::mem::take(&mut *self.table.lock().unwrap_or_else(PoisonError::into_inner));
        for served in table.into_values() {
            if let Served::Terminal(session) = served {
                session.leave();
            }
        }
        self.sites.take();
    }
}
