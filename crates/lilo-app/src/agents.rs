//! Local agents at work: who is connected, where each one's tabs are and what the user is asked about them. Their
//! server's threads bring each step here, to the main thread, which owns the windows and the pages.
mod clients;
pub(super) mod consent;
mod desk;
mod office;
pub(super) mod pages;
use super::{Host, Id, Result, Value, parse_id, windows::App, words::say};
use consent::Question;
use lilo_core::{
    agents::{
        display_name,
        permissions::{self, ENABLED},
        server::{Call, Server, Session},
        value::{self, Json, ToJson as _},
    },
    chrome,
    conversations::State,
    handler::tabs::format_id,
    object,
};
use lilo_store::{history::local_day_start, tabs::Field};
use office::Office;
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::Path,
    rc::{Rc, Weak},
    sync::{Arc, mpsc},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use stitch_sdk::window::WindowApp;

/// How long the tabs of a dropped connection wait for the helper, which tries for 30 s, to come back.
const GRACE: Duration = Duration::from_secs(35);
/// How long a tab keeps its dot after an action, so that quick ones read as one stretch of work.
const LINGER: Duration = Duration::from_secs(2);

thread_local! {
    /// The app the agents' threads reach.
    static APP: RefCell<Weak<App>> = RefCell::default();
}

/// Runs `work` on the main thread and waits for what it gives; none once the app is gone.
pub(super) fn on_main<T: Send + 'static>(
    work: impl FnOnce(&Rc<App>) -> T + Send + 'static,
) -> Option<T> {
    let (tell, told) = mpsc::channel();
    post(move |app| {
        let _ = tell.send(work(app));
    });
    told.recv().ok()
}

pub(super) fn post(work: impl FnOnce(&Rc<App>) + Send + 'static) {
    WindowApp::post(move || {
        let app = APP.with_borrow(Weak::upgrade);
        if let Some(app) = app.filter(|app| !app.closed.get()) {
            work(&app);
        }
    });
}

fn now_s() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| i64::try_from(now.as_secs()).unwrap_or_default())
}

/// An agent the user let in.
struct Member {
    session: Arc<Session>,
    came: i64,
    /// One of the user's own profiles it was let into; none for the agents' own.
    profile: Option<Id>,
    granted: Vec<Id>,
    /// The task it last named, whose folder its untitled calls use.
    title: Option<String>,
    folders: Vec<(Option<String>, Id)>,
    /// Its private space for isolated tabs.
    isolated: Option<Id>,
    acted: HashMap<Id, Instant>,
    active: Instant,
    /// When its connection dropped.
    left: Option<Instant>,
}

impl Member {
    fn conversation(&self) -> Option<Id> {
        self.session
            .info()
            .conversation
            .as_deref()
            .and_then(parse_id)
    }

    fn folder(&self) -> Option<Id> {
        let named = self.folders.iter().find(|(title, _)| *title == self.title);
        named.map(|&(_, folder)| folder)
    }

    /// The task it gave, else its project with its name, else that name and when it came.
    fn folder_name(&self) -> String {
        if let Some(title) = &self.title {
            return title.clone();
        }
        let info = self.session.info();
        let client = display_name(&info.client);
        if let Some(project) = &info.project {
            return format!("{client} - {project}");
        }
        drop(info);
        let minutes = (self.came * 1000 - local_day_start(self.came * 1000)) / 60_000;
        format!("{client} - {}:{:02}", minutes / 60, minutes % 60)
    }
}

/// A tab an agent drives.
#[derive(Clone, Copy)]
struct Place {
    tab: Id,
    profile: Id,
    space: Id,
    isolated: bool,
}

#[derive(Default)]
pub(super) struct Agents {
    open: RefCell<Option<(Server, Arc<Office>)>>,
    members: RefCell<Vec<Member>>,
    questions: RefCell<Vec<Question>>,
    pub pages: pages::Pages,
    /// The tabs agents were given: each one's number is its place, from 1.
    numbers: RefCell<Vec<Id>>,
    /// The tabs that closed with the agent that opened them.
    ended: RefCell<HashSet<Id>>,
    /// The Agents spaces cleaned of past agents' work this run.
    cleaned: RefCell<HashSet<Id>>,
    controlled: RefCell<HashSet<Id>>,
    /// The conversations Lilo runs, by the token each agent it started was given.
    pub hosted: RefCell<HashMap<String, Id>>,
    told: RefCell<String>,
    telling: Cell<bool>,
}

