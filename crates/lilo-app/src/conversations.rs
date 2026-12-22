//! Conversations with the user's agents, in their tabs. The interface draws a conversation over its tab, which has no
//! page of its own; what the agents do arrives here from their threads as [`News`].
mod commands;
mod prompt;
mod sign_in;
use super::{
    Id, Rc,
    agents::{on_main, post},
    chrome, terminal,
    windows::App,
    words::say,
};
use lilo_core::{
    agents::{
        log::{Log, conversation_file},
        value::{self, Json, set},
    },
    conversations::{For, Host, News, Ways},
    handler::tabs::format_id,
    object,
    outside::outside,
};
use lilo_store::tabs::Node;
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::Duration,
};
use stitch_sdk::window::{Attention, Dialog, Notification, NotificationButton, WindowApp};

/// Starts the identifier of a conversation's notification, which its tab ends.
pub(super) const NOTIFICATION: &str = "lilo.conversation.";
/// The pictures a thread shows, and how large.
const PICTURES: [&str; 8] = ["png", "jpg", "jpeg", "gif", "webp", "svg", "heic", "avif"];
const PICTURE: u64 = 20_000_000;
/// How long a file of the web can take: an agent can be large.
const DOWNLOAD: Duration = Duration::from_mins(10);

#[derive(Default)]
pub(super) struct Conversations {
    host: RefCell<Option<Arc<Host>>>,
    /// The conversations on screen in each window.
    shown: RefCell<HashMap<u64, HashSet<Id>>>,
    telling: Cell<bool>,
    /// The Dock's icon asks for the user until a conversation is answered or seen.
    attention: RefCell<Option<Attention>>,
    /// The hidden terminals of the sign-ins that run, by conversation.
    hidden: RefCell<HashMap<Id, Arc<terminal::session::Session>>>,
    /// The terminal tabs a sign-in runs in, and who it is for.
    terminals: RefCell<HashMap<Id, For>>,
}

impl Conversations {
    pub fn host(&self) -> Option<Arc<Host>> {
        self.host.borrow().clone()
    }

    pub fn leave(&self, window: u64) {
        self.shown.borrow_mut().remove(&window);
    }
}

fn send(window: u64, event: &Json) {
    chrome::send(window, value::text(event).as_bytes());
}

/// The picture of a thread the interface asks for at `conversation-file/` and its path.
pub(super) fn local_image(asked: &Path) -> Option<Vec<u8>> {
    let host = terminal::app()?.conversations.host()?;
    let tabs = host.tabs().into_iter();
    picture(asked, tabs.filter_map(|tab| host.working_folder(tab)))
}

/// A picture in one of `folders`, those of the open conversations, wherever links lead: nothing else of the disk.
fn picture(asked: &Path, mut folders: impl Iterator<Item = PathBuf>) -> Option<Vec<u8>> {
    let file = Path::new("/").join(asked.strip_prefix("conversation-file").ok()?);
    let file = fs::canonicalize(file).ok()?;
    let kind = file.extension()?.to_str()?.to_ascii_lowercase();
    let meta = fs::metadata(&file).ok()?;
    let within = |folder| fs::canonicalize(folder).is_ok_and(|folder| file.starts_with(folder));
    let shown = PICTURES.contains(&&*kind) && meta.is_file() && meta.len() < PICTURE;
    (shown && folders.any(within)).then(|| fs::read(&file).ok())?
}

/// The buttons of a permission a conversation asks for: its request and the option each one picks, then its title. A
/// question has none: it takes more than a yes.
fn buttons(summary: &Json) -> Vec<(String, String)> {
    let Some(asked) = summary.get("permission") else {
        return Vec::new();
    };
    let options = asked.get("options").and_then(|options| options.as_array());
    let options = options.unwrap_or_default();
    let kinds = [
        ("allow_once", "Allow"),
        ("allow_always", "Always Allow"),
        ("reject_once", "Don't Allow"),
    ];
    let button = |(kind, title)| {
        let mut of_kind = options.iter();
        let option = of_kind.find(|option| value::string(option, "kind") == Some(kind))?;
        let option = value::string(option, "optionId")?;
        let request = value::string(asked, "requestId")?;
        Some((format!("{request}\n{option}"), say(title)))
    };
    if asked.get("question").is_some_and(Json::truthy) {
        return Vec::new();
    }
    kinds.into_iter().filter_map(button).collect()
}

