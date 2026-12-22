//! A shell on a pseudo terminal, and the screen its output draws. One thread reads the output and one writes the input:
//! both sleep until there is something to do, and the page that shows the screen asks for it when it can draw.
use super::super::words::say;
use super::{
    super::changes::git,
    frame::{Search, Sent, Waiting},
    theme::{Look, home},
};
use lilo_store::{settings::Settings, tabs::Id};
use lilo_terminal::{Event, Rgb, Terminal};
use std::{
    fs, io,
    io::{Read as _, Write as _},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{Sender, channel},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use stitch_sdk::{
    pty::{Pty, PtySize, login_shell},
    window::WindowApp,
};

/// A command that printed nothing for this long waits for something.
pub const QUIET: Duration = Duration::from_secs(3);
/// The changed lines of a repository are counted no more often than this.
const COUNTED: Duration = Duration::from_secs(5);
/// A shorter read is the end of what the program had to say, and not a part of a flood.
const FULL: usize = 1024;

/// Undoes what a program of the last session left on: the full screen, its keys, the mouse, focus and pastes.
const RESET: &str =
    "\x1b[?1049l\x1b[<99u\x1b[!p\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?1004l\x1b[?2004l";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Idle,
    Busy,
    Succeeded,
    Failed,
    Exited,
}

/// What the tab tells of its terminal. Times are milliseconds since 1970, 0 when unset.
#[expect(clippy::struct_excessive_bools, reason = "each is a fact of its own")]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub state: State,
    /// The title the program set.
    pub title: String,
    pub folder: Option<PathBuf>,
    pub command: String,
    pub started_at: i64,
    pub exit_code: i32,
    /// Seconds.
    pub duration: f64,
    /// Since when a program waits for an answer, and the title and text it said so with.
    pub asked_at: i64,
    pub note: (String, String),
    /// Whether the command prints now. `App::hear` ends it once it is quiet.
    pub printing: bool,
    pub branch: String,
    pub project: String,
    pub added: usize,
    pub removed: usize,
    pub unread: bool,
    /// Whether the program reads whole pastes, as those that hold a conversation do.
    pub pastes: bool,
    /// Whether it reads a password: a line it does not show.
    pub secret: bool,
}

/// What a session starts with.
#[derive(Debug, Default)]
pub struct Launch {
    pub user: User,
    /// What makes the shell tell of its commands, by shell.
    pub integration: PathBuf,
    pub folder: PathBuf,
    /// Run at the first prompt.
    pub command: Option<String>,
    /// Typed at the first prompt and left there.
    pub typed: Option<String>,
    pub snapshot: Option<Vec<u8>>,
    /// The color of the tab's space.
    pub tint: Option<Rgb>,
}

#[expect(clippy::struct_excessive_bools, reason = "each is a fact of its own")]
pub struct Screen {
    pub terminal: Terminal,
    pub status: Status,
    pub look: Look,
    pub size: PtySize,
    /// What the page holds.
    pub sent: Sent,
    /// Events for the page, sent with its next frame.
    pub asks: Vec<String>,
    /// Whether a window shows the tab, and whether its page has the keys.
    pub shown: bool,
    pub focused: bool,
    printed_at: Instant,
    /// Whether the shell tells its folder and its prompts.
    tells_folder: bool,
    tells_prompts: bool,
    hears_focus: bool,
}

/// What there is to draw, and the page's request for it.
#[derive(Default)]
pub struct News {
    /// Grows with every change there is to draw.
    pub seq: u64,
    /// Whether the last output was cut by the size of a read.
    pub full: bool,
    pub waiting: Option<Waiting>,
    /// When a timer draws next.
    pub due: Option<Instant>,
}

