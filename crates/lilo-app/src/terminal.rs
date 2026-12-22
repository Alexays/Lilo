//! Terminal tabs: a shell of the user's on a pseudo terminal, whose screen a page of the app's own draws. A shell starts
//! as its tab first shows, and goes on in tabs out of sight.
pub mod awake;
mod complete;
mod frame;
pub(super) mod prompt;
pub(super) mod session;
#[cfg(test)]
mod tests;
pub(super) mod theme;
mod tint;

use super::{
    App, Host, Id, Rc, Result, Value, ViewHandle,
    addons::{NOTIFICATION, event, object, string},
    agents::consent,
    changes,
    changes::git,
    chrome, conversations, json, page, parse_id,
    profiles::Profile,
    served::{Served, empty, response},
    tabs,
    words::{say, say_count},
};
use awake::Awake;
use complete::Completions;
use lilo_core::{
    handler::{Core, tabs::format_id},
    outside::outside,
};
use lilo_store::tabs::{Field, MAX_PANES, Node, Section, Tab, Tabs};
use lilo_terminal::Rgb;
use session::{Launch, QUIET, Session, State, Status, User, now};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    rc::Weak,
    sync::{Arc, Mutex, PoisonError},
    thread,
    time::Duration,
};
use stitch_sdk::{
    AppResponse, lzfse_decode,
    window::{
        FileDialogOptions, MenuItem, Notification, NotificationAnswer, NotificationButton, Quit,
        Rect, Shell, WindowApp,
    },
};

/// A screen left closed for longer is not kept.
const KEPT: Duration = Duration::from_hours(720);
/// A command that ran for less than this ends without a word.
const LONG: f64 = 10.;
/// A command that ran for this long is offered again after a restart.
const RESUMED: i64 = 60_000;

thread_local! {
    /// The app the sessions report to, from their threads.
    static APP: RefCell<Weak<App>> = const { RefCell::new(Weak::new()) };
}

struct Running {
    session: Arc<Session>,
    heard: Status,
}

#[derive(Default)]
pub(super) struct Terminals {
    user: RefCell<User>,
    running: RefCell<HashMap<Id, Running>>,
    /// What a new terminal runs once it shows.
    commands: RefCell<HashMap<Id, String>>,
    /// The activity each window's interface has.
    told: RefCell<HashMap<u64, Vec<u8>>>,
    badge: Cell<usize>,
    /// Whether the check of what went quiet is due.
    timed: Cell<bool>,
    /// The waiting terminal shown last by its shortcut.
    visited: Cell<Option<Id>>,
    completions: RefCell<Option<Arc<Mutex<Completions>>>>,
    /// Whether the user is in another app.
    pub away: Cell<bool>,
    awake: RefCell<Awake>,
    /// Whether other apps are kept from what is typed.
    guarded: Cell<bool>,
}

pub(super) fn app() -> Option<Rc<App>> {
    APP.with_borrow(Weak::upgrade)
        .filter(|app| !app.closed.get())
}

pub(super) fn listen(app: &Rc<App>) {
    APP.set(Rc::downgrade(app));
    // Refused outside a bundle, where notifications are too.
    let _ = outside().hear_answers(Box::new(|id, answer| {
        let Some(app) = self::app() else { return };
        if id.starts_with(NOTIFICATION) {
            return app.answer_notice(id, answer);
        }
        match answer {
            NotificationAnswer::Clicked => app.open_notification(id, None, None),
            NotificationAnswer::Button(button, reply) => {
                app.open_notification(id, Some(button), reply);
            }
            NotificationAnswer::Dismissed => {}
        }
    }));
}

/// A session's status changed. On the main thread.
fn hear(session: &Arc<Session>) {
    if let Some(app) = app() {
        app.hear(session).unwrap_or_else(Host::alert);
    }
}

/// Asks before a paste that would run commands by itself. From any thread.
fn confirm_paste(session: &Arc<Session>, text: String) {
    let session = Arc::clone(session);
    WindowApp::post(move || {
        let title = say("Paste text with line breaks?");
        let why = say("Each line will run as a command as soon as it is pasted.");
        let asked = outside().confirm(&title, &why, &say("Paste"), &say("Cancel"));
        if asked.unwrap_or(false) {
            session.paste(&text);
        }
    });
}

/// Answers what a terminal's page asks for beside its frames.
pub(super) fn answer(session: &Arc<Session>, route: &str, ask: &Value<'_>) -> AppResponse {
    match route {
        "" => response("text/html; charset=utf-8", session.page()),
        "rows" => response("application/json", session.rows(ask)),
        "input" => {
            session.input(ask);
            empty(204)
        }
        "do" => {
            let (session, ask) = (Arc::clone(session), ask.clone().into_owned());
            WindowApp::post(move || {
                if let Some(host) = app().and_then(|app| app.window_of(session.id)) {
                    host.terminal_page_action(&session, &ask)
                        .unwrap_or_else(Host::alert);
                }
            });
            empty(204)
        }
        _ => empty(404),
    }
}

/// The paths of `files` as one types them in a shell.
pub(super) fn typed(files: &[PathBuf]) -> String {
    let mut out = String::new();
    for file in files {
        for c in file.to_string_lossy().chars() {
            if !c.is_alphanumeric() && !"/._-+~@%:,=".contains(c) {
                out.push('\\');
            }
            out.push(c);
        }
        out.push(' ');
    }
    out
}

/// What the page of a repository's changes asks of its window.
pub(super) fn changes_action(id: Id, action: Option<&str>) {
    let Some(app) = app() else { return };
    let Some(host) = app.peeking(id).or_else(|| app.window_of(id)) else {
        return;
    };
    let done = match action {
        Some("split") => host.keep_changes().map(drop),
        Some("close") => host.close_changes(id),
        _ => Ok(()),
    };
    done.unwrap_or_else(Host::alert);
}

/// The name of a folder in a title.
fn label(folder: &Path) -> String {
    if folder == theme::home() {
        return "~".into();
    }
    let name = folder.file_name().unwrap_or(folder.as_os_str());
    name.to_string_lossy().into_owned()
}