fn withdraw(tab: Id) {
    let _ = outside().withdraw(&format!("{NOTIFICATION}{}", format_id(tab)));
}

/// Gets a file of the web with the first profile's connections, and no cookies.
fn fetch(url: &str, limit: usize) -> Option<Vec<u8>> {
    let (tell, told) = mpsc::channel();
    let url = url.to_owned();
    on_main(move |app| {
        let profile = app.front()?.session(None).ok()?;
        let done = move |found: Result<stitch_sdk::Fetched, _>| {
            let _ = tell.send(found.ok());
        };
        profile.fetch(&url, limit, done).ok()
    })??;
    let found = told.recv_timeout(DOWNLOAD).ok()??;
    (found.status == 200).then_some(found.body)
}

impl App {
    /// Starts or ends the conversations as the setting says.
    pub fn follow_conversations(&self) {
        let settings = &self.profiles.home.settings;
        let on = settings.get("agentsEnabled", |on| on == Some("true"));
        if on == self.conversations.host.borrow().is_some() {
            return;
        }
        if !on {
            return self.end_conversations();
        }
        let ways = Ways {
            settings: Arc::clone(settings),
            helper: self.registry().helper.into(),
            fetch: Box::new(fetch),
            tell: Box::new(|news| post(move |app| app.hear_conversation(news))),
        };
        let host = Host::new(self.profiles.home.folder().join("Agents"), ways);
        host.speak(say);
        self.conversations.host.replace(Some(host));
        self.register_conversations();
    }

    /// Takes on the agent tabs of the open profiles; their agents start when they are needed.
    fn register_conversations(&self) {
        let Some(host) = self.conversations.host() else {
            return;
        };
        let known = host.tabs();
        for profile in self.profiles.opened() {
            for (tab, row, folder) in profile.core.conversations() {
                if !known.contains(&tab) {
                    let token = host.register(tab, row, &folder);
                    self.agents.hosted.borrow_mut().insert(token, tab);
                }
            }
        }
    }

    /// Stops every agent; what closed conversations kept goes for good.
    pub fn end_conversations(&self) {
        let Some(host) = self.conversations.host.take() else {
            return;
        };
        self.agents.hosted.take();
        for session in self.conversations.hidden.take().into_values() {
            session.end();
        }
        let log = Log::new(self.profiles.home.folder().join("Agents/Actions"));
        for tab in host.quit() {
            log.remove(&conversation_file(&format_id(tab)));
        }
    }

    /// Ends the conversations whose tab is closed.
    pub fn prune_conversations(&self) {
        let Some(host) = self.conversations.host() else {
            return;
        };
        for tab in host.tabs() {
            let open = self.profiles.opened().into_iter().any(|profile| {
                let core = &profile.core;
                core.with_tabs(|tabs| tabs.node(tab).is_some_and(Node::open_tab))
            });
            if !open {
                host.close(tab);
                self.agents
                    .hosted
                    .borrow_mut()
                    .retain(|_, known| *known != tab);
                withdraw(tab);
                self.keep_awake().unwrap_or_else(super::Host::alert);
                self.list_conversations();
            }
        }
    }

    /// Whether the user sees the conversation now.
    fn sees(&self, tab: Id) -> bool {
        let shown = self.conversations.shown.borrow();
        !self.terminals.away.get() && shown.values().any(|tabs| tabs.contains(&tab))
    }

    /// Hands the windows with the conversation what its thread got.
    fn tell_updates(&self, host: &Host, tab: Id) {
        let updates = host.take_updates(tab);
        if updates.is_empty() {
            return;
        }
        let event = object! {
            "event" => "conversationUpdate", "tabId" => format_id(tab), "updates" => updates,
        };
        for (&window, tabs) in &*self.conversations.shown.borrow() {
            if tabs.contains(&tab) {
                send(window, &event);
            }
        }
    }