pub struct Session {
    pub id: Id,
    settings: Arc<Settings>,
    pty: Arc<Pty>,
    /// What it is called to who cannot see it.
    name: String,
    input: Sender<Vec<u8>>,
    screen: Mutex<Screen>,
    /// Who waits for the screen: the reader lets them have it first.
    wanted: AtomicUsize,
    pub news: Mutex<News>,
    pub stirred: Condvar,
    pub search: Mutex<Search>,
    told: AtomicBool,
    counting: AtomicBool,
    counted_at: Mutex<Option<Instant>>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// Milliseconds since 1970.
pub fn now() -> i64 {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
}

/// Whose shell the terminals run, and its home folder.
#[derive(Clone, Debug)]
pub struct User {
    pub shell: PathBuf,
    pub home: PathBuf,
}

impl Default for User {
    fn default() -> Self {
        let shell = std::env::var_os("SHELL");
        Self {
            shell: shell.map_or_else(|| "/bin/zsh".into(), PathBuf::from),
            home: home(),
        }
    }
}

/// The path of a `file:` address, whose start and host are left out.
pub fn decoded(path: &str) -> PathBuf {
    let path = path.find('/').map_or("/", |at| &path[at..]);
    let bytes = percent_decoded(path);
    String::from_utf8_lossy(&bytes).into_owned().into()
}

/// The bytes a part of an address stands for.
pub fn percent_decoded(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let coded = text.get(at + 1..at + 3).filter(|_| bytes[at] == b'%');
        let coded = coded.and_then(|digits| u8::from_str_radix(digits, 16).ok());
        out.push(coded.unwrap_or(bytes[at]));
        at += if coded.is_some() { 3 } else { 1 };
    }
    out
}

/// The language a shell started by the desktop has to be told.
fn lang() -> String {
    let languages = WindowApp::languages();
    let language = languages.first().map(|tag| tag.replace('-', "_"));
    let language = language.map(|name| format!("{name}.UTF-8"));
    let known = |name: &String| Path::new("/usr/share/locale").join(name).is_dir();
    language
        .filter(known)
        .unwrap_or_else(|| "en_US.UTF-8".into())
}

impl Session {
    /// Starts the user's shell. `None` in `snapshot` is a blank screen.
    pub fn start(id: Id, launch: Launch, settings: Arc<Settings>) -> io::Result<Arc<Self>> {
        let mut command = login_shell(&launch.user.shell);
        command.env("HOME", &launch.user.home);
        for (key, value) in [
            ("TERM", "xterm-256color"),
            ("COLORTERM", "truecolor"),
            ("TERM_PROGRAM", "Lilo"),
            ("TERM_PROGRAM_VERSION", super::super::onboarding::version()),
        ] {
            command.env(key, value);
        }
        if std::env::var_os("LANG").is_none() {
            command.env("LANG", lang());
        }
        let zsh = launch.user.shell.ends_with("zsh");
        if zsh {
            let own = launch.integration.join("zsh");
            if own.is_dir() {
                if let Some(user) = std::env::var_os("ZDOTDIR") {
                    command.env("LILO_ORIG_ZDOTDIR", user);
                }
                command.env("ZDOTDIR", own);
            }
            for (key, value) in [
                ("LILO_INITIAL_COMMAND", &launch.command),
                ("LILO_PREFILL_COMMAND", &launch.typed),
            ] {
                if let Some(value) = value {
                    command.env(key, value);
                }
            }
        }
        let first = launch.command.clone().filter(|_| !zsh);
        let session = Self::run(id, command, launch, settings)?;
        if let Some(first) = first {
            session.write(format!("{first}\r").into_bytes());
        }
        Ok(session)
    }