impl Agents {
    pub fn serves(&self) -> bool {
        self.open.borrow().is_some()
    }

    fn number(&self, tab: Id) -> i64 {
        let mut numbers = self.numbers.borrow_mut();
        let known = numbers.iter().position(|known| *known == tab);
        let at = known.unwrap_or_else(|| {
            numbers.push(tab);
            numbers.len() - 1
        });
        i64::try_from(at + 1).unwrap_or(i64::MAX)
    }

    fn numbered(&self, number: i64) -> Option<Id> {
        let at = usize::try_from(number - 1).ok()?;
        self.numbers.borrow().get(at).copied()
    }

    fn with<T>(&self, session: u64, work: impl FnOnce(&mut Member) -> T) -> Option<T> {
        let mut members = self.members.borrow_mut();
        let member = members
            .iter_mut()
            .find(|member| member.session.id == session);
        member.map(work)
    }
}

impl App {
    /// Starts or ends the agents' server as the setting says.
    pub fn follow_agents(self: &Rc<Self>) -> Result<()> {
        APP.set(Rc::downgrade(self));
        let agents = &self.agents;
        let on = self
            .profiles
            .home
            .settings
            .get(ENABLED, |on| on == Some("true"));
        if on == agents.open.borrow().is_some() {
            return Ok(());
        }
        if !on {
            self.stop_agents();
            return Ok(());
        }
        let home = &self.profiles.home;
        let office = Arc::new(Office::new(home.folder(), Arc::clone(&home.settings)));
        let desk: Arc<Office> = Arc::clone(&office);
        let registry = self.registry();
        let server = Server::start(home.folder(), Path::new(&registry.helper), desk)?;
        *agents.open.borrow_mut() = Some((server, office));
        std::thread::spawn(move || registry.repair());
        Ok(())
    }

    /// Ends every agent for good: none comes back to its tabs.
    pub fn stop_agents(&self) {
        let Some((server, _)) = self.agents.open.take() else {
            return;
        };
        drop(server);
        let sessions: Vec<_> = self
            .agents
            .members
            .borrow()
            .iter()
            .map(|member| Arc::clone(&member.session))
            .collect();
        for session in sessions {
            session.close();
            self.end_agent(session.id);
        }
        self.withdraw(|_| true);
        self.agents.pages.clear();
    }

    fn office(&self) -> Option<Arc<Office>> {
        self.agents
            .open
            .borrow()
            .as_ref()
            .map(|(_, office)| Arc::clone(office))
    }

    /// Lets `session` in, back to the tabs of the one it resumes.
    fn admit_agent(&self, session: &Arc<Session>, resumes: Option<&str>) -> bool {
        let info = session.info().clone();
        let mut members = self.agents.members.borrow_mut();
        let back = resumes.and_then(|token| {
            let same = |member: &&mut Member| {
                member.session.token == token && member.session.info().client == info.client
            };
            members.iter_mut().find(same)
        });
        if let Some(member) = back {
            let project = member.session.info().project.clone();
            session.info().project = project;
            member.session.close();
            member.session = Arc::clone(session);
            member.left = None;
            return true;
        }
        drop(members);
        let settings = &self.profiles.home.settings;
        info.conversation.is_some() || permissions::allowed(settings, &info.client, &info.identity)
    }

    fn welcome_agent(&self, session: &Arc<Session>) {
        let info = session.info().clone();
        if info.conversation.is_none() {
            permissions::seen(&self.profiles.home.settings, &info.client, now_s());
        }
        if self.agents.with(session.id, |_| ()).is_none() {
            self.agents.members.borrow_mut().push(Member {
                session: Arc::clone(session),
                came: now_s(),
                profile: None,
                granted: Vec::new(),
                title: None,
                folders: Vec::new(),
                isolated: None,
                acted: HashMap::new(),
                active: Instant::now(),
                left: None,
            });
        }
        self.tell_agents();
    }

    fn agent_left(&self, id: u64) {
        self.withdraw(|question| question.session == id);
        let keeps = self.agents.with(id, |member| {
            let keeps = !member.folders.is_empty() || member.isolated.is_some();
            member.left = keeps.then(Instant::now);
            keeps
        });
        match keeps {
            Some(true) => {
                let end = || {
                    if let Some(app) = APP
                        .with_borrow(Weak::upgrade)
                        .filter(|app| !app.closed.get())
                    {
                        let due = |member: &mut Member| {
                            member.left.is_some_and(|left| left.elapsed() >= GRACE)
                        };
                        let mut members = app.agents.members.borrow_mut();
                        let gone = members
                            .iter_mut()
                            .filter_map(|member| due(member).then_some(member.session.id));
                        let gone: Vec<_> = gone.collect();
                        drop(members);
                        for id in gone {
                            app.end_agent(id);
                        }
                    }
                };
                let _ = WindowApp::after(GRACE, end);
            }
            Some(false) => self.end_agent(id),
            None => {}
        }
    }