/// A tab's title: the program's own, the command that runs, or the folder.
fn title(status: &Status) -> String {
    let running = status.state == State::Busy && !status.command.is_empty();
    if !status.title.is_empty() {
        status.title.clone()
    } else if running {
        status.command.clone()
    } else {
        label(status.folder.as_deref().unwrap_or_else(|| Path::new("~")))
    }
}

const fn state(status: &Status) -> &'static str {
    match status.state {
        State::Idle => "idle",
        State::Busy if status.printing => "busy",
        State::Busy => "waiting",
        State::Succeeded => "succeeded",
        State::Failed => "failed",
        State::Exited => "exited",
    }
}

/// `1h 2m`, `3m 4s` or `5s`.
fn duration(seconds: f64) -> String {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a duration"
    )]
    let all = seconds.max(0.) as u64;
    let (hours, minutes, seconds) = (all / 3600, all / 60 % 60, all % 60);
    match (hours, minutes) {
        (0, 0) => format!("{seconds}s"),
        (0, _) => format!("{minutes}m {seconds}s"),
        _ => format!("{hours}h {minutes}m"),
    }
}

/// What quitting stops, one line each for the commands and the downloads; none when nothing runs.
fn quitting(commands: &[String], downloads: usize) -> Option<String> {
    let mut lines = Vec::new();
    if !commands.is_empty() {
        lines.push(stopped(commands));
    }
    if downloads > 0 {
        lines.push(say_count(
            "%d downloads are in progress and will be paused until Lilo opens again.",
            downloads,
        ));
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

fn stopped(commands: &[String]) -> String {
    let named: Vec<&str> = commands
        .iter()
        .map(|command| &**command)
        .filter(|command| !command.is_empty())
        .collect();
    let mut list = named[..named.len().min(3)].join(", ");
    if named.len() > 3 {
        list = say_count("%@ and %d more", named.len() - 3).replace("%@", &list);
    }
    let text = if list.is_empty() {
        "%d terminals are still running a command. They will be stopped."
    } else {
        "%d terminals are still running a command (%@). They will be stopped."
    };
    say_count(text, commands.len()).replace("%@", &list)
}

fn kind(tabs: &Tabs, id: Id) -> Option<&str> {
    tabs.node(id)?.tab()?.get(Field::Kind)
}

#[expect(clippy::cast_precision_loss, reason = "times and small counts")]
const fn number(value: i64) -> Value<'static> {
    Value::Number(value as f64)
}

#[expect(clippy::cast_possible_wrap, reason = "small counts")]
const fn count(value: usize) -> Value<'static> {
    number(value as i64)
}

/// The screen `file` keeps, compressed when the app before this one wrote it.
fn kept_screen(file: &Path) -> Option<Vec<u8>> {
    let bytes = fs::read(file).ok()?;
    if bytes.starts_with(b"bvx") {
        return lzfse_decode(&bytes, 256 << 20).ok();
    }
    Some(bytes)
}

fn snapshots_expire(folder: &Path) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let changed = entry.metadata().and_then(|meta| meta.modified()).ok();
        if changed
            .and_then(|at| at.elapsed().ok())
            .is_some_and(|age| age > KEPT)
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// The closed entries that hold one terminal, the last first, with its space.
fn closed(tabs: &Tabs) -> impl Iterator<Item = (u64, i64, Id, Id, &Tab)> {
    tabs.recently_closed()
        .rev()
        .filter_map(|entry| match &*entry.tabs {
            [placed] if placed.tab.get(Field::Kind) == Some("terminal") => {
                Some((entry.id, entry.at, placed.id, placed.space, &placed.tab))
            }
            _ => None,
        })
}

impl Terminals {
    pub fn get(&self, id: Id) -> Option<Arc<Session>> {
        self.running
            .borrow()
            .get(&id)
            .map(|r| Arc::clone(&r.session))
    }

    /// The tabs whose terminal runs.
    pub fn ids(&self) -> Vec<Id> {
        self.running.borrow().keys().copied().collect()
    }

    fn sessions(&self) -> Vec<Arc<Session>> {
        let running = self.running.borrow();
        running.values().map(|r| Arc::clone(&r.session)).collect()
    }

    /// Checks what went quiet when the first of them can have.
    fn time(app: &Rc<App>, due: Duration) -> Result<()> {
        if app.terminals.timed.replace(true) {
            return Ok(());
        }
        let app = Rc::downgrade(app);
        WindowApp::after(due, move || {
            let Some(app) = app.upgrade().filter(|app| !app.closed.get()) else {
                return;
            };
            app.terminals.timed.set(false);
            let mut next = None;
            for session in app.terminals.sessions() {
                let printing = session.screen().status.printing;
                let left = printing.then(|| session.quiet());
                match left {
                    Some(Some(left)) => next = next.into_iter().chain([left]).min(),
                    Some(None) => hear(&session),
                    None => {}
                }
            }
            if let Some(due) = next {
                Self::time(&app, due).unwrap_or_else(Host::alert);
            }
        })?;
        Ok(())
    }
}

fn notification(id: Id) -> String {
    format!("terminal.{}", format_id(id))
}

impl App {
    /// A button answers from where the user is; the notification itself shows its tab.
    fn open_notification(&self, id: &str, button: Option<&str>, reply: Option<&str>) {
        if id.starts_with(consent::NOTIFICATION) {
            return self.show_lilo();
        }
        let of = |start| id.strip_prefix(start).and_then(parse_id);
        let (terminal, talk) = (of("terminal."), of(conversations::NOTIFICATION));
        let Some(tab) = terminal.or(talk) else { return };
        if let Some(button) = button {
            if talk.is_some() {
                return self.press_conversation(tab, button);
            }
            let session = self.terminals.get(tab);
            // Its program may have gone on by itself.
            if let Some(session) = session.filter(|s| s.screen().status.asked_at > 0) {
                let answer = reply.map_or_else(|| button.to_owned(), |reply| format!("{reply}\r"));
                session.write(answer.into_bytes());
            }
            return;
        }
        if let Some(host) = self.window_of(tab) {
            host.window.focus();
            host.go_to_tab(tab).unwrap_or_else(Host::alert);
        }
    }