    /// Runs `command` on a terminal of its own.
    pub fn run(
        id: Id,
        mut command: std::process::Command,
        launch: Launch,
        settings: Arc<Settings>,
    ) -> io::Result<Arc<Self>> {
        // The page tells the colors the system wants with its first request.
        let look = Look::read(&settings, &home(), true, launch.tint);
        let folder = Some(launch.folder).filter(|folder| folder.is_dir());
        let folder = folder.unwrap_or(launch.user.home);
        command.current_dir(&folder);
        let size = PtySize {
            cols: 80,
            rows: 24,
            width: 0,
            height: 0,
        };
        let restored = launch
            .snapshot
            .and_then(|bytes| Terminal::restore(&bytes, look.scrollback));
        let again = restored.is_some();
        let terminal = restored.or_else(|| Terminal::new(size.cols, size.rows, look.scrollback));
        let mut terminal = terminal.ok_or(io::ErrorKind::OutOfMemory)?;
        terminal.resize(size.cols, size.rows, 0, 0);
        if again {
            let line = say("Restored from the last session");
            terminal.write(format!("{RESET}\r\n\x1b[2m{line}\x1b[0m\r\n").as_bytes());
        }
        let pty = Arc::new(Pty::spawn(command, size)?);
        let (input, typed) = channel::<Vec<u8>>();
        let screen = Screen {
            terminal,
            status: Status {
                folder: Some(folder),
                ..Status::default()
            },
            look,
            size,
            sent: Sent::default(),
            asks: Vec::new(),
            shown: false,
            focused: false,
            printed_at: Instant::now(),
            tells_folder: false,
            tells_prompts: false,
            hears_focus: false,
        };
        screen.paint();
        let session = Arc::new(Self {
            id,
            settings,
            pty: Arc::clone(&pty),
            name: say("Terminal"),
            input,
            screen: Mutex::new(screen),
            wanted: AtomicUsize::new(0),
            news: Mutex::default(),
            stirred: Condvar::new(),
            search: Mutex::default(),
            told: AtomicBool::new(false),
            counting: AtomicBool::new(false),
            counted_at: Mutex::new(None),
        });
        thread::Builder::new()
            .name("terminal-input".into())
            .spawn(move || {
                for bytes in typed {
                    if (&*pty).write_all(&bytes).is_err() {
                        break;
                    }
                }
            })?;
        let reader = Arc::clone(&session);
        thread::Builder::new()
            .name("terminal-output".into())
            .spawn(move || reader.read())?;
        Ok(session)
    }