    /// Its tabs go with it. A conversation's folder is the conversation's, which outlives its agent's connection.
    fn end_agent(&self, id: u64) {
        let mut members = self.agents.members.borrow_mut();
        let Some(at) = members.iter().position(|member| member.session.id == id) else {
            return;
        };
        let member = members.remove(at);
        drop(members);
        if let Some(office) = self.office() {
            office.flows.forget(id);
        }
        if member.conversation().is_none() {
            let client = member.session.info().client.clone();
            permissions::seen(&self.profiles.home.settings, &client, now_s());
            let place = self.agent_space(member.profile);
            for &(_, folder) in &member.folders {
                let Some((profile, space)) = &place else {
                    continue;
                };
                if let Ok(gone) = profile.core.end_agent_folder(*space, folder) {
                    self.agents.ended.borrow_mut().extend(&gone);
                    self.release(&gone).unwrap_or_else(Host::alert);
                }
            }
        }
        self.end_isolated(member.isolated);
        self.mark_agents();
        self.keep_awake().unwrap_or_else(Host::alert);
        // What the last agent did in the agents' profile is not kept for the next one.
        let members = self.agents.members.borrow();
        let last = !members
            .iter()
            .any(|member| member.profile.is_none() && !member.folders.is_empty());
        drop(members);
        if last && member.profile.is_none() && !member.folders.is_empty() {
            self.wipe_agents();
        }
    }

    /// Stops what the agent of the conversation `tab` has Lilo do.
    pub fn stop_agent_of(&self, tab: Id) {
        for member in self.agents.members.borrow().iter() {
            if member.conversation() == Some(tab) {
                member.session.stop();
            }
        }
    }

    /// The conversations whose turn runs and waits on no one, then the work of the other agents, by its folder, with how
    /// long ago each last did something.
    pub fn agents_at_work(&self) -> Vec<(Id, Duration)> {
        let host = self.conversations.host();
        let talks = host.iter().flat_map(|host| {
            host.tabs().into_iter().filter(|&tab| {
                let row = host.row(tab);
                row.is_some_and(|row| row.state == State::Busy && !row.asks) && !self.asks_for(tab)
            })
        });
        let mut work: Vec<_> = talks.map(|tab| (tab, Duration::ZERO)).collect();
        for member in self.agents.members.borrow().iter() {
            let place = member.folders.last().map(|&(_, folder)| folder);
            if let Some(place) = place.or(member.isolated)
                && member.conversation().is_none()
            {
                let still = member.session.calls().is_empty();
                work.push((
                    place,
                    if still {
                        member.active.elapsed()
                    } else {
                        Duration::ZERO
                    },
                ));
            }
        }
        work
    }

    /// Whether an agent drives the tab.
    pub fn drives(&self, tab: Id) -> bool {
        self.agents.controlled.borrow().contains(&tab)
    }

    /// Whether the agent of the conversation `tab` waits on a question about a page.
    pub fn asks_for(&self, tab: Id) -> bool {
        let questions = self.agents.questions.borrow();
        let members = self.agents.members.borrow();
        let mut own = members
            .iter()
            .filter(|member| member.conversation() == Some(tab));
        own.any(|member| questions.iter().any(|q| q.session == member.session.id))
    }

    fn end_isolated(&self, space: Option<Id>) {
        if let (Some(space), Some(front)) = (space, self.front()) {
            front.delete_space(space).unwrap_or_else(Host::alert);
        }
    }

    /// The Agents space of `profile`, the agents' own without one, when its profile is open.
    fn agent_space(&self, profile: Option<Id>) -> Option<(Rc<super::profiles::Profile>, Id)> {
        let home = &self.profiles.home;
        let profile = profile.or_else(|| home.agents_profile())?;
        let space = home.agents_space(profile)?;
        let mut opened = self.profiles.opened().into_iter();
        Some((
            opened.find(|known| known.core.profile_id() == profile)?,
            space,
        ))
    }

