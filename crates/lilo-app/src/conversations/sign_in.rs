//! Sign-ins agents run on a terminal: one no tab shows, whose screen the conversation draws, or a terminal tab.
use super::{App, For, Host, Id, Rc, post};
use crate::terminal::{
    prompt::Prompt,
    session::{Launch, Session, State},
};
use lilo_core::{agents::value::Json, conversations::shell_line};
use std::{
    path::PathBuf,
    process::Command,
    sync::{Arc, PoisonError},
    time::Duration,
};
use stitch_sdk::pty::PtySize;

/// Wide enough for a sign-in link to stay on one line.
const SIZE: PtySize = PtySize {
    cols: 400,
    rows: 50,
    width: 0,
    height: 0,
};
/// A screen is read once per burst of output.
const BURST: Duration = Duration::from_millis(100);

impl App {
    pub(super) fn sign_in(
        self: &Rc<Self>,
        host: &Arc<Host>,
        who: &For,
        command: &[String],
        folder: PathBuf,
        hidden: bool,
    ) {
        let started = match who {
            For::Conversation(tab) if hidden => self.sign_in_hidden(*tab, command, folder),
            _ => self.sign_in_tab(who, command),
        };
        if started.is_none() {
            host.terminal_failed(who);
        }
    }

    fn sign_in_tab(&self, who: &For, command: &[String]) -> Option<()> {
        let front = self.front()?;
        let before = front.active();
        let line = shell_line(command);
        front.new_terminal(Some(&line), None).ok()?;
        let tab = front.active_kind("terminal");
        let tab = tab.filter(|_| tab != before)?;
        let mut terminals = self.conversations.terminals.borrow_mut();
        terminals.insert(tab, who.clone());
        Some(())
    }

    /// The command of a terminal tab ended, or the tab closed: a sign-in that ran there is done.
    pub fn terminal_done(&self, tab: Id) {
        let who = self.conversations.terminals.borrow_mut().remove(&tab);
        if let (Some(who), Some(host)) = (who, self.conversations.host()) {
            host.terminal_ended(&who);
        }
    }

    fn sign_in_hidden(&self, tab: Id, command: &[String], folder: PathBuf) -> Option<()> {
        let (program, arguments) = command.split_first()?;
        let mut command = Command::new(program);
        command.args(arguments).env("TERM", "xterm-256color");
        let launch = Launch {
            folder,
            ..Launch::default()
        };
        let settings = Arc::clone(&self.profiles.home.settings);
        let session = Session::run(tab, command, String::new(), launch, settings).ok()?;
        session.resize(SIZE);
        let hidden = &self.conversations.hidden;
        let old = hidden.borrow_mut().insert(tab, Arc::clone(&session));
        if let Some(old) = old {
            old.end();
        }
        let named = std::thread::Builder::new().name("sign-in".to_owned());
        named.spawn(move || watch(tab, &session)).ok().map(drop)
    }

    /// Types an answer given in the conversation: a menu's key, or a line that ends with Return.
    pub(super) fn answer_sign_in(&self, tab: Id, text: &str) {
        if let Some(session) = self.conversations.hidden.borrow().get(&tab) {
            session.write(text.as_bytes().to_vec());
        }
    }
}

/// Reads the screen each time it changes, until the program ends.
fn watch(tab: Id, session: &Arc<Session>) {
    let mut seen = 0;
    loop {
        let news = session.stirred.wait_while(
            session.news.lock().unwrap_or_else(PoisonError::into_inner),
            |news| news.seq == seen,
        );
        seen = news.unwrap_or_else(PoisonError::into_inner).seq;
        let over = session.screen().status.state == State::Exited;
        if !over {
            std::thread::sleep(BURST);
        }
        let read = Prompt::read(&session.lines()).fields().into_iter();
        let screen = read.map(|(key, value)| (key.into(), value)).collect();
        let session = Arc::clone(session);
        post(move |app| app.follow_sign_in(tab, &session, over, Json::Object(screen)));
        if over {
            return;
        }
    }
}

impl App {
    /// The screen of a hidden sign-in changed, or its program ended; one hung up tells no more.
    fn follow_sign_in(&self, tab: Id, session: &Arc<Session>, over: bool, screen: Json) {
        let Some(host) = self.conversations.host() else {
            return;
        };
        let mut hidden = self.conversations.hidden.borrow_mut();
        let known = hidden.get(&tab);
        if !known.is_some_and(|known| Arc::ptr_eq(known, session)) {
            return;
        }
        if over {
            hidden.remove(&tab);
            drop(hidden);
            host.terminal_ended(&For::Conversation(tab));
        } else {
            host.sign_in_screen(tab, screen);
        }
    }
}