    /// The screen, taken before the output that comes meanwhile.
    pub fn screen(&self) -> MutexGuard<'_, Screen> {
        self.wanted.fetch_add(1, Ordering::Relaxed);
        let screen = self.screen.lock().unwrap_or_else(PoisonError::into_inner);
        self.wanted.fetch_sub(1, Ordering::Relaxed);
        screen
    }

    fn read(self: Arc<Self>) {
        let mut bytes = vec![0; 64 * 1024];
        loop {
            match (&*self.pty).read(&mut bytes) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Ok(0) | Err(_) => break,
                Ok(len) => self.print(&bytes[..len]),
            }
        }
        let _ = self.pty.wait();
        self.screen().status.state = State::Exited;
        self.stir(false);
        self.tell();
    }

    /// The page's next frame has something to draw.
    pub fn stir(self: &Arc<Self>, full: bool) {
        let mut news = self.news.lock().unwrap_or_else(PoisonError::into_inner);
        news.seq += 1;
        news.full = full;
        let waits = news.waiting.is_some();
        drop(news);
        self.stirred.notify_all();
        if waits {
            self.draw();
        }
    }

    fn print(self: &Arc<Self>, bytes: &[u8]) {
        while self.wanted.load(Ordering::Relaxed) > 0 {
            thread::yield_now();
        }
        let mut screen = self.screen.lock().unwrap_or_else(PoisonError::into_inner);
        let events = screen.terminal.write(bytes);
        let mut replies = Vec::new();
        let (mut changed, mut moved, mut ended, mut prompted) = (false, false, false, false);
        for event in events {
            if let Event::Reply(reply) = event {
                replies.extend(reply);
                continue;
            }
            ended |= matches!(event, Event::Ended(_));
            prompted |= event == Event::Folder;
            moved |= screen.follow(&event);
            changed = true;
        }
        let hears = screen.terminal.mode(1004);
        if hears && !screen.hears_focus {
            let focused = screen.focused;
            replies.extend(screen.terminal.focus(focused));
        }
        screen.hears_focus = hears;
        let pastes = screen.terminal.mode(2004);
        let unread = screen.status.unread || !screen.shown;
        screen.printed_at = Instant::now();
        // Without its shell's help, a command that starts in silence is seen once the output stops.
        let printing = screen.status.state == State::Busy || !screen.tells_prompts;
        let now = (pastes, unread, printing);
        let status = &mut screen.status;
        if now != (status.pastes, status.unread, status.printing) {
            (status.pastes, status.unread, status.printing) = now;
            changed = true;
        }
        let looks = !screen.tells_prompts && bytes.len() < FULL;
        // A program stops showing what is typed before it asks for a password.
        let secret = bytes.len() < FULL && self.pty.reads_secret();
        if std::mem::replace(&mut screen.status.secret, secret) != secret {
            changed = true;
        }
        drop(screen);
        if !replies.is_empty() {
            let _ = self.input.send(replies);
        }
        self.stir(bytes.len() >= FULL);
        // A shell that tells nothing leaves its foreground program to ask for.
        changed |= looks && self.look();
        if prompted || looks && changed {
            self.read_branch();
        }
        if moved || ended {
            self.count();
        }
        if changed {
            self.tell();
        }
    }

    /// Follows the shell without its help: who has the terminal, and where.
    fn look(&self) -> bool {
        let Some(program) = self.pty.foreground() else {
            return false;
        };
        let mut screen = self.screen();
        let tells_folder = screen.tells_folder;
        let status = &mut screen.status;
        let before = (status.state, status.folder.clone());
        if !tells_folder && program.cwd.is_some() {
            status.folder = program.cwd;
        }
        if program.shell {
            status.state = State::Idle;
        } else if status.state != State::Busy {
            status.state = State::Busy;
            status.command = program.name;
            status.started_at = now();
        }
        let looks = before != (status.state, status.folder.clone());
        drop(screen);
        looks
    }

    fn read_branch(&self) {
        let folder = self.screen().status.folder.clone().unwrap_or_default();
        let root = git::root(&folder);
        let branch = root.and_then(git::branch).unwrap_or_default();
        let project = root.map(git::project).unwrap_or_default();
        let mut screen = self.screen();
        screen.status.project = project.to_string_lossy().into_owned();
        if branch.is_empty() {
            (screen.status.added, screen.status.removed) = (0, 0);
        }
        screen.status.branch = branch;
    }

    /// Counts the lines git sees changed, soon: what asks meanwhile gets the same answer.
    pub fn count(self: &Arc<Self>) {
        if self.counting.swap(true, Ordering::AcqRel) {
            return;
        }
        let weak = Arc::downgrade(self);
        let last = *self
            .counted_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        thread::spawn(move || {
            thread::sleep(last.map_or(Duration::ZERO, |at| COUNTED.saturating_sub(at.elapsed())));
            let folder = weak.upgrade().and_then(|session| {
                session.counting.store(false, Ordering::Release);
                session.screen().status.folder.clone()
            });
            let folder = folder.unwrap_or_default();
            let Some(counted) = git::root(&folder).map(|root| git::count(root).unwrap_or_default())
            else {
                return;
            };
            if let Some(session) = weak.upgrade() {
                *session
                    .counted_at
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
                let mut screen = session.screen();
                let stale = (screen.status.added, screen.status.removed) != counted;
                (screen.status.added, screen.status.removed) = counted;
                drop(screen);
                if stale {
                    session.tell();
                }
            }
        });
    }

    /// Has the app read the status, once for all that changed since it last did.
    pub fn tell(self: &Arc<Self>) {
        if !self.told.swap(true, Ordering::AcqRel) {
            let session = Arc::clone(self);
            WindowApp::post(move || {
                session.told.store(false, Ordering::Release);
                super::hear(&session);
            });
        }
    }

    /// Ends `printing` when the command has been quiet long enough, else gives what is left to wait.
    pub fn quiet(self: &Arc<Self>) -> Option<Duration> {
        let mut screen = self.screen();
        let left = QUIET.saturating_sub(screen.printed_at.elapsed());
        if !left.is_zero() {
            return Some(left);
        }
        screen.status.printing = false;
        let (shown, looks) = (screen.shown, !screen.tells_prompts);
        drop(screen);
        if looks {
            self.look();
        }
        // An agent between two edits is quiet too.
        let count = shown && self.screen().status.state == State::Busy;
        if count {
            self.count();
        }
        None
    }

    /// Sends what the user typed: it answers the program that waits.
    pub fn write(self: &Arc<Self>, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        if std::mem::take(&mut self.screen().status.asked_at) > 0 {
            self.tell();
        }
        let _ = self.input.send(bytes);
    }

    pub fn paste(self: &Arc<Self>, text: &str) {
        let bytes = self.screen().terminal.paste(text);
        self.write(bytes);
    }

    /// Pastes, after a question when it would run commands by itself.
    pub fn insert(self: &Arc<Self>, text: &str) {
        let risky = self.screen().terminal.risky_paste(text);
        if risky {
            super::confirm_paste(self, text.to_owned());
        } else {
            self.paste(text);
        }
    }

    pub fn resize(self: &Arc<Self>, size: PtySize) {
        let mut screen = self.screen();
        if screen.size == size {
            return;
        }
        screen.size = size;
        let cell = |across: u16, count: u16| u32::from(across / count.max(1));
        let (width, height) = (cell(size.width, size.cols), cell(size.height, size.rows));
        screen.terminal.resize(size.cols, size.rows, width, height);
        drop(screen);
        let _ = self.pty.resize(size);
        self.stir(false);
    }

    /// Takes the look the settings give, in the colors the system wants and on the space's.
    pub fn restyle(self: &Arc<Self>, dark: bool, tint: Option<Rgb>) {
        let look = Look::read(&self.settings, &home(), dark, tint);
        let mut screen = self.screen();
        if screen.look == look {
            return;
        }
        if screen.look.scrollback != look.scrollback {
            screen.terminal.keep(look.scrollback);
        }
        screen.look = look;
        screen.paint();
        screen.sent.style = false;
        drop(screen);
        self.stir(false);
    }

    /// Sends an event to the page, kept until one is there.
    pub fn ask(self: &Arc<Self>, event: String) {
        self.screen().asks.push(event);
        self.stir(false);
    }

    /// Lets go of the page's request: the page is gone, or asks again.
    pub fn leave(&self) {
        let mut news = self.news.lock().unwrap_or_else(PoisonError::into_inner);
        let waiting = news.waiting.take();
        drop(news);
        if let Some(waiting) = waiting {
            (waiting.answer)(None);
        }
    }

    /// The command that runs, by its line or its program, empty when neither is known; None at the shell's prompt.
    pub fn running(&self) -> Option<String> {
        let status = self.screen().status.clone();
        if status.state == State::Exited {
            return None;
        }
        // The system knows of what no shell tells: a nested one, or one without its integration.
        let program = self.pty.foreground();
        let program = program.filter(|program| !program.shell);
        // The shell tells of its own loops and reads, which the system does not.
        if status.state == State::Busy && !status.command.is_empty() {
            return Some(status.command);
        }
        let name = program.map(|program| program.name);
        name.or_else(|| (status.state == State::Busy).then(String::new))
    }

    /// How long the command at work has printed nothing; None when none works. One that holds a conversation waits for the
    /// user as soon as it is silent.
    pub fn silence(&self) -> Option<Duration> {
        let screen = self.screen();
        let status = &screen.status;
        if status.state != State::Busy || status.asked_at > 0 {
            return None;
        }
        Some(match (status.printing, status.pastes) {
            (true, _) => Duration::ZERO,
            (false, true) => Duration::MAX,
            (false, false) => screen.printed_at.elapsed(),
        })
    }

    /// Ends the shell and what it runs, by force when they do not leave.
    pub fn end(self: &Arc<Self>) {
        self.pty.hang_up();
        let session: Weak<Self> = Arc::downgrade(self);
        let left = move || {
            let left = session.upgrade();
            if let Some(left) = left.filter(|left| left.screen().status.state != State::Exited) {
                left.pty.kill();
            }
        };
        let _ = WindowApp::after(Duration::from_secs(2), left);
    }

    /// Tells the tab what is known before the shell says anything.
    pub fn greet(self: &Arc<Self>) {
        self.read_branch();
        self.count();
        self.tell();
    }

    /// The document of its page.
    pub fn page(&self) -> String {
        let mut screen = self.screen();
        let palette = screen.terminal.look().1;
        let style = screen.style(&palette);
        drop(screen);
        let page = include_str!("page.html");
        page.replace("{title}", &self.name)
            .replace("{style}", &style)
    }

    /// Writes the screen and its history to `file`.
    pub fn save(&self, file: &Path) -> io::Result<()> {
        let snapshot = self.screen().terminal.snapshot();
        let Some(snapshot) = snapshot else {
            return Ok(());
        };
        let whole = file.with_extension("new");
        fs::write(&whole, snapshot)?;
        fs::rename(whole, file)
    }
}