    fn hear_conversation(self: &Rc<Self>, news: News) {
        let Some(host) = self.conversations.host() else {
            return;
        };
        match news {
            News::Updates(tab) => self.tell_updates(&host, tab),
            News::Changed(tab) => self.follow_conversation(tab),
            News::Named(tab) => {
                if let (Some((profile, ..)), Some(row)) = (self.holder(tab), host.row(tab)) {
                    let named = profile.core.name_conversation(tab, &row.title);
                    named.unwrap_or_else(super::Host::alert);
                }
            }
            News::Asks(tab) => {
                if !self.sees(tab) {
                    let asked = host.asks(tab).filter(|title| !title.is_empty());
                    let asked = asked.unwrap_or_else(|| say("Waiting for your answer"));
                    let summary = host.summary(tab);
                    let buttons = summary.map(|summary| buttons(&summary));
                    let buttons = buttons.unwrap_or_default();
                    Self::notify_conversation(&host, tab, &asked, true, &buttons);
                    let attention = self.runtime().map(|runtime| runtime.request_attention());
                    self.conversations.attention.replace(attention);
                }
            }
            News::Answered(tab) => {
                withdraw(tab);
                self.conversations.attention.take();
            }
            News::Done(tab, said) => {
                if !self.sees(tab) {
                    host.mark_unread(tab);
                    let settings = &self.profiles.home.settings;
                    if settings.get("agentsNotifyDone", |on| on != Some("false")) {
                        let said = said.unwrap_or_else(|| say("Done"));
                        Self::notify_conversation(&host, tab, &said, false, &[]);
                    }
                }
            }
            News::Stopped(tab) => self.stop_agent_of(tab),
            News::Counted { tab, lines, branch } => {
                if let Some((profile, ..)) = self.holder(tab) {
                    let core = &profile.core;
                    core.count_conversation(tab, lines, branch.as_deref());
                }
            }
            News::Ready(agent) => {
                let mut event = host.readiness(&agent);
                set(&mut event, "event", "agentReadiness");
                chrome::broadcast(value::text(&event).as_bytes());
            }
            News::Open(url) => {
                if let Some(front) = self.front() {
                    front
                        .command("createTab", &object! { "url" => url })
                        .unwrap_or_else(super::Host::alert);
                }
            }
            News::SignIn {
                who,
                command,
                folder,
                hidden,
            } => self.sign_in(&host, &who, &command, folder, hidden),
            News::HangUp(tab) => {
                let session = self.conversations.hidden.borrow_mut().remove(&tab);
                if let Some(session) = session {
                    session.end();
                }
            }
            News::Unsaved(_) => {
                let why = "Recent changes may be missing the next time you open Lilo. Check that your disk has free space.";
                let _ = Dialog::alert(&say("Lilo couldn't save a conversation"), &say(why));
            }
        }
    }

    /// The conversation's row shows what it does, and whether it or its agent's tools wait on the user.
    pub(super) fn follow_conversation(&self, tab: Id) {
        let host = self.conversations.host();
        let row = host.and_then(|host| host.row(tab));
        let (Some(row), Some((profile, ..))) = (row, self.holder(tab)) else {
            return;
        };
        let asks = row.asks || self.asks_for(tab);
        let followed = profile.core.follow_conversation(tab, &row, asks);
        followed
            .map_err(Into::into)
            .and_then(|()| self.keep_awake())
            .unwrap_or_else(super::Host::alert);
        self.list_conversations();
    }

    /// A notification's button: the question it was about, or none if that one was answered since.
    pub(super) fn press_conversation(&self, tab: Id, button: &str) {
        if let Some(host) = self.conversations.host()
            && let Some((request, option)) = button.split_once('\n')
        {
            host.answer(tab, request, Some(option));
        }
    }

    fn notify_conversation(
        host: &Host,
        tab: Id,
        body: &str,
        sound: bool,
        buttons: &[(String, String)],
    ) {
        let title = host.row(tab).map(|row| row.title).unwrap_or_default();
        let title = if title.is_empty() {
            host.agent_name(tab).unwrap_or_else(|| "Agent".to_owned())
        } else {
            title
        };
        let id = format!("{NOTIFICATION}{}", format_id(tab));
        let buttons = buttons.iter().map(|(id, title)| NotificationButton {
            id,
            title,
            reply: None,
        });
        let buttons: Vec<_> = buttons.collect();
        let _ = outside().notify(&Notification {
            id: &id,
            title: &title,
            body,
            sound,
            buttons: &buttons,
            ..Notification::default()
        });
    }

    /// Sends every window the conversations, once per turn.
    fn list_conversations(&self) {
        if !self.conversations.telling.replace(true) {
            let tell = || {
                post(|app| {
                    app.conversations.telling.set(false);
                    chrome::broadcast(value::text(&app.conversation_list()).as_bytes());
                });
            };
            let _ = WindowApp::after(Duration::ZERO, tell);
        }
    }