    /// The windows show other tabs: what printed out of sight has been read.
    pub fn terminals_shown(&self) {
        for session in self.terminals.sessions() {
            let mut screen = session.screen();
            screen.shown = chrome::displaying(session.id).is_some();
            let read = screen.shown && std::mem::take(&mut screen.status.unread);
            let asked = screen.shown && screen.status.asked_at > 0;
            let (shown, dark, tint) = (screen.shown, screen.look.dark, screen.look.tint);
            drop(screen);
            // Its tab can have moved to another space.
            let next = if shown { self.tint(session.id) } else { tint };
            if next != tint {
                session.restyle(dark, next);
            }
            if read {
                session.tell();
            }
            if asked {
                let _ = outside().withdraw(&notification(session.id));
            }
        }
        self.guard_input();
    }

    /// The terminals take the look the settings and their space give.
    pub fn restyle_terminals(&self) {
        for session in self.terminals.sessions() {
            let dark = session.screen().look.dark;
            session.restyle(dark, self.tint(session.id));
        }
    }

    /// The color of the space the tab `id` is in, when it has one.
    pub fn tint(&self, id: Id) -> Option<Rgb> {
        let core = &self.profile_of(id)?.core;
        let space = core.with_tabs(|tabs| tabs.node(id).map(|node| node.space))?;
        let index = self.profiles.home.index();
        theme::color(&index.space(space)?.props.color)
    }

    /// Keeps what is typed to a password's prompt on screen from other apps, and nothing else.
    fn guard_input(&self) {
        let sessions = self.terminals.sessions();
        let asks = sessions.iter().any(|session| {
            let screen = session.screen();
            screen.status.secret && screen.focused && screen.shown
        });
        if self.terminals.guarded.replace(asks) != asks
            && let Some(runtime) = self.runtime()
        {
            runtime.secure_input(asks);
        }
    }

    /// Whether Lilo may quit: the user is asked when commands or downloads still run, never at a logout or a shutdown,
    /// which the question would hold.
    pub fn may_quit(&self, by: Quit) -> bool {
        if by == Quit::System {
            return true;
        }
        let sessions = self.terminals.sessions().into_iter();
        let commands: Vec<_> = sessions.filter_map(|session| session.running()).collect();
        let profiles = self.profiles.opened().into_iter();
        let downloads = profiles.map(|profile| profile.core.running_downloads());
        let Some(why) = quitting(&commands, downloads.sum()) else {
            return true;
        };
        outside()
            .confirm(&say("Quit Lilo?"), &why, &say("Quit"), &say("Cancel"))
            .unwrap_or(true)
    }

    /// The open profile with the open tab `id`.
    pub(super) fn profile_of(&self, id: Id) -> Option<Rc<Profile>> {
        let mut opened = self.profiles.opened().into_iter();
        opened.find(|p| {
            p.core
                .with_tabs(|tabs| tabs.node(id).is_some_and(Node::open_tab))
        })
    }

    /// The window with the tab `id` on screen, else the one in front.
    fn window_of(&self, id: Id) -> Option<Rc<Host>> {
        let shown = chrome::displaying(id);
        let mut windows = self.windows().into_iter();
        windows
            .find(|w| Some(w.id) == shown)
            .or_else(|| self.front())
    }

    /// Where the screen of a terminal that does not run waits: with the app, as its tab may go to another profile.
    fn snapshot(&self, id: Id) -> PathBuf {
        let folder = self.profiles.home.dir().join("Terminals");
        folder.join(format_id(id) + ".snapshot")
    }

    fn private(&self, core: &Core, id: Id) -> bool {
        let space = core.with_tabs(|tabs| tabs.node(id).map(|node| node.space));
        space.is_some_and(|space| self.profiles.owns(space))
    }

    /// The terminal of `id`, started if it does not run.
    fn terminal(&self, core: &Core, id: Id, tab: &Tab) -> Result<Arc<Session>> {
        if let Some(session) = self.terminals.get(id) {
            return Ok(session);
        }
        let private = self.private(core, id);
        let snapshot = (!private)
            .then(|| kept_screen(&self.snapshot(id)))
            .flatten();
        let launch = Launch {
            user: self.terminals.user.borrow().clone(),
            integration: self
                .package
                .resource("crates/lilo-app/resources/shell-integration"),
            folder: tab.get(Field::Cwd).unwrap_or_default().into(),
            command: self.terminals.commands.borrow_mut().remove(&id),
            typed: tab.get(Field::ResumeCommand).map(str::to_owned),
            snapshot,
            tint: self.tint(id),
        };
        let session = Session::start(id, launch, Arc::clone(&core.settings))?;
        let running = Running {
            session: Arc::clone(&session),
            heard: Status::default(),
        };
        self.terminals.running.borrow_mut().insert(id, running);
        session.greet();
        Ok(session)
    }

    fn hear(self: &Rc<Self>, session: &Arc<Session>) -> Result<()> {
        let id = session.id;
        let status = session.screen().status.clone();
        let mut running = self.terminals.running.borrow_mut();
        let Some(known) = running
            .get_mut(&id)
            .filter(|r| Arc::ptr_eq(&r.session, session))
        else {
            return Ok(());
        };
        let before = std::mem::replace(&mut known.heard, status.clone());
        drop(running);
        let over = before.state == State::Busy && status.state != State::Busy;
        if over || status.state == State::Exited {
            self.terminal_done(id);
        }
        let Some(profile) = self.profile_of(id) else {
            return Ok(());
        };
        if status.state == State::Exited {
            // Its shell left by itself: there is nothing to come back to.
            profile
                .core
                .edit_tabs(|tabs, now| tabs.close(id, false, &[], now))?;
            return self.release(&[id]);
        }
        Self::keep(&profile.core, session, &status)?;
        if status.printing {
            Terminals::time(self, QUIET)?;
        }
        self.notify(session, &before, &status)?;
        self.tell_activity();
        self.guard_input();
        self.keep_awake()
    }

