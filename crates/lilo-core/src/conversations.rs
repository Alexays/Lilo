//! Conversations with the user's own agents over the Agent Client Protocol, one for each agent tab. An agent starts on
//! a conversation's first use and stops once idle; its session comes back later. What waits on an agent runs on a
//! thread of its own; the app hears of each change through [`News`].
pub mod acp;
pub mod catalog;
pub mod checkpoints;
mod clock;
mod files;
mod handoff;
pub mod readiness;
mod start;
#[cfg(test)]
mod tests;
mod thread;
mod turns;
use crate::{
    agents::{
        Failure,
        server::secret,
        value::{self, Json, set, string},
    },
    handler::tabs::format_id,
    object,
};
use acp::{Connection, Trouble};
use catalog::{Catalog, Fetch, Launch};
use clock::Clock;
use files::Files;
use lilo_store::{settings::Settings, tabs::Id};
pub use start::shell_line;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use stitch_sdk::json::Value;
use thread::Thread;

/// An agent with nothing to do stops after this.
const IDLE: Duration = Duration::from_mins(10);
const SAVE: Duration = Duration::from_secs(2);
const COUNT: Duration = Duration::from_secs(3);
/// The largest context window each agent and model told: a fresh process can guess a smaller one until its first turn
/// ends, which would read as a full context.
const WINDOWS: &str = "agentContextWindows";
/// The options last picked for each agent, which a new conversation starts with.
const CHOICES: &str = "agentConfigChoices";

/// What the conversations say in the user's language, given by the app: these are keys of its native strings.
pub const WORDS: [&str; 14] = [
    "%@ could not be downloaded.",
    "%@ could not be installed.",
    "%@ did not match its checksum and was not installed.",
    "%@ has an environment line that is not NAME=value: %@",
    "%@ must be the full path of an executable file: %@",
    "%@ needs Node.js: install it from nodejs.org, then try again.",
    "%@ needs uv: install it from astral.sh/uv, then try again.",
    "New Conversation",
    "The agent did not answer in time.",
    "The agent is not running.",
    "The agent stopped (code %d).",
    "The agent stopped.",
    "The sign-in terminal could not open.",
    "This agent is no longer in the ACP registry.",
];

/// Served while the user chose nothing, and never stored: a newer default reaches everyone.
pub const DEFAULTS: [(&str, &str); 2] = [
    ("agentSystemPrompt", "lilo"),
    (
        "agentSystemPromptText",
        include_str!("conversations/system_prompt.md"),
    ),
];

/// Who a sign-in on a terminal is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum For {
    Conversation(Id),
    Agent(String),
}

/// What changed, told on any thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// Updates wait in [`Host::take_updates`].
    Updates(Id),
    /// The conversation's row does.
    Changed(Id),
    /// The agent named the conversation.
    Named(Id),
    /// It asks something, answers aside of what it asked before.
    Asks(Id),
    /// Nothing is asked any more, or something else is.
    Answered(Id),
    /// A turn ended, with its last words.
    Done(Id, Option<String>),
    /// The user stopped its turn.
    Stopped(Id),
    /// The lines changed in the project since the first prompt, and its branch.
    Counted {
        tab: Id,
        lines: (i64, i64),
        branch: Option<String>,
    },
    /// An agent's record, or whether it is being checked.
    Ready(String),
    /// A page an agent asks to open.
    Open(String),
    /// A program to run on a terminal: hidden behind the conversation, or in a tab. [`Host::terminal_ended`] follows.
    SignIn {
        who: For,
        command: Vec<String>,
        folder: PathBuf,
        hidden: bool,
    },
    /// The hidden terminal of a conversation has to go.
    HangUp(Id),
    /// A thread could not be saved.
    Unsaved(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Idle,
    Starting,
    Busy,
    Failed,
}

impl State {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Starting => "starting",
            Self::Busy => "busy",
            Self::Failed => "failed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Later {
    Stop,
    Save,
    Count,
}

/// What a tab's row shows of its conversation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub agent: String,
    pub session: Option<String>,
    pub title: String,
    pub state: State,
    pub asks: bool,
    pub unread: bool,
}

/// A permission or a question the agent waits on, answered in the thread.
#[derive(Debug)]
struct Question {
    /// What the agent named it, and what Lilo does.
    id: Json,
    request: String,
    params: Json,
}

