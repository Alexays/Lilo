//! Pages of the app's own in a tab: a terminal, a repository's changes. Each is served from memory by a profile of its
//! own that keeps nothing, apart from every web page.
use super::{
    EngineHandle, ProfileConfig, ProfileHandle, Result, Value, WindowApp, changes, json, page,
    terminal::session::Session,
};
use std::{sync::Arc, thread};
use stitch_sdk::{AppReply, AppRequest, AppResponse, ViewConfig, ViewState};

#[derive(Clone)]
pub enum Served {
    Terminal(Arc<Session>),
    Changes(Arc<changes::Changes>),
}

/// A page's hold on what it shows.
struct Viewer(Served);

impl Drop for Viewer {
    fn drop(&mut self) {
        if let Served::Terminal(session) = &self.0 {
            session.leave();
        }
    }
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

/// Answers a page, on the one thread that hears it: what takes time answers later, from another.
fn answer(served: &Served, request: &AppRequest, reply: AppReply) {
    let (path, query) = request.path.split_once('?').unwrap_or((&request.path, ""));
    let script = "text/javascript; charset=utf-8";
    let style = "text/css; charset=utf-8";
    let file = match path {
        "/terminal.js" => Some((script, include_str!("terminal/page.js"))),
        "/terminal.css" => Some((style, include_str!("terminal/page.css"))),
        "/changes.js" => Some((script, include_str!("changes/page.js"))),
        "/changes.css" => Some((style, include_str!("changes/page.css"))),
        _ => None,
    };
    if let Some((kind, text)) = file {
        return reply.answer(response(kind, text));
    }
    let route = path.trim_start_matches('/');
    let ask = json::parse(&request.body).unwrap_or(Value::Null);
    match served {
        Served::Terminal(session) if route == "frame" => session.frame(&ask, |frame| {
            let frame = frame.map(|frame| response("application/json", frame));
            reply.answer(frame.unwrap_or_else(|| empty(204)));
        }),
        Served::Terminal(session) => {
            reply.answer(super::terminal::answer(session, route, &ask));
        }
        // Git takes its time.
        Served::Changes(changes) => {
            let (route, query, ask) = (route.to_owned(), query.to_owned(), ask.into_owned());
            let changes = Arc::clone(changes);
            thread::spawn(move || reply.answer(changes.answer(&route, &query, &ask)));
        }
    }
}

/// The page of `served`, alone in its profile: an engine serves an app's origin to one page.
pub fn open(engine: &EngineHandle, served: Served, state: ViewState) -> Result<page::Hosted> {
    let languages = WindowApp::languages();
    let tags: Vec<&str> = languages.iter().map(String::as_str).collect();
    // An incognito profile serves no app. Without a folder this one keeps nothing either.
    let mut config = ProfileConfig {
        languages: &tags,
        ..ProfileConfig::default()
    };
    config.options.remote = true;
    let profile = ProfileHandle::create_with(engine, &config, |_| {})?;
    let shown = served.clone();
    let origin =
        profile.serve_app_deferred(move |request, reply| answer(&shown, &request, reply))?;
    let url = format!("{origin}/");
    let config = ViewConfig::new(profile.handle(), &url, state);
    let viewer = Viewer(served);
    let dropped = move |files: Vec<std::path::PathBuf>| {
        if let Served::Terminal(session) = &viewer.0 {
            session.insert(&super::terminal::typed(&files));
        }
    };
    Ok(page::Hosted::own(&config, profile, dropped)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{changes::git, terminal::session::Launch, words};
    use lilo_store::settings::Settings;
    use std::time::{Duration, Instant};
    use stitch_sdk::{DispatchMode, EngineConfig, PageStateExt as _, window::Shell};

    #[test]
    #[ignore = "needs Stitch's helpers in LILO_HELPERS; tells what a profile costs"]
    #[expect(clippy::print_stdout, reason = "the cost is for who runs it")]
    fn each_page_loads_and_asks_for_what_it_shows() {
        let helpers = std::path::PathBuf::from(std::env::var_os("LILO_HELPERS").unwrap());
        let [web, media, rtc, gpu] =
            ["helper", "media", "rtc", "gpu"].map(|name| helpers.join(format!("stitch-{name}")));
        let config = EngineConfig::new(&web, &media, &rtc, &gpu).dispatch(DispatchMode::Inline);
        let engine = EngineHandle::create(&config).unwrap();
        words::speak(Some("en"));
        let root = git::tests::repository("served");
        let dir = root.join("settings");
        std::fs::create_dir(&dir).unwrap();
        let settings = Arc::new(Settings::open(&dir, "settings").unwrap().0);
        let session = || {
            let mut command = std::process::Command::new("/bin/sh");
            command.args(["-c", "printf ready; sleep 60"]);
            let launch = Launch {
                folder: root.clone(),
                ..Launch::default()
            };
            Session::run(1, command, "sh".into(), launch, Arc::clone(&settings)).unwrap()
        };
        let state = ViewState::new(800., 600., 2.);
        let wait = |view: stitch_sdk::ViewHandle, ready: &dyn Fn() -> bool| {
            let late = Instant::now() + Duration::from_secs(20);
            while !ready() || view.state().unwrap().loading() {
                let state = view.state().unwrap();
                let found = (state.title(), state.url(), state.failure().message);
                assert!(Instant::now() < late, "{found:?}");
                thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(view.state().unwrap().error_domain(), 0);
        };
        let changes = changes::Changes::new(1, root.clone(), &settings, None, false, None);
        let page = open(&engine, Served::Changes(changes), state).unwrap();
        let view = page.handle();
        wait(view, &|| view.state().unwrap().title() == "Changes");

        // Two at once, each on its own shell, in the size their page asks for.
        let sessions = [session(), session()];
        let pages = sessions.each_ref().map(|session| {
            let served = Served::Terminal(Arc::clone(session));
            open(&engine, served, state).unwrap()
        });
        for (session, page) in sessions.iter().zip(&pages) {
            let view = page.handle();
            wait(view, &|| {
                let screen = session.screen();
                view.state().unwrap().title() == "Terminal" && screen.size.width > 0
            });
        }
        drop(pages);

        let memory = || Shell::process_usage(std::process::id()).unwrap().footprint;
        let before = memory();
        let mut times = Vec::new();
        let profiles: Vec<_> = std::iter::repeat_with(|| {
            let start = Instant::now();
            let config = ProfileConfig::default();
            let profile = ProfileHandle::create_with(&engine, &config, |_| {}).unwrap();
            profile.serve_app_deferred(|_, _| {}).unwrap();
            times.push(start.elapsed());
            profile
        })
        .take(40)
        .collect();
        let bytes = memory().saturating_sub(before) / profiles.len() as u64;
        times.sort_unstable();
        let (median, last) = (times[times.len() / 2], times[times.len() - 1]);
        println!("a profile: {median:?}, at most {last:?}, {bytes} bytes");
        drop(profiles);
        for session in sessions {
            session.end();
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