    /// Has the tab show and keep what its terminal tells.
    fn keep(core: &Core, session: &Session, status: &Status) -> Result<()> {
        let text = |text: &str| string(text);
        let payload = object(vec![
            ("tab", string(&format_id(session.id))),
            ("terminalState", string(state(status))),
            ("terminalCommand", text(&status.command)),
            ("terminalStartedAt", number(status.started_at)),
            ("terminalExitCode", number(status.exit_code.into())),
            ("terminalDuration", Value::Number(status.duration)),
            ("awaitingInputSince", number(status.asked_at)),
            ("hasUnreadOutput", Value::Bool(status.unread)),
            ("gitBranch", text(&status.branch)),
            ("project", text(&status.project)),
            ("diffAdded", count(status.added)),
            ("diffRemoved", count(status.removed)),
        ]);
        core.dispatch(
            None,
            Ok(object(vec![
                ("action", string("tabs.runtime")),
                ("payload", payload),
            ])),
        );
        let title = title(status);
        let folder = status
            .folder
            .as_ref()
            .map(|folder| folder.to_string_lossy());
        let color = theme::css(session.screen().look.colors.background);
        let mut fields = vec![
            (Field::Title, Some(&*title)),
            (Field::Cwd, folder.as_deref()),
            (Field::PageColor, Some(&*color)),
        ];
        // The command typed for the user after a restart is still theirs to run.
        if !status.command.is_empty() {
            let long = status.pastes || now() - status.started_at >= RESUMED;
            let resumes = status.state == State::Busy && long;
            fields.push((Field::ResumeCommand, resumes.then_some(&*status.command)));
        }
        let id = session.id;
        let stale = core.with_tabs(|tabs| {
            let tab = tabs.node(id).and_then(Node::tab);
            tab.is_some_and(|tab| fields.iter().any(|&(field, value)| tab.get(field) != value))
        });
        if stale {
            core.edit_tabs(|tabs, _| tabs.update(id, &fields))?;
        }
        Ok(())
    }

    /// Tells what a terminal out of sight waits for, or that its long command ended.
    fn notify(
        self: &Rc<Self>,
        session: &Arc<Session>,
        before: &Status,
        status: &Status,
    ) -> Result<()> {
        let id = session.id;
        let seen = move |app: &Self| chrome::displaying(id).is_some() && !app.terminals.away.get();
        if before.asked_at > 0 && status.asked_at == 0 {
            let _ = outside().withdraw(&notification(id));
        }
        if before.asked_at == 0 && status.asked_at > 0 && !seen(self) {
            // A bell comes before the question is on the screen.
            let (app, session) = (Rc::downgrade(self), Arc::clone(session));
            WindowApp::after(Duration::from_millis(400), move || {
                if app.upgrade().is_some_and(|app| !seen(&app)) {
                    attention(&session);
                }
            })?;
        }
        let ended = matches!(status.state, State::Succeeded | State::Failed);
        let notifies = self
            .profiles
            .home
            .settings
            .get("terminalNotifyLongCommands", |v| v != Some("false"));
        if before.state == State::Busy
            && ended
            && status.duration >= LONG
            && notifies
            && !seen(self)
        {
            let took = duration(status.duration);
            let failed = status.state == State::Failed;
            let (heading, body) = if failed {
                let body = say("%@ failed with exit code %d after %@.");
                let body = body.replacen("%@", &status.command, 1);
                let body = body.replacen("%d", &status.exit_code.to_string(), 1);
                ("Command failed", body.replacen("%@", &took, 1))
            } else {
                let body = say("%@ finished in %@.").replacen("%@", &status.command, 1);
                ("Command finished", body.replacen("%@", &took, 1))
            };
            let _ = outside().notify(&Notification {
                id: &notification(id),
                title: &say(heading),
                body: &body,
                sound: true,
                ..Notification::default()
            });
        }
        Ok(())
    }

    /// Hands each window the terminals that run, when what it has of them changed.
    pub fn tell_activity(&self) {
        let running = self.terminals.running.borrow();
        if running.is_empty() && self.terminals.told.borrow().is_empty() {
            return;
        }
        let waiting = running.values().filter(|r| r.heard.asked_at > 0).count();
        let mut rows = Vec::new();
        for (&id, Running { heard, .. }) in &*running {
            let Some(profile) = self.profile_of(id) else {
                continue;
            };
            let node = |tabs: &Tabs| {
                let node = tabs.node(id)?;
                let title = node
                    .tab()?
                    .get(Field::CustomTitle)
                    .or_else(|| node.tab()?.get(Field::Title));
                Some((node.space, title.unwrap_or_default().to_owned()))
            };
            let Some((space, title)) = profile.core.with_tabs(node) else {
                continue;
            };
            let index = self.profiles.home.index();
            let name = index.space(space).map(|space| space.props.name.to_string());
            drop(index);
            let row = object(vec![
                ("tabId", string(&format_id(id))),
                ("title", string(&title)),
                ("command", string(&heard.command)),
                ("state", string(state(heard))),
                ("awaitingInputSince", number(heard.asked_at)),
                ("startedAt", number(heard.started_at)),
                ("exitCode", number(heard.exit_code.into())),
                ("duration", Value::Number(heard.duration)),
                ("gitBranch", string(&heard.branch)),
                ("spaceId", string(&format_id(space))),
                ("spaceName", string(&name.unwrap_or_default())),
            ]);
            rows.push((id, space, row));
        }
        drop(running);
        rows.sort_unstable_by_key(|&(id, ..)| id);
        if self.terminals.badge.replace(waiting) != waiting
            && let Some(runtime) = self.runtime()
        {
            runtime.set_badge(&if waiting > 0 {
                waiting.to_string()
            } else {
                String::new()
            });
        }
        let mut told = self.terminals.told.borrow_mut();
        let windows = self.windows();
        told.retain(|id, _| windows.iter().any(|window| window.id == *id));
        for window in windows.iter().filter(|window| window.ready.get()) {
            let shown = window.space();
            let visible = |space: Id| Some(space) == shown || !self.profiles.owns(space);
            let rows = rows.iter().filter(|(_, space, _)| visible(*space));
            let rows: Vec<_> = rows.map(|(_, _, row)| row.clone()).collect();
            if rows.is_empty() && !told.contains_key(&window.id) {
                continue;
            }
            let message = event("terminalActivity", vec![("terminals", Value::Array(rows))]);
            if told.get(&window.id) != Some(&message) {
                chrome::send(window.id, &message);
                told.insert(window.id, message);
            }
        }
    }