impl Question {
    fn is_form(&self) -> bool {
        self.params.get("requestedSchema").is_some()
    }

    fn elicits(&self) -> bool {
        self.is_form() || string(&self.params, "mode") == Some("url")
    }

    fn title(&self) -> &str {
        let call = self.params.get("toolCall");
        let title = call.and_then(|call| string(call, "title"));
        title
            .or_else(|| string(&self.params, "message"))
            .unwrap_or_default()
    }
}

/// How far the count of the changed lines is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Counting {
    #[default]
    Not,
    Due,
    Running,
    /// Something changed since the count that runs began.
    Again,
}

impl Talk {
    /// Without a project: in a folder Lilo made for it, as the interface tells it.
    fn alone(&self) -> bool {
        let parent = self.folder.parent();
        parent.is_some_and(|parent| parent.ends_with("Agents/Folders"))
    }
}

/// What an agent says it can do.
#[derive(Debug, Default)]
#[expect(clippy::struct_excessive_bools, reason = "each is a fact of its own")]
struct Abilities {
    version: i64,
    loads: bool,
    resumes: bool,
    images: bool,
    prompts: bool,
    methods: Vec<Json>,
}

#[derive(Default)]
#[expect(clippy::struct_excessive_bools, reason = "each is a fact of its own")]
struct Talk {
    agent: String,
    folder: PathBuf,
    session: Option<String>,
    connection: Option<Arc<Connection>>,
    /// Whether the session is open on this connection.
    opened: bool,
    can: Abilities,
    state: State,
    thread: Thread,
    /// The saved thread was read back, or there was none.
    read: bool,
    /// What the interface has yet to get.
    updates: Vec<Json>,
    /// Oldest first: sub-agents can ask at once.
    questions: Vec<Question>,
    /// Prompts waiting for the running turn, each with the place kept for its checkpoint.
    queue: VecDeque<(Vec<Json>, usize)>,
    /// What a new agent is told about the thread, ahead of its first prompt.
    handoff: Option<String>,
    /// The prompt a sign-in holds back, sent again once it succeeds.
    held: Option<Vec<Json>>,
    /// A sign-in in a terminal was already offered for this prompt: a second refusal shows the error.
    offered: bool,
    /// A sign-in runs on a hidden terminal, and what its screen last asked.
    signing_in: bool,
    screen: Option<Json>,
    /// The running turn was asked to stop: an error it ends with is that stop.
    cancelling: bool,
    /// A turn runs, sent by Lilo or started by the agent itself.
    turn: bool,
    /// A late failure of a prompt must not end the turn of the next one.
    prompts: u64,
    /// What the agent said still runs in the background.
    background: usize,
    /// Whether the agent changed a file: until then the project's changes are someone else's.
    edited: bool,
    /// The flows' skill goes with the first prompt only.
    skilled: bool,
    /// Loading a session replays what the thread already holds.
    replaying: bool,
    title: String,
    unread: bool,
    error: Option<String>,
    counting: Counting,
    saves: bool,
    /// When a prompt or a turn's end last came, in milliseconds since 1970.
    active: i64,
    closed: bool,
}

struct Conversation {
    tab: Id,
    /// What the agent's `lilo-mcp` names the conversation by.
    token: String,
    /// Held while the agent starts: a second use waits for it.
    starting: Mutex<()>,
    talk: Mutex<Talk>,
}

impl Conversation {
    fn talk(&self) -> MutexGuard<'_, Talk> {
        self.talk.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What the app gives its conversations.
pub struct Ways {
    pub settings: Arc<Settings>,
    /// The program agents start to reach Lilo.
    pub helper: PathBuf,
    /// Waits for a file of the web: never called on the main thread.
    pub fetch: Fetch,
    /// Hears the news, in order; it must not call back.
    pub tell: Box<dyn Fn(News) + Send + Sync>,
}

impl fmt::Debug for Ways {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Ways").field(&self.helper).finish()
    }
}

