//! What the agents' server asks of the app, from its threads.
use super::{
    App, Host, Rc, consent,
    consent::{ask, declined, unanswered},
    format_id, on_main, post,
};
use lilo_core::{
    agents::{
        Answer, Content, ToolError,
        log::Log,
        page::Page,
        permissions,
        server::{Action, Call, Desk, Greeting, Session},
        tools::{self, Recordings, Work, flows::Flows},
        value::{Json, text},
    },
    object,
};
use lilo_store::{import::host, settings::Settings};
use std::{
    path::Path,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

pub(super) struct Office {
    pub settings: Arc<Settings>,
    pub log: Log,
    pub flows: Flows,
    pub recordings: Recordings,
}

impl Office {
    pub fn new(folder: &Path, settings: Arc<Settings>) -> Self {
        Self {
            settings,
            log: Log::new(folder.join("Agents/Actions")),
            flows: Flows::new(folder.join("Agents/Flows")),
            recordings: Recordings::default(),
        }
    }

    /// Runs a step of `call` on the main thread.
    fn step<T: Send + 'static>(
        call: &Call,
        work: impl FnOnce(&Rc<App>, u64) -> Result<T, ToolError> + Send + 'static,
    ) -> Result<T, ToolError> {
        call.check()?;
        let session = call.session.id;
        let done = on_main(move |app| work(app, session));
        done.unwrap_or_else(|| Err(ToolError::new("Lilo is quitting")))
    }

    /// The page of the call's tab, and whether its requests carry the user's own sign-ins.
    fn page(call: &Call) -> Result<(Arc<Page>, bool), ToolError> {
        let number = call.arguments.get("tabId").cloned();
        let (page, made, personal) = Self::step(call, move |app, session| {
            let (number, place) = app.agent_tab(session, number.as_ref())?;
            app.agent_page_of(number, place)
        })?;
        // The tool acts on the page, not on one still being made.
        if made {
            page.settle(call.until(Duration::from_secs(10)));
        }
        Ok((page, personal))
    }

    /// Asks once for each client before it works signed in as the user.
    fn switch_profile(call: &Call) -> Answer {
        let query = call.required("profile")?.to_owned();
        let found = Self::step(call, move |app, session| app.agent_profile(session, &query))?;
        let (profile, name, asks) = match found {
            Ok(found) => found,
            Err(said) => return Content::text(said),
        };
        if asks {
            match ask(&call.session, &name, Json::Null, None, consent::PROFILE) {
                Some(true) => {}
                Some(false) => return Err(declined(&format!("the profile {name}"))),
                None => return Err(unanswered(consent::PROFILE)),
            }
        }
        Self::step(call, move |app, session| app.move_agent(session, profile))?;
        Content::text(format!(
            "Now in the profile {name}: your tabs moved to it and reload with its sign-ins."
        ))
    }

    /// The agents' profile is shared: the others would undergo a wipe in the middle of their work.
    fn reset_profile(call: &Call) -> Answer {
        let wait = call.number("wait").unwrap_or_default().clamp(0., 600.);
        let until = call.until(Duration::from_secs_f64(wait));
        loop {
            let last = Instant::now() >= until;
            if Self::step(call, move |app, session| app.reset_agents(session, last))? {
                return Content::text(
                    "The Agents profile is reset: no cookie, storage, cache or history left, and your tabs reloaded.",
                );
            }
            thread::sleep(Duration::from_millis(250));
        }
    }

    fn config(&self, call: &Call) -> Answer {
        let profile = Self::step(call, |app, session| {
            let profile = app.agents.with(session, |member| member.profile).flatten();
            Ok(profile.map(|id| app.profiles.home.profile_name(id)))
        })?;
        let on = |key| self.settings.get(key, |value| value != Some("false"));
        let zoom = self.settings.get("defaultZoom", |zoom| {
            zoom.and_then(|z| z.parse::<f64>().ok())
        });
        Content::text(text(&object! {
            "agent" => object! {
                "actionLog" => on(permissions::LOG), "askBeforeActions" => on("agentAskBeforeActions"),
                "profile" => profile.unwrap_or_else(|| "Agents".to_owned()),
            },
            "features" => object! { "contentBlocker" => on("contentBlockerEnabled"), "defaultZoom" => zoom.unwrap_or(1.) },
            "lilo" => env!("CARGO_PKG_VERSION"),
        }))
    }
}

impl Desk for Office {
    fn admit(&self, session: &Arc<Session>, greeting: &Greeting<'_>) -> bool {
        let session = Arc::clone(session);
        let conversation = greeting.conversation.map(str::to_owned);
        let resumes = greeting.resumes.map(str::to_owned);
        let admitted = on_main(move |app| {
            let tab =
                conversation.and_then(|token| app.agents.hosted.borrow().get(&token).copied());
            session.info().conversation = tab.map(format_id);
            app.admit_agent(&session, resumes.as_deref())
        });
        admitted.unwrap_or_default()
    }

    fn ask(&self, session: &Arc<Session>) -> Option<bool> {
        let answer = ask(session, "", Json::Null, None, consent::CONNECTION);
        if answer == Some(true) {
            let info = session.info().clone();
            permissions::allow(&self.settings, &info.client, &info.identity);
        }
        answer
    }