    /// Ends the shells whose tab is closed, their screen kept for who reopens it.
    pub fn end_terminals(&self) -> Result<()> {
        let mut ended = false;
        for session in self.terminals.sessions() {
            let id = session.id;
            if self.profile_of(id).is_some() {
                continue;
            }
            ended = true;
            self.terminals.running.borrow_mut().remove(&id);
            self.terminal_done(id);
            let _ = outside().withdraw(&notification(id));
            let exited = session.screen().status.state == State::Exited;
            // Those of a private space leave nothing: their tab is gone from every list that is saved.
            let private = |space: Id| self.profiles.owns(space);
            let returns = |tabs: &Tabs| {
                tabs.node(id).is_some_and(|node| !private(node.space))
                    || closed(tabs).any(|(_, _, tab, space, _)| tab == id && !private(space))
            };
            let mut profiles = self.profiles.opened().into_iter();
            let file = self.snapshot(id);
            if !exited && profiles.any(|profile| profile.core.with_tabs(returns)) {
                Self::save(&session, &file);
            } else {
                let _ = fs::remove_file(file);
            }
            if !exited {
                session.end();
            }
        }
        if ended {
            self.guard_input();
            self.keep_awake()?;
        }
        Ok(())
    }

    fn save(session: &Session, file: &Path) {
        let folder = file.parent().unwrap_or(file);
        let saved = fs::create_dir_all(folder).and_then(|()| session.save(file));
        if let Err(error) = saved {
            Host::alert(error);
        }
    }

    /// Keeps every screen for the next launch and ends the shells.
    pub fn close_terminals(&self) {
        for session in self.terminals.sessions() {
            let id = session.id;
            if let Some(profile) = self.profile_of(id)
                && !self.private(&profile.core, id)
            {
                let status = session.screen().status.clone();
                Self::keep(&profile.core, &session, &status).unwrap_or_else(Host::alert);
                let file = self.snapshot(id);
                Self::save(&session, &file);
                snapshots_expire(file.parent().unwrap_or(&file));
            }
            session.end();
        }
        self.terminals.running.take();
    }

    /// The tabs `ids` that may close: the user is asked about each terminal with a command that runs.
    pub fn may_close(&self, ids: Vec<Id>) -> Result<Vec<Id>> {
        let mut closing = Vec::with_capacity(ids.len());
        for id in ids {
            let running = self.terminals.get(id).and_then(|session| session.running());
            if let Some(command) = running {
                let why = if command.is_empty() {
                    say("A command is still running in it and will be stopped.")
                } else {
                    say("%@ is still running and will be stopped.").replace("%@", &command)
                };
                let title = say("Close this terminal?");
                if !outside().confirm(&title, &why, &say("Close"), &say("Cancel"))? {
                    continue;
                }
            }
            closing.push(id);
        }
        Ok(closing)
    }
}

/// Tells what the terminal's program asks, with the choices it gives.
fn attention(session: &Session) {
    let screen = session.screen();
    let status = screen.status.clone();
    drop(screen);
    if status.asked_at == 0 {
        return;
    }
    let prompt = prompt::Prompt::read(&session.lines());
    let (heading, told) = status.note.clone();
    let heading = if heading.is_empty() {
        title(&status)
    } else {
        heading
    };
    let asked = if !prompt.choices.is_empty() {
        prompt.question
    } else if told.is_empty() {
        prompt.lines.last().cloned().unwrap_or_default()
    } else {
        told
    };
    let asked = if asked.is_empty() {
        say("Waiting for your answer")
    } else {
        asked
    };
    let choices = &prompt.choices[..prompt.choices.len().min(3)];
    let lines = choices.iter().map(|(key, label)| format!("{key}. {label}"));
    let body: Vec<String> = std::iter::once(asked).chain(lines).collect();
    let reply = say("Reply");
    let choices = choices.iter().map(|(key, _)| NotificationButton {
        id: key,
        title: key,
        reply: None,
    });
    let mut buttons: Vec<_> = choices.collect();
    buttons.push(NotificationButton {
        id: "reply",
        title: &reply,
        reply: Some(""),
    });
    let _ = outside().notify(&Notification {
        id: &notification(session.id),
        title: &heading,
        body: &body.join("\n"),
        sound: true,
        buttons: &buttons,
        ..Notification::default()
    });
}

impl Host {
    /// The view of a tab that is not a web page's.
    pub(super) fn own_view(&self, id: Id) -> Result<Option<ViewHandle>> {
        let core = self.core();
        let tab = core.with_tabs(|tabs| {
            let known = matches!(kind(tabs, id), Some("terminal" | "changes")) && !tabs.locked(id);
            known.then(|| tabs.node(id)?.tab().cloned()).flatten()
        });
        let Some(tab) = tab else { return Ok(None) };
        if let Some(view) = page::any(id) {
            return Ok(Some(view));
        }
        let served = if tab.get(Field::Kind) == Some("changes") {
            let folder = tab.get(Field::Cwd).map(Path::new).and_then(git::root);
            let home = || self.app.terminals.user.borrow().home.clone();
            let folder = folder.map_or_else(home, Path::to_owned);
            Served::Changes(changes::Changes::new(
                id,
                folder,
                &self.app.profiles.home.settings,
                self.app.tint(id),
                false,
                None,
            ))
        } else {
            match self.app.terminal(&core, id, &tab) {
                Ok(session) => Served::Terminal(session),
                Err(error) => {
                    let why = say("Close the tab and try again.");
                    let _ = outside().alert(
                        &say("The terminal could not start."),
                        &format!("{why}\n{error}"),
                    );
                    return Ok(None);
                }
            }
        };
        let view = self
            .app
            .profiles
            .own_page(served, self.view_context(None)?.1)?;
        Ok(Some(page::attach(id, view)))
    }