    /// The open profile that holds `tab`, with its node's space and parent.
    pub fn holder(&self, tab: Id) -> Option<(Rc<super::profiles::Profile>, Id, Option<Id>)> {
        self.profiles.opened().into_iter().find_map(|profile| {
            let at = profile
                .core
                .with_tabs(|tabs| tabs.node(tab).map(|node| (node.space, node.parent)));
            at.map(|(space, parent)| (profile, space, parent))
        })
    }

    /// The tabs `member` drives, none of them an agent's own conversation.
    fn agent_tabs(&self, member: &Member) -> Vec<Place> {
        let mut found = Vec::new();
        let mut add =
            |profile: &super::profiles::Profile, space: Id, folder: Option<Id>, isolated: bool| {
                let core = &profile.core;
                for tab in core.open_tabs_in(space, folder) {
                    let agent = core.with_tabs(|tabs| {
                        let tab = tabs.node(tab).and_then(lilo_store::tabs::Node::tab);
                        tab.and_then(|tab| tab.get(Field::Kind)) == Some("agent")
                    });
                    if !agent {
                        found.push(Place {
                            tab,
                            profile: core.profile_id(),
                            space,
                            isolated,
                        });
                    }
                }
            };
        if let Some(conversation) = member.conversation() {
            if let Some((profile, space, Some(folder))) = self.holder(conversation) {
                add(&profile, space, Some(folder), false);
            }
        } else if let Some((profile, space)) = self.agent_space(member.profile) {
            for &(_, folder) in &member.folders {
                add(&profile, space, Some(folder), false);
            }
        }
        if let (Some(space), Some((profile, _))) = (member.isolated, self.agent_space(None)) {
            add(&profile, space, None, true);
        }
        found
    }

    /// Marks the tabs agents drive and frees those that left their folders.
    pub fn mark_agents(&self) {
        if self.agents.open.borrow().is_none() && self.agents.controlled.borrow().is_empty() {
            return;
        }
        let members = self.agents.members.borrow();
        let driven = members.iter().flat_map(|member| self.agent_tabs(member));
        let driven: HashSet<Id> = driven.map(|place| place.tab).collect();
        drop(members);
        if *self.agents.controlled.borrow() != driven {
            let before = self.agents.controlled.replace(driven.clone());
            for &tab in driven.symmetric_difference(&before) {
                let on = driven.contains(&tab);
                if let Some((profile, ..)) = self.holder(tab) {
                    profile.core.set_agent_controlled(tab, on);
                }
                self.tell_screen_time(tab);
                if !on {
                    self.agents.pages.forget(tab);
                    if let Some(office) = self.office() {
                        office.recordings.forget(self.agents.number(tab));
                    }
                }
            }
        }
        self.tell_agents();
    }

    /// Tells every window who is connected and what each does, once per turn and only when that changed.
    fn tell_agents(&self) {
        if !self.agents.telling.replace(true) {
            let tell = || {
                if let Some(app) = APP
                    .with_borrow(Weak::upgrade)
                    .filter(|app| !app.closed.get())
                {
                    app.agents.telling.set(false);
                    let activity = value::text(&app.agent_activity());
                    if app.agents.told.replace(activity.clone()) != activity {
                        chrome::broadcast(activity.as_bytes());
                    }
                }
            };
            let _ = WindowApp::after(Duration::ZERO, tell);
        }
    }