impl Screen {
    fn paint(&self) {
        let colors = &self.look.colors;
        self.terminal.paint(
            colors.background,
            colors.foreground,
            colors.cursor,
            &colors.palette,
        );
    }

    /// Takes in what the program told. True when it moved to another folder.
    fn follow(&mut self, event: &Event) -> bool {
        let status = &mut self.status;
        match event {
            Event::Title => {
                // Programs put a spinner first: the title changes only with its words.
                let sign = |c: char| c.is_whitespace() || !c.is_ascii() && !c.is_alphanumeric();
                let title = self.terminal.title();
                status.title = title.trim_start_matches(sign).chars().take(300).collect();
            }
            Event::Folder => {
                self.tells_folder = true;
                let told = self.terminal.folder();
                let folder = told
                    .strip_prefix("file://")
                    .map_or_else(|| (&*told).into(), decoded);
                let folder = Some(folder);
                let moved = status.folder != folder;
                status.folder = folder;
                return moved;
            }
            // From a shell at its prompt a bell is a failed completion.
            Event::Bell | Event::Notification { .. } => {
                if let Event::Notification { title, body } = event {
                    status.note = (title.clone(), body.clone());
                }
                if status.asked_at == 0 && (status.state == State::Busy || !self.tells_prompts) {
                    status.asked_at = now();
                }
            }
            Event::Prompt => {
                self.tells_prompts = true;
                if status.state == State::Busy {
                    status.state = State::Idle;
                }
                status.title.clear();
                status.note = Default::default();
                (status.started_at, status.asked_at) = (0, 0);
            }
            Event::Started(command) => {
                self.tells_prompts = true;
                status.state = State::Busy;
                status.command = command.clone().unwrap_or_default();
                status.started_at = now();
            }
            Event::Ended(exit) => {
                status.state = match exit {
                    Some(0) => State::Succeeded,
                    Some(_) => State::Failed,
                    None => State::Idle,
                };
                status.exit_code = exit.unwrap_or_default();
                let ran = if status.started_at > 0 {
                    now() - status.started_at
                } else {
                    0
                };
                #[expect(clippy::cast_precision_loss, reason = "a duration")]
                let ran = ran as f64;
                status.duration = ran / 1000.;
                (status.started_at, status.asked_at) = (0, 0);
            }
            Event::Reply(_) => {}
        }
        false
    }
}