    pub(super) fn active_kind(&self, wanted: &str) -> Option<Id> {
        let active = self.active()?;
        let same = self
            .core()
            .with_tabs(|tabs| kind(tabs, active) == Some(wanted));
        same.then_some(active)
    }

    /// The terminal of the window's tab.
    fn active_terminal(&self) -> Option<Arc<Session>> {
        self.app.terminals.get(self.active_kind("terminal")?)
    }

    /// Whether the window's tab is one of the app's own pages, which text is found and sized in.
    pub(super) fn own_page(&self) -> bool {
        ["terminal", "changes"]
            .iter()
            .any(|kind| self.active_kind(kind).is_some())
    }

    /// Whether the terminal of `id`, or the window's, keeps the machine awake until its command is done; None when it runs
    /// none.
    pub(super) fn until_done(&self, id: Option<Id>) -> Option<bool> {
        let terminals = &self.app.terminals;
        let named = id.map(|id| terminals.get(id));
        terminals.until_done(&*named.unwrap_or_else(|| self.active_terminal())?)
    }

    /// Whether the window's terminal is in a repository.
    pub(super) fn in_repository(&self) -> bool {
        let terminal = self.active_terminal();
        terminal.is_some_and(|session| !session.screen().status.branch.is_empty())
    }

    pub(super) fn terminals_wait(&self) -> bool {
        let running = self.app.terminals.running.borrow();
        running.values().any(|r| r.heard.asked_at > 0)
    }