    fn agent_activity(&self) -> Json {
        let home = &self.profiles.home;
        let members = self.agents.members.borrow();
        let mut clients: BTreeMap<String, (bool, BTreeSet<String>, BTreeSet<String>)> =
            BTreeMap::new();
        let mut moods: BTreeMap<Id, (Instant, &str)> = BTreeMap::new();
        let mut drivers: BTreeMap<Id, String> = BTreeMap::new();
        for member in members.iter() {
            for place in self.agent_tabs(member) {
                drivers.insert(place.tab, display_name(&member.session.info().client));
            }
            let entry = clients
                .entry(member.session.info().client.clone())
                .or_default();
            let calls = member.session.calls();
            entry.0 |= !calls.is_empty();
            let acting = member
                .acted
                .iter()
                .filter(|(_, at)| at.elapsed() < LINGER)
                .map(|(tab, _)| *tab);
            let running = calls
                .iter()
                .filter_map(|call| self.agents.numbered(call.tab()?));
            entry.1.extend(acting.chain(running).map(format_id));
            let space = match member.conversation() {
                Some(tab) => self.holder(tab).map(|(_, space, _)| space),
                None if member.folders.is_empty() => None,
                None => self.agent_space(member.profile).map(|(_, space)| space),
            };
            let Some(space) = space else { continue };
            entry.2.insert(format_id(space));
            for call in calls {
                let last = moods.entry(space).or_insert((call.started, "working"));
                if call.started >= last.0 {
                    *last = (call.started, mood(&call));
                }
            }
        }
        let clients: Vec<_> = clients
            .into_iter()
            .map(|(name, (busy, tabs, spaces))| {
                object! {
                    "name" => name, "busy" => busy,
                    "actingTabIds" => tabs.into_iter().collect::<Vec<_>>(),
                    "spaceIds" => spaces.into_iter().collect::<Vec<_>>(),
                }
            })
            .collect();
        let isolated: Vec<_> = members
            .iter()
            .filter_map(|m| m.isolated.map(format_id))
            .collect();
        drop(members);
        let spaces = home.agents_spaces();
        let hidden = spaces
            .iter()
            .copied()
            .filter(|space| self.idle_space(*space))
            .map(format_id);
        let hidden: Vec<_> = hidden.collect();
        let mood =
            |(space, (_, mood)): (Id, (Instant, &str))| (format_id(space).into(), mood.json());
        let driver = |(tab, name): (Id, String)| (format_id(tab).into(), name.json());
        object! {
            "event" => "agentActivity",
            "clients" => clients,
            "drivers" => Json::Object(drivers.into_iter().map(driver).collect()),
            "agentsSpaceIds" => spaces.into_iter().map(format_id).collect::<Vec<_>>(),
            "agentsProfileId" => home.agents_profile().map_or_default(format_id),
            "hiddenAgentsSpaceIds" => hidden,
            "isolatedSpaceIds" => isolated,
            "moods" => Json::Object(moods.into_iter().map(mood).collect()),
        }
    }

    /// Whether the sidebar leaves an Agents space out: no folder of an agent's and no page in it.
    fn idle_space(&self, space: Id) -> bool {
        let owner = self.profiles.home.space_profile(space);
        let mut opened = self.profiles.opened().into_iter();
        let Some(profile) = opened.find(|known| Some(known.core.profile_id()) == owner) else {
            return true;
        };
        let mut idle = true;
        profile.core.with_tabs(|tabs| {
            tabs.walk(space, |_, node, _| {
                let page = |tab: &lilo_store::tabs::Tab| {
                    !tab.closed() && tab.get(Field::Url).is_some_and(|url| !url.is_empty())
                };
                idle &=
                    !node.tab().is_some_and(page) && !node.folder().is_some_and(|f| f.agent_owned);
            });
        });
        idle
    }
}

/// What a call looks like from outside, for the mascot of its space.
fn mood(call: &Call) -> &'static str {
    if call.waiting.load(std::sync::atomic::Ordering::Acquire) {
        return "waitingForUser";
    }
    let action = call.text("action").unwrap_or_default();
    match (call.tool.as_str(), action) {
        (
            "read_page"
            | "get_page_text"
            | "find"
            | "read_console_messages"
            | "read_network_requests",
            _,
        ) => "reading",
        (
            "javascript_tool" | "run" | "devtools_command" | "devtools_events" | "performance"
            | "network_mock" | "network_response" | "emulate" | "cookies",
            _,
        ) => "scripting",
        ("form_input" | "file_upload" | "upload_image", _)
        | ("computer", "type" | "insert_text" | "key") => "typing",
        ("gif_creator", _) | ("computer", "screenshot" | "zoom") => "capturing",
        ("navigate" | "wait_for" | "fetch", _) | ("computer", "wait") => "loading",
        _ => "working",
    }
}

impl Host {
    /// The agents' commands from the interface.
    pub(super) fn agents(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let text = |key| payload.get(key).and_then(Value::as_str).unwrap_or_default();
        match action {
            "getAgentActivity" => {
                let activity = value::text(&self.app.agent_activity());
                chrome::send(self.id, activity.as_bytes());
                self.app.agents.told.replace(activity);
                for question in self.app.agents.questions.borrow().iter() {
                    if question.shows_in(self) {
                        chrome::send(self.id, question.event.as_bytes());
                    }
                }
            }
            "agentControlResponse" => {
                let granted = payload.get("granted").is_some_and(Value::truthy);
                if self.app.answer_agent(text("requestId"), granted) && granted {
                    permissions::allow_site(
                        &self.app.profiles.home.settings,
                        text("alwaysAllowSite"),
                    );
                }
            }
            _ => self.agent_clients(action, payload)?,
        }
        Ok(())
    }
}