    /// The conversations, the one that last moved first.
    fn conversation_list(&self) -> Json {
        let host = self.conversations.host();
        let mut rows = Vec::new();
        for tab in host.iter().flat_map(|host| host.tabs()) {
            let summary = host.as_ref().and_then(|host| host.summary(tab));
            let (Some(mut summary), Some((_, space, _))) = (summary, self.holder(tab)) else {
                continue;
            };
            let index = self.profiles.home.index();
            let name = index.space(space).map(|space| space.props.name.to_string());
            drop(index);
            set(&mut summary, "spaceId", format_id(space));
            set(&mut summary, "spaceName", name.unwrap_or_default());
            let active = host.as_ref().map_or(0, |host| host.active(tab));
            rows.push((active, summary));
        }
        rows.sort_by_key(|&(active, _)| std::cmp::Reverse(active));
        let rows: Vec<Json> = rows.into_iter().map(|(_, summary)| summary).collect();
        object! { "event" => "conversationsChanged", "conversations" => rows }
    }
}

impl super::Host {
    /// The conversation comes on screen in the window, or leaves it.
    fn show_conversation(&self, tab: Id, visible: bool) {
        let app = &self.app;
        let Some(host) = app.conversations.host() else {
            return;
        };
        if !visible {
            let mut shown = app.conversations.shown.borrow_mut();
            if let Some(tabs) = shown.get_mut(&self.id) {
                tabs.remove(&tab);
            }
            return;
        }
        if host.row(tab).is_none() {
            app.register_conversations();
        }
        // The whole thread follows for this window: only the others lack what waits.
        app.tell_updates(&host, tab);
        let mut shown = app.conversations.shown.borrow_mut();
        shown.entry(self.id).or_default().insert(tab);
        drop(shown);
        withdraw(tab);
        if let Some(opened) = host.open(tab) {
            send(self.id, &opened);
        }
    }
}

impl super::Browser {
    /// The open conversations, the one that last moved first, each as the interface lists it.
    pub fn conversations(&self) -> Vec<String> {
        let list = self.app.conversation_list();
        let rows = list.get("conversations").and_then(|rows| rows.as_array());
        rows.unwrap_or_default().iter().map(value::text).collect()
    }

    /// Whether the server of local agents runs.
    pub fn serves_agents(&self) -> bool {
        self.app.agents.serves()
    }
}

#[test]
fn a_permission_is_answered_from_its_notification_a_question_is_not() {
    let read = |question| {
        let text = format!(
            r#"{{"permission":{{"requestId":"7","question":{question},"options":[{{"optionId":"no","kind":"reject_once"}},{{"optionId":"never","kind":"reject_always"}},{{"optionId":"yes","kind":"allow_once"}}]}}}}"#
        );
        buttons(&value::read(text.as_bytes()).unwrap())
    };
    let button = |id: &str, title: &str| (id.to_owned(), title.to_owned());
    assert_eq!(
        read(false),
        [button("7\nyes", "Allow"), button("7\nno", "Don't Allow")]
    );
    assert!(read(true).is_empty());
    assert!(buttons(&object! {}).is_empty());
}

#[test]
fn a_thread_shows_the_pictures_of_its_folder_alone() {
    let root = std::env::temp_dir().join(format!("lilo-pictures-{}", std::process::id()));
    let project = root.join("project");
    fs::create_dir_all(&project).unwrap();
    for file in ["project/a b.PNG", "project/notes.md", "secret.png"] {
        fs::write(root.join(file), file).unwrap();
    }
    std::os::unix::fs::symlink(root.join("secret.png"), project.join("link.png")).unwrap();
    let read = |file: &str| {
        let path = root.join(file);
        let asked = Path::new("conversation-file").join(path.strip_prefix("/").unwrap());
        picture(&asked, std::iter::once(project.clone()))
    };
    assert_eq!(
        read("project/a b.PNG").as_deref(),
        Some(&b"project/a b.PNG"[..])
    );
    for file in [
        "project/notes.md",
        "project/link.png",
        "project/../secret.png",
        "secret.png",
        "project/gone.png",
    ] {
        assert_eq!(read(file), None, "{file}");
    }
    assert_eq!(picture(Path::new("index.png"), std::iter::empty()), None);
    fs::remove_dir_all(root).unwrap();
}