    fn welcome(&self, session: &Arc<Session>) {
        let session = Arc::clone(session);
        on_main(move |app| app.welcome_agent(&session));
    }

    fn call(&self, call: &Call) -> Answer {
        match call.tool.as_str() {
            "tabs_context_mcp" | "tabs_create_mcp" => {
                let title = call.text("title").map(str::to_owned);
                let (isolated, create) = (call.flag("isolated"), call.flag("createIfEmpty"));
                let new = call.tool == "tabs_create_mcp";
                Self::step(call, move |app, session| {
                    app.name_task(session, title.as_deref());
                    let made = if new {
                        app.new_agent_tab(session, isolated)
                    } else {
                        app.agent_context(session, create)
                    };
                    app.mark_agents();
                    made
                })
                .and_then(Content::text)
            }
            "tabs_close_mcp" => {
                let number = call.arguments.get("tabId").cloned();
                Self::step(call, move |app, session| {
                    app.close_agent_tab(session, number.as_ref())
                })
                .and_then(Content::text)
            }
            "list_profiles" => Self::step(call, |app, session| Ok(app.agent_profiles(session)))
                .and_then(Content::text),
            "switch_profile" => Self::switch_profile(call),
            "reset_profile" => Self::reset_profile(call),
            "browser_config" => self.config(call),
            "list_connected_browsers" => {
                Content::text(r#"[{"deviceId":"lilo","isCurrent":true,"name":"Lilo"}]"#)
            }
            "select_browser" | "switch_browser" => Content::text("Connected to Lilo"),
            "browser_batch" => tools::batch(call, self),
            "run" => tools::program(call, self),
            "flow_start" => self.flows.start(call),
            "flow_save" => self.flows.save(call),
            tool => {
                if !tools::known(tool) {
                    return Err(ToolError::new(format!("Unknown tool: {tool}")));
                }
                let (page, personal) = Self::page(call)?;
                let work = Work {
                    call,
                    page: &page,
                    desk: self,
                    personal,
                };
                let answer = match tool {
                    "flow_run" => self.flows.run(&work, self),
                    "gif_creator" => {
                        let folder = Self::step(call, |app, _| Ok(app.agent_downloads()))?;
                        self.recordings.run(&work, &folder)
                    }
                    _ => work.run(),
                };
                if tool == "computer" {
                    self.recordings.frame(&work);
                }
                self.flows.record(&work);
                answer
            }
        }
    }

    fn approve(&self, call: &Call, action: &Action) -> Result<bool, ToolError> {
        self.consent(call, action)
    }

    fn hosts(&self, call: &Call) -> Vec<String> {
        let found = Self::step(call, |app, session| Ok(app.agent_hosts(session)));
        found.unwrap_or_default()
    }

    fn blank(&self) -> Result<Arc<Page>, ToolError> {
        let made = on_main(|app| app.blank_page().map_err(|error| error.to_string()));
        let made = made.unwrap_or_else(|| Err("Lilo is quitting".to_owned()));
        made.map_err(ToolError::new)
    }

    fn host(&self, call: &Call) -> Option<String> {
        let number = call.tab()?;
        on_main(move |app| {
            let tab = app.agents.numbered(number)?;
            host(lilo_core::page::view(tab)?.state().ok()?.url())
        })?
    }

    fn log(&self) -> Option<&Log> {
        let on = self
            .settings
            .get(permissions::LOG, |on| on != Some("false"));
        on.then_some(&self.log)
    }

    fn changed(&self, session: &Arc<Session>) {
        let id = session.id;
        post(move |app| app.agent_changed(id));
    }

    fn left(&self, session: &Arc<Session>) {
        let id = session.id;
        post(move |app| app.agent_left(id));
    }
}

impl App {
    /// The folder of the agent's task takes the name of its project once the agent told it.
    pub(super) fn agent_changed(self: &Rc<Self>, session: u64) {
        let named = self.agents.with(session, |member| {
            let untitled = member.title.is_none() && member.conversation().is_none();
            let folder = untitled.then(|| member.folder()).flatten()?;
            Some((folder, member.folder_name()))
        });
        if let Some((folder, name)) = named.flatten()
            && let Some((profile, space, _)) = self.holder(folder)
            && profile
                .core
                .folder_in(folder, space)
                .is_some_and(|known| known != name)
        {
            let _ = profile.core.name_folder(folder, &name);
        }
        self.tell_agents();
        self.keep_awake().unwrap_or_else(Host::alert);
        // The dots of its tabs go out once it stops.
        let app = Rc::downgrade(self);
        let after = move || {
            if let Some(app) = app.upgrade().filter(|app| !app.closed.get()) {
                app.tell_agents();
            }
        };
        let _ = stitch_sdk::window::WindowApp::after(super::LINGER, after);
    }

    fn agent_downloads(&self) -> std::path::PathBuf {
        let front = self
            .front()
            .and_then(|front| front.core().downloads_folder(None));
        front.unwrap_or_else(std::env::temp_dir)
    }
}