    /// What the commands of a web page do in a tab of the app's own; false for the others.
    pub(super) fn own_page_action(&self, action: &str, payload: &Value<'_>) -> Result<bool> {
        // A conversation keeps its tab too.
        if action == "navigate" && self.active_kind("agent").is_some() {
            return self.command("createTab", payload).map(|()| true);
        }
        if !self.own_page() || self.peek.view().is_some() && action != "navigate" {
            return Ok(false);
        }
        let text = |key| payload.get(key).and_then(Value::as_str).unwrap_or_default();
        match action {
            // An address opens beside a terminal, never in its place.
            "navigate" => self.command("createTab", payload)?,
            "zoomIn" | "zoomOut" | "zoomReset" => {
                let settings = &self.app.profiles.home.settings;
                let size = settings.get("terminalFontSize", |size| size?.parse().ok());
                let size = size.unwrap_or(theme::SIZE);
                let size = match action {
                    "zoomIn" => (size + 1).min(32),
                    "zoomOut" => (size - 1).max(8),
                    _ => theme::SIZE,
                };
                let size = size.to_string();
                let change = [("key", "terminalFontSize"), ("value", &*size)];
                self.message("core", &tabs::message("setSetting", &change));
            }
            "findInPage" | "findNext" | "findPrevious" => {
                let Some(session) = self.active_terminal() else {
                    return Ok(false);
                };
                let query = (action == "findInPage").then(|| text("query").to_owned());
                let case = payload.get("caseSensitive").is_some_and(Value::truthy);
                let backward = action == "findPrevious";
                let window = self.id;
                // A long history takes a while to read.
                thread::spawn(move || {
                    let query = query.as_deref().map(|query| (query, case));
                    let (query, count, index) = session.find(query, backward);
                    let fields = vec![
                        ("query", string(&query)),
                        ("matchFound", Value::Bool(count > 0)),
                        ("matchCount", self::count(count)),
                        ("matchIndex", self::count(index + 1)),
                    ];
                    WindowApp::post(move || {
                        chrome::send(window, &event("findInPageResult", fields));
                    });
                });
            }
            "dismissFind" => return Ok(self.active_terminal().is_some()),
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Runs a command of terminals and changes; false for another.
    pub(super) fn terminal_action(&self, action: &str, payload: &Value<'_>) -> Result<bool> {
        let text = |key| payload.get(key).and_then(Value::as_str).unwrap_or_default();
        let tab = || parse_id(text("tabId"));
        match action {
            "newTerminal" => self.new_terminal(None, None)?,
            "newTerminalBeside" => self.new_terminal(None, Some(false))?,
            "newTerminalBelow" => self.new_terminal(None, Some(true))?,
            "runInTerminal" => {
                let split = payload.get("split").is_some_and(Value::truthy);
                // A split has its places already.
                let core = self.core();
                let active = self.active();
                let whole = active.is_some_and(|id| core.with_tabs(|t| t.split_of(id).is_none()));
                let command = Some(text("command").trim()).filter(|command| !command.is_empty());
                self.new_terminal(command, (split && whole).then_some(false))?;
            }
            "getTerminalOptions" => {
                let settings = Arc::clone(&self.app.profiles.home.settings);
                let terminal = self.active_terminal();
                let look = terminal.map(|session| session.screen().look.clone());
                let look = look.map_or((true, None), |look| (look.dark, look.tint));
                let fonts = self.app.runtime().map(|runtime| runtime.fonts(true));
                let window = self.id;
                thread::spawn(move || {
                    let fonts = fonts.unwrap_or_default();
                    let options = theme::options(&settings, &theme::home(), look, &fonts);
                    WindowApp::post(move || chrome::send(window, options.as_bytes()));
                });
            }
            "importTerminalTheme" => self.import_theme()?,
            "terminalCompletions" => self.complete(text("query")),
            "revealTerminal" => {
                if let Some(id) = tab() {
                    self.go_to_tab(id)?;
                }
            }
            "answerTerminal" => {
                if let Some(session) = tab().and_then(|id| self.app.terminals.get(id)) {
                    session.write(text("text").as_bytes().to_vec());
                }
            }
            "restoreClosedTerminal" => {
                let index = payload
                    .get("index")
                    .and_then(Value::as_i64)
                    .unwrap_or_default();
                self.restore_terminal(usize::try_from(index).unwrap_or(usize::MAX))?;
            }
            "getKeepAwakeState" | "keepAwakeUntilDone" | "letSleep" => {
                let named = tab().map(|id| self.app.terminals.get(id));
                self.awake_action(action, named.unwrap_or_else(|| self.active_terminal()))?;
            }
            "showNextWaitingTerminal" => self.next_waiting()?,
            "showChanges" => self.show_changes(tab(), None)?,
            "requestTabPreview" => {
                let session = |id| Some((id, self.app.terminals.get(id)?));
                let Some((id, session)) = tab().and_then(session) else {
                    return Ok(false);
                };
                let mut fields = vec![("tabId", string(&format_id(id)))];
                let mut prompt = prompt::Prompt::read(&session.lines());
                if session.screen().status.asked_at == 0 {
                    prompt.choices.clear();
                }
                fields.extend(prompt.fields());
                chrome::send(self.id, &event("tabPreviewReady", fields));
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Opens a terminal, in a split of the window's tab when `below` tells on which side, in the folder one is in.
    pub(super) fn new_terminal(&self, command: Option<&str>, below: Option<bool>) -> Result<()> {
        let settings = &self.app.profiles.home.settings;
        if settings.get("terminalEnabled", |on| on == Some("false")) {
            return Ok(());
        }
        let core = self.core();
        let active = self.active();
        let window = self.id;
        let id = core.edit_tabs(|tabs, now| {
            let Some(space) = tabs.shown_space(window) else {
                return Ok(None);
            };
            let from = active.and_then(|id| tabs.node(id)?.tab());
            let here = from.and_then(|tab| {
                if tab.get(Field::Kind) == Some("terminal") {
                    return tab.get(Field::Cwd).map(PathBuf::from);
                }
                let file = tab.get(Field::Url)?.strip_prefix("file://")?;
                let file = session::decoded(file);
                if file.is_dir() {
                    Some(file)
                } else {
                    file.parent().map(Path::to_owned)
                }
            });
            let folder = here.unwrap_or_else(|| self.app.terminals.user.borrow().home.clone());
            let title = command.map_or_else(|| label(&folder), str::to_owned);
            let mut tab = Tab::default();
            tab.set(Field::Kind, Some("terminal"));
            tab.set(Field::Cwd, folder.to_str());
            tab.set(Field::Title, Some(&title));
            let id = tabs.fresh_id();
            tabs.create_tab(space, id, tab, Section::Unpinned, None, now)?;
            if let Some((target, below)) = active.zip(below) {
                let room = tabs
                    .split_of(target)
                    .is_none_or(|(_, _, ids)| ids.len() < MAX_PANES);
                if room {
                    tabs.split(id, target, below, false, tabs.fresh_id(), now)?;
                }
            }
            tabs.activate(window, space, id, now)?;
            Ok(Some(id))
        })?;
        let Some(id) = id else { return Ok(()) };
        if let Some(command) = command {
            self.app
                .terminals
                .commands
                .borrow_mut()
                .insert(id, command.to_owned());
        }
        self.show()
    }

    fn complete(&self, query: &str) {
        let mut known = self.app.terminals.completions.borrow_mut();
        let completions = known.get_or_insert_with(|| {
            Arc::new(Mutex::new(Completions::new(
                &self.app.terminals.user.borrow(),
            )))
        });
        let completions = Arc::clone(completions);
        drop(known);
        let (window, query) = (self.id, query.to_owned());
        thread::spawn(move || {
            let mut known = completions.lock().unwrap_or_else(PoisonError::into_inner);
            let found = known.find(&query);
            drop(known);
            WindowApp::post(move || {
                let window = app().and_then(|app| {
                    let mut windows = app.windows().into_iter();
                    windows.find(|known| known.id == window)
                });
                if let Some(window) = window {
                    window.show_completions(&query, found);
                }
            });
        });
    }

    fn show_completions(&self, query: &str, found: Vec<(String, bool)>) {
        let row = |(command, past): (String, bool)| {
            let source = if past { "history" } else { "command" };
            object(vec![
                ("command", string(&command)),
                ("source", string(source)),
            ])
        };
        let mut fields = vec![
            ("query", string(query)),
            ("items", Value::Array(found.into_iter().map(row).collect())),
        ];
        // The interface filters the lists itself, and asks for them with an empty query.
        if query.is_empty() {
            let told = self.app.terminals.told.borrow();
            let running = told.get(&self.id).and_then(|told| json::parse(told).ok());
            let running =
                running.and_then(|told| Some(told.get("terminals")?.clone().into_owned()));
            drop(told);
            fields.push(("terminals", running.unwrap_or(Value::Array(Vec::new()))));
            fields.push(("closedTerminals", self.closed_terminals()));
        }
        chrome::send(self.id, &event("terminalCompletionResults", fields));
    }

    /// The closed terminals, numbered as `restoreClosedTerminal` counts them: those of another private space keep their
    /// number, unnamed.
    fn closed_terminals(&self) -> Value<'static> {
        let core = self.core();
        let shown = self.space();
        let mut rows = Vec::new();
        core.with_tabs(|tabs| {
            for (index, (_, at, id, space, tab)) in closed(tabs).enumerate() {
                if self.app.profiles.owns(space) && Some(space) != shown {
                    continue;
                }
                let text = |field| string(tab.get(field).unwrap_or_default());
                let folder = label(&tab.get(Field::Cwd).map_or_else(theme::home, PathBuf::from));
                let name = tabs.space(space).map(|space| space.props.name.to_string());
                rows.push(object(vec![
                    ("index", count(index)),
                    ("title", text(Field::Title)),
                    ("resumeCommand", text(Field::ResumeCommand)),
                    ("gitBranch", text(Field::GitBranch)),
                    ("folder", string(&folder)),
                    ("closedAt", number(at)),
                    ("hasScreen", Value::Bool(self.app.snapshot(id).exists())),
                    ("spaceName", string(&name.unwrap_or_default())),
                ]));
            }
        });
        Value::Array(rows)
    }

    fn restore_terminal(&self, index: usize) -> Result<()> {
        let core = self.core();
        let space = self.space();
        let entry = core.with_tabs(|tabs| closed(tabs).nth(index).map(|(entry, ..)| entry));
        let Some(entry) = entry else { return Ok(()) };
        let placed = core.edit_tabs(|tabs, now| tabs.reopen(entry, space, None, now))?;
        placed.first().map_or(Ok(()), |tab| self.go_to_tab(tab.id))
    }

    /// The terminals that run, as the interface lists them, then what gives the machine its sleep back.
    pub(super) fn terminals_menu(&self) -> Vec<MenuItem> {
        let told = self.app.terminals.told.borrow();
        let told = told.get(&self.id).and_then(|told| json::parse(told).ok());
        let rows = told
            .as_ref()
            .and_then(|told| told.get("terminals")?.as_array());
        let row = |row: &Value<'_>| {
            let text = |key| row.get(key).and_then(Value::as_str);
            let reveal = tabs::message("revealTerminal", &[("tabId", text("tabId")?)]);
            Some(tabs::item(text("title")?, reveal))
        };
        let mut menu: Vec<_> = rows.unwrap_or_default().iter().filter_map(row).collect();
        if self.app.terminals.holds_awake() {
            let sleep = tabs::item(&say("Let sleep"), "letSleep".into());
            menu.extend([MenuItem::Separator, sleep]);
        }
        menu
    }

    /// Goes to the terminal that waits the longest, then to the next one at each press.
    fn next_waiting(&self) -> Result<()> {
        let running = self.app.terminals.running.borrow();
        let waiting = running.iter().filter(|(_, r)| r.heard.asked_at > 0);
        let mut waiting: Vec<_> = waiting.map(|(&id, r)| (r.heard.asked_at, id)).collect();
        drop(running);
        waiting.sort_unstable();
        let visited = self
            .app
            .terminals
            .visited
            .get()
            .filter(|&id| self.active() == Some(id));
        let at = waiting.iter().position(|&(_, id)| Some(id) == visited);
        let next = at.map_or(0, |at| (at + 1) % waiting.len());
        if let Some(&(_, id)) = waiting.get(next) {
            self.app.terminals.visited.set(Some(id));
            self.go_to_tab(id)?;
        }
        Ok(())
    }

    fn import_theme(&self) -> Result<()> {
        let chosen = outside().open_file(&FileDialogOptions {
            can_choose_files: true,
            ..FileDialogOptions::default()
        })?;
        let Some(file) = chosen.first() else {
            return Ok(());
        };
        let id = self.core().with_tabs(|tabs| format_id(tabs.fresh_id()));
        let Some(theme) = theme::Theme::import(file, &format!("custom:{id}")) else {
            let why = say(
                "Lilo reads iTerm2 color presets, VS Code color themes and Ghostty theme files.",
            );
            outside().alert(&say("This file is not a theme Lilo can read."), &why)?;
            return Ok(());
        };
        theme::add(&self.app.profiles.home.settings, theme);
        self.app.restyle_terminals();
        self.message("core", r#"{"action":"getSettings"}"#);
        self.command("getTerminalOptions", &Value::Null)
    }

    /// What the page of a terminal asks of its window.
    fn terminal_page_action(&self, session: &Arc<Session>, ask: &Value<'_>) -> Result<()> {
        let text = |key| ask.get(key).and_then(Value::as_str).unwrap_or_default();
        match text("action") {
            "open" => {
                let url = text("url");
                if let Some(path) = url.strip_prefix("file://") {
                    // Shown and never opened: a program must not run by a click on what another printed.
                    outside().reveal(&session::decoded(path))?;
                } else if url.starts_with("mailto:") {
                    Shell::open_external(url)?;
                } else {
                    let payload = object(vec![("url", string(url))]);
                    self.run("peekURL", &payload)?;
                }
            }
            "copyAll" => outside().copy(&tabs::plain(&session.text()))?,
            "menu" => {
                let point = |key| ask.get(key).and_then(Value::as_f64).unwrap_or_default();
                let at = WindowApp::flip(Rect::new(point("x"), point("y"), 0., 0.))?;
                let frame = self.window.frame();
                let (_, height) = self.window.content_size();
                let (x, y) = (at.x - frame.x, height - (at.y - frame.y));
                let (copied, all) = (text("text"), ask.get("all").is_some_and(Value::truthy));
                let items = context_menu(all || !copied.is_empty());
                match outside().popup_menu(&self.window, &items, x, y)?.as_deref() {
                    Some("copy") if all => outside().copy(&tabs::plain(&session.text()))?,
                    Some("copy") => outside().copy(&tabs::plain(copied))?,
                    Some("paste") => {
                        let items = outside().paste()?;
                        let plain = items.iter().find(|(kind, ..)| kind == "text/plain");
                        let pasted = plain.map(|(_, bytes, _)| String::from_utf8_lossy(bytes));
                        session.insert(&pasted.unwrap_or_default());
                    }
                    Some("selectAll") => session.ask(r#"{"all":true}"#.into()),
                    // The shell clears its own screen, and draws its prompt again.
                    Some("clear") => session.write(vec![0x0c]),
                    _ => {}
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl super::Browser {
    /// Runs terminals with `shell` in `home`, not with the user's own.
    pub fn terminals_in(&self, shell: &Path, home: &Path) {
        let (shell, home) = (shell.to_owned(), home.to_owned());
        self.app.terminals.user.replace(User { shell, home });
        self.app.terminals.completions.take();
    }

    /// The text of the terminal in a tab.
    pub fn terminal_text(&self, id: Id) -> Option<String> {
        Some(self.app.terminals.get(id)?.text())
    }
}

fn context_menu(selected: bool) -> Vec<MenuItem> {
    let mut copy = tabs::item(&say("Copy"), "copy".into());
    if let MenuItem::Item { enabled, .. } = &mut copy {
        *enabled = selected;
    }
    let item = |title, command: &str| tabs::item(&say(title), command.into());
    vec![
        copy,
        item("Paste", "paste"),
        item("Select All", "selectAll"),
        MenuItem::Separator,
        item("Clear Screen", "clear"),
    ]
}