pub struct Host {
    /// `<Lilo's folder>/Agents`, in the layout every Lilo reads.
    folder: PathBuf,
    settings: Arc<Settings>,
    helper: PathBuf,
    tell: Box<dyn Fn(News) + Send + Sync>,
    pub catalog: Catalog,
    clock: Clock,
    conversations: Mutex<HashMap<Id, Arc<Conversation>>>,
    records: Mutex<Vec<(String, Json)>>,
    checking: Mutex<HashSet<String>>,
    /// Held while a thread is written, so that an older one never lands over a newer one.
    writing: Mutex<()>,
    words: Mutex<HashMap<&'static str, String>>,
    files: Mutex<Files>,
    /// Conversations closed this run, whose threads stay for the user to reopen them until Lilo quits.
    closed: Mutex<Vec<Id>>,
}

impl fmt::Debug for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Conversations").field(&self.folder).finish()
    }
}

pub(crate) fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| {
        i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
    })
}

fn spawn(work: impl FnOnce() + Send + 'static) {
    std::thread::spawn(work);
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The web page an elicitation asks to open, unless it has another scheme or a user in it that passes another host off
/// as its own.
fn sign_in_url(params: &Json) -> Option<&str> {
    let url = string(params, "url").filter(|_| string(params, "mode") == Some("url"))?;
    let (scheme, rest) = url.split_once("://")?;
    let web = scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http");
    let host = rest.split(['/', '?', '#', '\\']).next()?;
    let plain = !host.is_empty() && !host.starts_with(':') && !host.contains('@');
    let clean = !url.contains(|c: char| c.is_whitespace() || c.is_control());
    (web && plain && clean).then_some(url)
}

/// v2 names an option `configId`.
fn config_id(option: &Json) -> Option<&str> {
    string(option, "configId").or_else(|| string(option, "id"))
}

/// Asks what the agent is: its protocol's version and its answer. One that rejects v2's fields gets v1's alone.
fn initialize(connection: &Connection) -> Result<(i64, Json), Trouble> {
    let info =
        object! { "name" => "lilo", "title" => "Lilo", "version" => env!("CARGO_PKG_VERSION") };
    let elicits = object! { "form" => object! {}, "url" => object! {} };
    let second = object! {
        "protocolVersion" => 2, "info" => info.clone(),
        "capabilities" => object! {
            "auth" => object! { "terminal" => object! {} }, "elicitation" => elicits.clone(),
        },
    };
    let first = object! {
        "protocolVersion" => 1, "clientInfo" => info,
        "clientCapabilities" => object! {
            "fs" => object! { "readTextFile" => false, "writeTextFile" => false },
            "terminal" => false, "auth" => object! { "terminal" => true }, "elicitation" => elicits,
        },
    };
    let answer = match connection.request("initialize", second) {
        Err(Trouble::Refused { .. }) => connection.request("initialize", first)?,
        answer => answer?,
    };
    let version = answer.get("protocolVersion").and_then(Value::as_i64);
    Ok((version.unwrap_or(1), answer))
}

impl Host {
    /// Conversations whose agents, threads and records are in `folder`.
    pub fn new(folder: PathBuf, ways: Ways) -> Arc<Self> {
        Arc::new_cyclic(|host: &std::sync::Weak<Self>| {
            let due = std::sync::Weak::clone(host);
            let clock = Clock::new(move |tab, what| {
                if let Some(host) = due.upgrade() {
                    host.due(tab, what);
                }
            });
            let settings = ways.settings;
            Self {
                catalog: Catalog::new(folder.clone(), Arc::clone(&settings), ways.fetch),
                records: Mutex::new(readiness::read(&folder.join("readiness.json"))),
                folder,
                settings,
                helper: ways.helper,
                tell: ways.tell,
                clock,
                conversations: Mutex::default(),
                checking: Mutex::default(),
                writing: Mutex::default(),
                words: Mutex::default(),
                files: Mutex::default(),
                closed: Mutex::default(),
            }
        })
    }

    /// Speaks the user's language: `say` gives each of [`WORDS`] in it.
    pub fn speak(&self, say: impl Fn(&str) -> String) {
        *lock(&self.words) = WORDS.iter().map(|&key| (key, say(key))).collect();
    }

    fn say(&self, key: &str) -> String {
        let said = lock(&self.words).get(key).cloned();
        said.unwrap_or_else(|| key.to_owned())
    }

    fn words(&self, trouble: &Trouble) -> String {
        match trouble {
            Trouble::Refused { message, .. } => message.clone(),
            Trouble::Lilo(failure) => failure.say(|key| self.say(key)),
            Trouble::SigningIn | Trouble::Closed => String::new(),
        }
    }

    fn tell(&self, news: News) {
        (self.tell)(news);
    }

    fn find(&self, tab: Id) -> Option<Arc<Conversation>> {
        lock(&self.conversations).get(&tab).cloned()
    }

    fn all(&self) -> Vec<Arc<Conversation>> {
        lock(&self.conversations).values().cloned().collect()
    }

    /// Takes on an agent tab, restored or new, and gives its token; its agent starts only when it is first needed.
    pub fn register(&self, tab: Id, row: Row, folder: &Path) -> String {
        let mut conversations = lock(&self.conversations);
        if let Some(known) = conversations.get(&tab) {
            return known.token.clone();
        }
        // The saved thread stays unread until the conversation is shown: its file's date stands in.
        let saved = fs::metadata(self.file(tab)).and_then(|file| file.modified());
        let saved = saved.ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok());
        let active = saved.and_then(|at| i64::try_from(at.as_millis()).ok());
        let conversation = Arc::new(Conversation {
            tab,
            token: secret(),
            starting: Mutex::default(),
            talk: Mutex::new(Talk {
                agent: row.agent,
                session: row.session,
                title: row.title,
                folder: folder.to_owned(),
                active: active.unwrap_or_default(),
                ..Talk::default()
            }),
        });
        let token = conversation.token.clone();
        conversations.insert(tab, conversation);
        drop(conversations);
        lock(&self.closed).retain(|closed| *closed != tab);
        self.tell(News::Changed(tab));
        token
    }

    pub fn tabs(&self) -> Vec<Id> {
        lock(&self.conversations).keys().copied().collect()
    }

    pub fn row(&self, tab: Id) -> Option<Row> {
        let conversation = self.find(tab)?;
        let talk = conversation.talk();
        let row = Row {
            agent: talk.agent.clone(),
            session: talk.session.clone(),
            title: talk.title.clone(),
            state: talk.state,
            asks: !talk.questions.is_empty(),
            unread: talk.unread,
        };
        drop(talk);
        Some(row)
    }

    pub fn working_folder(&self, tab: Id) -> Option<PathBuf> {
        Some(self.find(tab)?.talk().folder.clone())
    }

    /// The first checkpoint there is: what the conversation's changes count from.
    pub fn first_checkpoint(&self, tab: Id) -> Option<String> {
        let conversation = self.find(tab)?;
        let talk = conversation.talk();
        talk.thread.checkpoints.iter().flatten().next().cloned()
    }

    /// Whether an agent works in the repository at `root`.
    fn works_in(&self, root: &Path) -> bool {
        self.all().iter().any(|conversation| {
            let talk = conversation.talk();
            matches!(talk.state, State::Busy | State::Starting)
                && checkpoints::root(&talk.folder) == Some(root)
        })
    }

    /// Where a new conversation works: a folder of its own without a project, a worktree in a repository another agent
    /// works in, else the project. Git can take a while: never on the main thread.
    pub fn place(&self, project: &str) -> io::Result<PathBuf> {
        let name: String = secret().chars().take(8).collect();
        if project.is_empty() {
            let folder = self.folder.join("Folders").join(name);
            fs::create_dir_all(&folder)?;
            return Ok(folder);
        }
        let project = PathBuf::from(project);
        if checkpoints::root(&project).is_some_and(|root| self.works_in(root)) {
            let worktrees = self.folder.with_file_name("Worktrees");
            fs::create_dir_all(&worktrees)?;
            if let Some(worktree) = checkpoints::add_worktree(&project, &worktrees, &name) {
                return Ok(worktree);
            }
        }
        Ok(project)
    }

    pub fn search_files(&self, query: &str, folder: &Path) -> Vec<String> {
        lock(&self.files).search(query, folder)
    }

    /// The conversation as the popover and the badge list it; the app adds its space.
    pub fn summary(&self, tab: Id) -> Option<Json> {
        let conversation = self.find(tab)?;
        let talk = conversation.talk();
        let mut summary = object! {
            "tabId" => format_id(tab), "agentId" => &talk.agent, "title" => &talk.title,
            "state" => talk.state.name(), "unread" => talk.unread, "running" => talk.connection.is_some(),
        };
        if let Some(question) = talk.questions.first() {
            let permission = object! {
                "requestId" => &question.request, "title" => question.title(),
                "options" => question.params.get("options").cloned().unwrap_or(Json::Array(Vec::new())),
                "question" => question.elicits(), "count" => talk.questions.len(),
            };
            set(&mut summary, "permission", permission);
        }
        if let Some(error) = &talk.error {
            set(&mut summary, "error", error);
        }
        if talk.active > 0 {
            set(&mut summary, "lastActivity", talk.active);
        }
        drop(talk);
        Some(summary)
    }

    /// When the conversation last moved, which orders the summaries.
    pub fn active(&self, tab: Id) -> i64 {
        self.find(tab)
            .map_or(0, |conversation| conversation.talk().active)
    }

    /// The `conversationOpened` of a conversation that comes on screen: its thread, read back from the disk at first.
    pub fn open(self: &Arc<Self>, tab: Id) -> Option<Json> {
        let conversation = self.find(tab)?;
        let mut talk = conversation.talk();
        self.read_back(&conversation, &mut talk);
        if std::mem::take(&mut talk.unread) {
            self.tell(News::Changed(tab));
        }
        talk.updates.clear();
        let mut entries = talk.thread.entries.clone();
        // The sign-in's screen stays out of the thread: it is live, and may show a code.
        entries.extend(talk.screen.clone());
        let kept = talk.thread.checkpoints.iter().map(Option::is_some);
        let mut opened = object! {
            "event" => "conversationOpened", "tabId" => format_id(tab), "agentId" => &talk.agent,
            "cwd" => &*talk.folder.to_string_lossy(), "state" => talk.state.name(), "updates" => entries,
            "checkpoints" => kept.collect::<Vec<_>>(),
        };
        if let Some(error) = &talk.error {
            set(&mut opened, "error", error);
        }
        drop(talk);
        Some(opened)
    }

    /// What the thread got since the last call.
    pub fn take_updates(&self, tab: Id) -> Vec<Json> {
        let conversation = self.find(tab);
        conversation.map_or_else(Vec::new, |found| std::mem::take(&mut found.talk().updates))
    }

    /// A turn ended out of the user's sight.
    pub fn mark_unread(&self, tab: Id) {
        if let Some(conversation) = self.find(tab) {
            conversation.talk().unread = true;
            self.tell(News::Changed(tab));
        }
    }

    /// The conversation's tab closed: its agent stops and its thread waits on the disk until Lilo quits.
    pub fn close(self: &Arc<Self>, tab: Id) {
        let Some(conversation) = lock(&self.conversations).remove(&tab) else {
            return;
        };
        for what in [Later::Stop, Later::Save, Later::Count] {
            self.clock.cancel(tab, what);
        }
        let mut talk = conversation.talk();
        talk.closed = true;
        if let Some(connection) = talk.connection.take() {
            connection.end();
        }
        self.hang_up(tab, &mut talk);
        let read = talk.read;
        drop(talk);
        lock(&self.closed).push(tab);
        if read {
            let host = Arc::clone(self);
            spawn(move || host.save(&conversation));
        }
    }

    /// Stops every agent, whose sessions resume later, and saves the threads. Those of closed conversations go: gives
    /// the tabs they were of.
    pub fn quit(&self) -> Vec<Id> {
        for conversation in self.all() {
            let mut talk = conversation.talk();
            talk.closed = true;
            if let Some(connection) = talk.connection.take() {
                connection.end_now();
            }
            self.hang_up(conversation.tab, &mut talk);
            let read = talk.read;
            drop(talk);
            if read {
                self.save(&conversation);
            }
        }
        let _last = lock(&self.writing);
        let closed = std::mem::take(&mut *lock(&self.closed));
        for tab in &closed {
            let _ = fs::remove_file(self.file(*tab));
        }
        closed
    }

    fn file(&self, tab: Id) -> PathBuf {
        let name = format!("{}.json", format_id(tab));
        self.folder.join("Conversations").join(name)
    }

    /// Writes the thread to the disk, unless its conversation is gone for good.
    fn save(&self, conversation: &Conversation) {
        let one = lock(&self.writing);
        let tab = conversation.tab;
        if self.find(tab).is_none() && !lock(&self.closed).contains(&tab) {
            return;
        }
        let text = conversation.talk().thread.write();
        let file = self.file(tab);
        let folder = file.parent().map_or(Ok(()), fs::create_dir_all);
        let saved = folder.and_then(|()| catalog::replace(&file, &text));
        drop(one);
        if let Err(error) = saved {
            self.tell(News::Unsaved(error.to_string()));
        }
    }

    fn save_soon(self: &Arc<Self>, conversation: &Arc<Conversation>) {
        let (host, conversation) = (Arc::clone(self), Arc::clone(conversation));
        spawn(move || host.save(&conversation));
    }

    /// Reads the thread a past run saved; without one, the agent's session replays it once the agent starts.
    fn read_back(self: &Arc<Self>, conversation: &Arc<Conversation>, talk: &mut Talk) {
        if std::mem::replace(&mut talk.read, true) || !talk.thread.entries.is_empty() {
            return;
        }
        let saved = fs::read(self.file(conversation.tab)).ok();
        if let Some(thread) = saved.and_then(|text| Thread::read(&text)) {
            talk.edited = thread.entries.iter().any(thread::changes_files);
            talk.thread = thread;
            for at in 0..talk.thread.entries.len() {
                if thread::kind(&talk.thread.entries[at]) == "usage_update" {
                    let mut usage = talk.thread.entries[at].clone();
                    self.widen(&talk.agent, &mut usage);
                    talk.thread.entries[at] = usage;
                }
            }
            // The branch and the counts live in memory only.
            self.count_soon(conversation.tab, talk, Duration::ZERO);
        } else if talk.session.is_some() {
            self.wake(conversation);
        }
    }

    /// Gives a usage the largest window its agent and model ever told, which it learns.
    fn widen(&self, agent: &str, usage: &mut Json) {
        let Some(size) = usage.get("size").and_then(Value::as_i64) else {
            return;
        };
        let model = usage
            .get("_meta")
            .and_then(|meta| string(meta, "_claude/model"));
        let key = format!("{agent}\n{}", model.unwrap_or_default());
        let mut windows = self.kept(WINDOWS);
        let known = windows
            .get(&key)
            .and_then(Value::as_i64)
            .unwrap_or_default();
        if known > size {
            set(usage, "size", known);
        } else if known < size {
            put(&mut windows, key, Some(value::ToJson::json(size)));
            self.settings.set(WINDOWS, Some(&value::text(&windows)));
        }
    }

    /// An object kept as text in the settings.
    fn kept(&self, key: &str) -> Json {
        let read = |text: Option<&str>| value::read(text?.as_bytes());
        let kept = self.settings.get(key, read);
        kept.filter(|kept| kept.as_object().is_some())
            .unwrap_or_else(|| object! {})
    }

    /// Remembers an option for the agent's next sessions, or forgets it.
    pub fn remember(&self, agent: &str, config: &str, choice: Option<Json>) {
        let mut choices = self.kept(CHOICES);
        let mut own = choices.get(agent).cloned().unwrap_or_else(|| object! {});
        put(&mut own, config.to_owned(), choice);
        put(&mut choices, agent.to_owned(), Some(own));
        self.settings.set(CHOICES, Some(&value::text(&choices)));
    }

    /// Logs an update and leaves it for the interface.
    fn push(&self, conversation: &Conversation, talk: &mut Talk, mut update: Json) {
        if thread::kind(&update) == "usage_update" {
            self.widen(&talk.agent, &mut update);
        }
        if update.get("at").is_some() {
            talk.active = now();
        }
        self.show(conversation, talk, update.clone());
        talk.thread.push(update);
    }

    /// Shows an update without logging it.
    fn show(&self, conversation: &Conversation, talk: &mut Talk, update: Json) {
        talk.updates.push(update);
        if talk.updates.len() == 1 {
            self.tell(News::Updates(conversation.tab));
        }
    }

    fn enter(&self, conversation: &Conversation, talk: &mut Talk, state: State) {
        if talk.state != state {
            talk.state = state;
            self.tell(News::Changed(conversation.tab));
        }
    }

    fn due(self: &Arc<Self>, tab: Id, what: Later) {
        let Some(conversation) = self.find(tab) else {
            return;
        };
        let mut talk = conversation.talk();
        match what {
            Later::Stop => {
                // Stopping the agent would stop what it runs in the background.
                let rests = talk.state == State::Idle
                    && talk.questions.is_empty()
                    && talk.queue.is_empty()
                    && talk.background == 0;
                if let Some(connection) = talk.connection.take_if(|_| rests) {
                    talk.opened = false;
                    connection.end();
                    self.tell(News::Changed(tab));
                }
            }
            Later::Save => {
                talk.saves = false;
                drop(talk);
                self.save(&conversation);
            }
            Later::Count => {
                talk.counting = Counting::Running;
                let folder = talk.folder.clone();
                let mut trees = talk.thread.checkpoints.iter().flatten();
                let first = trees.next().filter(|_| talk.edited).cloned();
                drop(talk);
                let host = Arc::clone(self);
                spawn(move || {
                    let lines = first.and_then(|tree| checkpoints::count(&tree, &folder));
                    host.tell(News::Counted {
                        tab,
                        lines: lines.unwrap_or_default(),
                        branch: checkpoints::branch(&folder),
                    });
                    let mut talk = conversation.talk();
                    let again = talk.counting == Counting::Again;
                    talk.counting = Counting::Not;
                    if again {
                        host.count_soon(tab, &mut talk, COUNT);
                    }
                    drop(talk);
                });
            }
        }
    }

    /// Counts the lines the conversation changed. Each count reads the project's changes: one at a time, spaced out.
    fn count_soon(&self, tab: Id, talk: &mut Talk, delay: Duration) {
        match talk.counting {
            Counting::Not => {
                talk.counting = Counting::Due;
                self.clock.set(tab, Later::Count, delay);
            }
            Counting::Running => talk.counting = Counting::Again,
            Counting::Due | Counting::Again => {}
        }
    }

    /// An agent stops once idle for a while. One that cannot take a session back never does: it would forget.
    fn rest(&self, conversation: &Conversation, talk: &Talk) {
        if talk.can.loads || talk.can.resumes {
            self.clock.set(conversation.tab, Later::Stop, IDLE);
        }
    }

    /// Puts every file of the project back as it was at a checkpoint.
    pub fn restore(self: &Arc<Self>, tab: Id, checkpoint: usize) {
        self.with_checkpoint(tab, checkpoint, |tree, folder| {
            let restored = checkpoints::restore(tree, folder);
            let notice = if restored {
                "restored"
            } else {
                "restoreFailed"
            };
            object! { "sessionUpdate" => "lilo_notice", "notice" => notice }
        });
    }

    /// Puts one file back as it was before a prompt was sent.
    pub fn undo(self: &Arc<Self>, tab: Id, path: &str, checkpoint: usize) {
        let path = path.to_owned();
        self.with_checkpoint(tab, checkpoint, move |tree, folder| {
            let undone = checkpoints::restore_file(&path, tree, folder);
            object! { "sessionUpdate" => "lilo_undo", "path" => path, "ok" => undone }
        });
    }

    fn with_checkpoint(
        self: &Arc<Self>,
        tab: Id,
        checkpoint: usize,
        work: impl FnOnce(&str, &Path) -> Json + Send + 'static,
    ) {
        let Some(conversation) = self.find(tab) else {
            return;
        };
        let talk = conversation.talk();
        let tree = talk.thread.checkpoints.get(checkpoint).cloned().flatten();
        let folder = talk.folder.clone();
        drop(talk);
        let (Some(tree), host) = (tree, Arc::clone(self)) else {
            return;
        };
        spawn(move || {
            let update = work(&tree, &folder);
            let mut talk = conversation.talk();
            host.push(&conversation, &mut talk, update);
            host.count_soon(tab, &mut talk, COUNT);
        });
    }
}

/// Replaces, adds or drops a field.
fn put(object: &mut Json, key: String, item: Option<Json>) {
    if let Json::Object(fields) = object {
        fields.retain(|(known, _)| *known != key);
        fields.extend(item.map(|item| (key.into(), item)));
    }
}

fn failure(error: &io::Error) -> Trouble {
    Failure::new("%@", &[&error.to_string()]).into()
}
