//! What the user is asked before an agent comes in, takes one of their profiles or acts for them. The agent's thread
//! waits; the question shows under the address bar.
use super::{App, Host, Id, office::Office, on_main, post, say};
use lilo_core::{
    agents::{
        ToolError, display_name, permissions,
        server::{Action, Call, Session, secret},
        value::{self, Json},
    },
    chrome, object,
    outside::outside,
};
use std::{
    sync::{atomic::Ordering, mpsc},
    time::Duration,
};
use stitch_sdk::window::{Attention, Notification};

/// Starts the identifier of the notification of a question no window shows.
pub(crate) const NOTIFICATION: &str = "lilo.agent.consent.";
/// Long enough to come back to the computer: the client is told of the wait meanwhile.
pub(super) const CONNECTION: Duration = Duration::from_mins(10);
pub(super) const PROFILE: Duration = Duration::from_mins(2);
/// Inside a tool call's own deadline, so that its agent learns the user is needed.
const ACTION: Duration = Duration::from_secs(45);

pub(super) struct Question {
    pub id: String,
    pub session: u64,
    pub event: String,
    /// The tab of a question about a page: only the window with it asks.
    tab: Option<Id>,
    answer: mpsc::Sender<bool>,
    /// The Dock's icon asks for the user until the question goes.
    attention: Option<Attention>,
}

impl Question {
    pub fn shows_in(&self, host: &Host) -> bool {
        let holder = self.tab.and_then(chrome::displaying);
        holder.is_none_or(|holder| holder == host.id)
    }

    fn close(&self) {
        let closed = object! { "event" => "permissionRequestClosed", "requestId" => &self.id };
        chrome::broadcast(value::text(&closed).as_bytes());
        let _ = outside().withdraw(&format!("{NOTIFICATION}{}", self.id));
    }
}

impl App {
    pub(super) fn answer_agent(&self, id: &str, granted: bool) -> bool {
        let mut questions = self.agents.questions.borrow_mut();
        let Some(at) = questions.iter().position(|question| question.id == id) else {
            return false;
        };
        let question = questions.remove(at);
        drop(questions);
        question.close();
        self.question_changed(question.session);
        question.answer.send(granted).is_ok()
    }

    /// Takes back the questions `which` picks: whoever waits on them hears no answer.
    pub(super) fn withdraw(&self, which: impl Fn(&Question) -> bool) {
        let mut questions = self.agents.questions.borrow_mut();
        let gone: Vec<_> = questions
            .extract_if(.., |question| which(question))
            .collect();
        drop(questions);
        for question in &gone {
            question.close();
            self.question_changed(question.session);
        }
    }

    /// The row of the conversation whose agent asks turns amber, or back.
    fn question_changed(&self, session: u64) {
        let conversation = self.agents.with(session, |member| member.conversation());
        if let Some(tab) = conversation.flatten() {
            self.follow_conversation(tab);
        }
    }
}

/// The error of an agent whose question got no yes.
pub(super) fn unanswered(limit: Duration) -> ToolError {
    ToolError {
        message: format!(
            "The user did not answer within {} s, so the question was withdrawn: call the tool again once to ask again; if it expires again, stop and tell the user what is waiting",
            limit.as_secs()
        ),
        code: Some("needs_user"),
        consent: Some("expired"),
    }
}

pub(super) fn declined(what: &str) -> ToolError {
    ToolError {
        message: format!(
            "The user declined {what}: do not try again, report that it was declined and ask what to do instead"
        ),
        code: Some("needs_user"),
        consent: Some("denied"),
    }
}

/// Asks in every window, or in the one with `tab`, and waits `limit` at most.
pub(super) fn ask(
    session: &Session,
    profile: &str,
    action: Json,
    tab: Option<Id>,
    limit: Duration,
) -> Option<bool> {
    let id = secret();
    let (event, number) = {
        let info = session.info();
        let event = object! {
            "event" => "agentControlRequested", "requestId" => &id,
            "clientName" => display_name(&info.client), "executable" => &info.executable,
            "profileName" => profile, "action" => action,
        };
        drop(info);
        (value::text(&event), session.id)
    };
    let client = display_name(&session.info().client);
    let (answer, answered) = mpsc::channel();
    let asked = id.clone();
    post(move |app| {
        let mut question = Question {
            id: asked,
            session: number,
            event,
            tab,
            answer,
            attention: None,
        };
        for window in app.windows() {
            if question.shows_in(&window) {
                chrome::send(window.id, question.event.as_bytes());
            }
        }
        // Lock screens show notifications: this one names the agent alone.
        if app.in_background() {
            let id = format!("{NOTIFICATION}{}", question.id);
            let waits = say("Waiting for your answer");
            let _ = outside().notify(&Notification {
                id: &id,
                title: &client,
                body: &waits,
                sound: true,
                ..Notification::default()
            });
        } else {
            question.attention = app.runtime().map(|runtime| runtime.request_attention());
        }
        app.agents.questions.borrow_mut().push(question);
        app.question_changed(number);
    });
    let answer = answered.recv_timeout(limit);
    if answer.is_err() {
        post(move |app| app.withdraw(|question| question.id == id));
    }
    answer.ok()
}

impl Office {
    /// Asks before `action` unless the user's settings allow it, a file sent to a site always.
    pub(super) fn consent(&self, call: &Call, action: &Action) -> Result<bool, ToolError> {
        let number = call.tab();
        let shown = on_main(move |app| {
            let tab = app.agents.numbered(number?)?;
            let state = lilo_core::page::view(tab)?.state().ok()?;
            let site = lilo_store::import::host(state.url()).unwrap_or_default();
            Some((tab, site, state.title().to_owned()))
        });
        let (tab, site, title) = shown.flatten().unwrap_or_default();
        let client = call.session.info().client.clone();
        let upload = action.kind == "upload";
        if !upload && !permissions::asks(&self.settings, &client, &site, action.sensitive) {
            return Ok(false);
        }
        let asked = object! {
            "kind" => action.kind, "label" => &action.label, "site" => &site, "tab" => title,
        };
        let session = call.session.id;
        let waits = |waiting| {
            call.waiting.store(waiting, Ordering::Release);
            post(move |app| app.agent_changed(session));
        };
        waits(true);
        let answer = ask(&call.session, "", asked, Some(tab), ACTION);
        waits(false);
        let label = &action.label;
        match answer {
            Some(true) => Ok(true),
            None => Err(unanswered(ACTION)),
            Some(false) => Err(declined(&match action.kind {
                "enter" => format!("pressing Enter to submit \"{label}\" on {site}"),
                "fetch" => format!("sending \"{label}\" on {site}"),
                "upload" => format!("uploading {label} to {site}"),
                _ => format!("clicking \"{label}\" on {site}"),
            })),
        }
    }
}
