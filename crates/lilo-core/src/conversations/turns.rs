//! A conversation's turns: prompts go to the agent, what it sends comes to the thread.
use super::{
    COUNT, Conversation, Host, Later, News, Question, SAVE, State, Talk,
    acp::{AUTH, Connection, Incoming, Trouble},
    checkpoints, handoff, sign_in_url, spawn,
    start::at,
    thread::{changes_files, content, kind, parent_tool},
};
use crate::{
    agents::{
        server::secret,
        tools,
        value::{Json, set, string},
    },
    object,
};
use lilo_store::tabs::Id;
use std::sync::Arc;
use stitch_sdk::json::Value;

impl Host {
    /// Shows a prompt in the thread the moment it is sent, before its attachments are read: [`Self::send`] follows with
    /// them. False for a conversation that is gone.
    pub fn announce(self: &Arc<Self>, tab: Id, text: &str, chips: Vec<Json>) -> bool {
        let Some(conversation) = self.find(tab) else {
            return false;
        };
        let mut talk = conversation.talk();
        self.read_back(&conversation, &mut talk);
        // Timed, so that a thread read back later still says how long each turn took.
        let prompt = object! {
            "sessionUpdate" => "lilo_user", "text" => text, "context" => chips, "at" => at(),
        };
        self.push(&conversation, &mut talk, prompt);
        if talk.state != State::Busy {
            self.enter(&conversation, &mut talk, State::Starting);
        }
        drop(talk);
        true
    }

    /// Whether the flows' skill goes with this prompt, the first one.
    pub fn takes_skill(&self, tab: Id) -> bool {
        self.find(tab)
            .is_some_and(|conversation| !std::mem::replace(&mut conversation.talk().skilled, true))
    }

    /// Sends a prompt [`Self::announce`] showed, or queues it behind the running turn; `interrupt` stops that one first.
    pub fn send(self: &Arc<Self>, tab: Id, blocks: Vec<Json>, interrupt: bool) {
        let Some(conversation) = self.find(tab) else {
            return;
        };
        let mut talk = conversation.talk();
        // A prompt a sign-in holds is busy with no turn running: the new one takes its place.
        let held = talk.held.take().is_some();
        talk.thread.checkpoints.push(None);
        if talk.signing_in {
            talk.held = Some(blocks);
            return;
        }
        let checkpoint = talk.thread.checkpoints.len() - 1;
        if talk.state != State::Busy || held {
            return self.open_turn(&conversation, &mut talk, blocks, checkpoint);
        }
        if interrupt {
            talk.queue.push_front((blocks, checkpoint));
            drop(talk);
            return self.cancel(tab);
        }
        talk.queue.push_back((blocks, checkpoint));
        self.push_queue(&conversation, &mut talk);
        drop(talk);
    }

    fn push_queue(&self, conversation: &Conversation, talk: &mut Talk) {
        let count = talk.queue.len();
        let update = object! { "sessionUpdate" => "lilo_queued", "count" => count };
        self.push(conversation, talk, update);
    }

    /// Opens the turn at once, so that a prompt sent before its thread runs waits behind it.
    fn open_turn(
        self: &Arc<Self>,
        conversation: &Arc<Conversation>,
        talk: &mut Talk,
        blocks: Vec<Json>,
        checkpoint: usize,
    ) {
        talk.turn = true;
        self.enter(conversation, talk, State::Busy);
        let (host, conversation) = (Arc::clone(self), Arc::clone(conversation));
        spawn(move || host.run(&conversation, blocks, Some(checkpoint)));
    }

    /// Runs one prompt, waiting for the agent. The one a sign-in held has its `checkpoint` already.
    pub(super) fn run(
        self: &Arc<Self>,
        conversation: &Arc<Conversation>,
        blocks: Vec<Json>,
        checkpoint: Option<usize>,
    ) {
        let mut talk = conversation.talk();
        talk.error = None;
        talk.cancelling = false;
        talk.turn = true;
        talk.prompts += 1;
        let prompt = talk.prompts;
        self.enter(conversation, &mut talk, State::Busy);
        drop(talk);
        if let Some(checkpoint) = checkpoint {
            self.keep_checkpoint(conversation, checkpoint);
        }
        let ended = self.prompt(conversation, &blocks);
        let mut talk = conversation.talk();
        if talk.prompts != prompt {
            // The idle state that ended this turn came first, and the next prompt runs.
            return;
        }
        match ended {
            Ok(None) | Err(Trouble::Closed) => {}
            Ok(Some(reason)) => self.end_turn(conversation, &mut talk, &reason),
            Err(Trouble::SigningIn) => {
                talk.turn = false;
                talk.held = Some(blocks);
                talk.queue.clear();
            }
            // Some agents answer a prompt that was stopped with an error.
            Err(_) if talk.cancelling => self.end_turn(conversation, &mut talk, "cancelled"),
            Err(trouble) => {
                talk.offered = false;
                let refused = matches!(trouble, Trouble::Refused { code: AUTH, .. });
                if refused && !talk.can.methods.is_empty() {
                    talk.held = Some(blocks);
                    let methods = talk.can.methods.iter().map(|method| {
                        let text = |key| string(method, key);
                        object! {
                            "id" => text("id").unwrap_or_default(), "name" => text("name").unwrap_or_default(),
                            "description" => text("description"),
                        }
                    });
                    let methods: Vec<_> = methods.collect();
                    let update = object! { "sessionUpdate" => "lilo_auth", "methods" => methods };
                    self.push(conversation, &mut talk, update);
                }
                self.fail_turn(conversation, &mut talk, self.words(&trouble));
            }
        }
        drop(talk);
    }

    /// Keeps the project's files as the turn starts, without holding the prompt back.
    fn keep_checkpoint(self: &Arc<Self>, conversation: &Arc<Conversation>, checkpoint: usize) {
        let (host, conversation) = (Arc::clone(self), Arc::clone(conversation));
        spawn(move || {
            let folder = conversation.talk().folder.clone();
            let tree = checkpoints::snapshot(&folder);
            let mut talk = conversation.talk();
            if let (Some(tree), Some(place)) = (tree, talk.thread.checkpoints.get_mut(checkpoint)) {
                *place = Some(tree);
                let update =
                    object! { "sessionUpdate" => "lilo_checkpoint", "index" => checkpoint };
                host.push(&conversation, &mut talk, update);
            }
            drop(talk);
            // A crash in the middle of the turn keeps the prompt and its checkpoint.
            host.save(&conversation);
        });
    }

    /// Why the turn stopped; none from an agent whose idle state tells it.
    fn prompt(
        self: &Arc<Self>,
        conversation: &Arc<Conversation>,
        blocks: &[Json],
    ) -> Result<Option<String>, Trouble> {
        self.start(conversation)?;
        let mut talk = conversation.talk();
        self.enter(conversation, &mut talk, State::Busy);
        let (Some(connection), Some(session)) = (talk.connection.clone(), talk.session.clone())
        else {
            return Err(Trouble::Closed);
        };
        // Only now does Lilo know whether the agent takes images.
        let images = talk.can.images;
        let mut content = blocks.to_vec();
        content.retain(|block| images || string(block, "type") != Some("image"));
        if let Some(handoff) = &talk.handoff {
            content.insert(0, object! { "type" => "text", "text" => handoff });
        }
        drop(talk);
        let params = object! { "sessionId" => session, "prompt" => content };
        let answer = self.signed_in(conversation, &connection, || {
            connection.request("session/prompt", params.clone())
        })?;
        let mut talk = conversation.talk();
        talk.handoff = None;
        talk.offered = false;
        let second = talk.can.version >= 2;
        drop(talk);
        let reason = string(&answer, "stopReason").unwrap_or("end_turn");
        Ok((!second).then(|| reason.to_owned()))
    }

    /// Closes the running turn, then sends the next prompt that waits; one already closed is left alone.
    fn end_turn(self: &Arc<Self>, conversation: &Arc<Conversation>, talk: &mut Talk, reason: &str) {
        if !std::mem::take(&mut talk.turn) {
            return;
        }
        let update =
            object! { "sessionUpdate" => "lilo_turn_end", "stopReason" => reason, "at" => at() };
        self.push(conversation, talk, update);
        self.save_soon(conversation);
        self.count_soon(conversation.tab, talk, COUNT);
        if let Some((blocks, checkpoint)) = talk.queue.pop_front() {
            self.push_queue(conversation, talk);
            return self.open_turn(conversation, talk, blocks, checkpoint);
        }
        self.enter(conversation, talk, State::Idle);
        self.rest(conversation, talk);
        self.tell(News::Done(
            conversation.tab,
            last_reply(&talk.thread.entries),
        ));
    }

    fn fail_turn(
        self: &Arc<Self>,
        conversation: &Arc<Conversation>,
        talk: &mut Talk,
        error: String,
    ) {
        talk.turn = false;
        talk.queue.clear();
        self.fail(conversation, talk, error);
        self.save_soon(conversation);
    }

    /// The agent's own turns, those it starts by itself included, and the work it leaves running.
    fn state_changed(
        self: &Arc<Self>,
        conversation: &Arc<Conversation>,
        talk: &mut Talk,
        update: &Json,
    ) {
        let background = update.get("background").and_then(Value::as_array);
        talk.background = background.map_or(0, <[_]>::len);
        match string(update, "state") {
            Some("running" | "requires_action") if !talk.turn => {
                talk.error = None;
                talk.cancelling = false;
                talk.turn = true;
                self.enter(conversation, talk, State::Busy);
            }
            Some("idle") if talk.turn => {
                let reason = string(update, "stopReason").unwrap_or("end_turn");
                if talk.cancelling {
                    self.end_turn(conversation, talk, "cancelled");
                } else if reason == "error" {
                    let error = update
                        .get("error")
                        .and_then(|error| string(error, "message"));
                    let error = error.map(str::to_owned);
                    let error = error.unwrap_or_else(|| self.say("The agent stopped."));
                    self.fail_turn(conversation, talk, error);
                } else {
                    self.end_turn(conversation, talk, reason);
                }
            }
            Some("idle") if talk.state == State::Idle => self.rest(conversation, talk),
            _ => {}
        }
    }

    /// Stops the running turn: what the agent asks goes unanswered, and its calls to Lilo end.
    pub fn cancel(self: &Arc<Self>, tab: Id) {
        let Some(conversation) = self.find(tab) else {
            return;
        };
        let mut talk = conversation.talk();
        if talk.state == State::Busy && talk.held.take().is_some() {
            self.hang_up(tab, &mut talk);
            let update = object! {
                "sessionUpdate" => "lilo_turn_end", "stopReason" => "cancelled", "at" => at(),
            };
            self.push(&conversation, &mut talk, update);
            self.enter(&conversation, &mut talk, State::Idle);
            return;
        }
        let Some(session) = talk.session.clone() else {
            return;
        };
        // Newest first, so that settling them never offers the next one.
        while let Some(question) = talk.questions.last() {
            let answer = if question.elicits() {
                object! { "action" => "cancel" }
            } else {
                object! { "outcome" => object! { "outcome" => "cancelled" } }
            };
            let request = question.request.clone();
            self.settle(&conversation, &mut talk, &request, None, &answer);
        }
        talk.cancelling = true;
        if let Some(connection) = &talk.connection {
            connection.notify("session/cancel", object! { "sessionId" => session });
        }
        drop(talk);
        self.tell(News::Stopped(tab));
    }

    /// Hands the conversation to another agent between turns: its thread, checkpoints and project stay, and the new
    /// agent opens a session with the next prompt, told of the thread by a summary.
    pub fn switch_agent(self: &Arc<Self>, tab: Id, agent: &str) {
        let Some(conversation) = self.find(tab) else {
            return;
        };
        if self.catalog.agent(agent).is_none() {
            return;
        }
        // One that starts would come back over the new one.
        let Ok(starting) = conversation.starting.try_lock() else {
            return;
        };
        let mut talk = conversation.talk();
        if talk.agent == agent || talk.turn || talk.state == State::Busy {
            return;
        }
        self.clock.cancel(tab, Later::Stop);
        if let Some(connection) = talk.connection.take() {
            connection.end();
        }
        self.hang_up(tab, &mut talk);
        self.forget_questions(&conversation, &mut talk);
        // Switched twice before a prompt, the first summary holds: the thread has not changed since.
        if talk.handoff.is_none() {
            let from = self.catalog.agent(&talk.agent).map(|agent| agent.name);
            talk.handoff = handoff::summary(&talk.thread.entries, from.as_deref());
        }
        agent.clone_into(&mut talk.agent);
        talk.opened = false;
        talk.session = None;
        talk.can = super::Abilities::default();
        talk.held = None;
        talk.offered = false;
        talk.skilled = false;
        talk.error = None;
        talk.thread.forget_commands();
        let told = talk.handoff.is_some();
        let update =
            object! { "sessionUpdate" => "lilo_agent", "agentId" => agent, "handoff" => told };
        self.push(&conversation, &mut talk, update);
        self.enter(&conversation, &mut talk, State::Idle);
        drop(talk);
        drop(starting);
        self.save_soon(&conversation);
        self.tell(News::Changed(tab));
    }

    /// What an agent sends, on its reader's thread.
    pub(super) fn receive(
        self: &Arc<Self>,
        conversation: &Arc<Conversation>,
        connection: &Arc<Connection>,
        message: Incoming,
    ) {
        let mut talk = conversation.talk();
        if !talk
            .connection
            .as_ref()
            .is_some_and(|known| Arc::ptr_eq(known, connection))
        {
            return;
        }
        match message {
            Incoming::Notice { method, params } if method == "$/cancel_request" => {
                // The agent no longer waits for this answer.
                let id = params.get("requestId");
                let question = talk
                    .questions
                    .iter()
                    .find(|question| Some(&question.id) == id);
                if let Some(request) = question.map(|question| question.request.clone()) {
                    self.resolve(conversation, &mut talk, &request, None, None);
                }
            }
            Incoming::Notice { method, params } if method == "session/update" => {
                self.update(conversation, &mut talk, &params);
            }
            Incoming::Notice { .. } => {}
            Incoming::Request { id, method, params }
                if method == "session/request_permission" || method == "elicitation/create" =>
            {
                self.asked(conversation, &mut talk, connection, id, params);
            }
            // Lilo offers neither files nor terminals: the agent uses its own.
            Incoming::Request { id, method, .. } => connection.refuse(&id, &method),
        }
        drop(talk);
    }

    fn update(self: &Arc<Self>, conversation: &Arc<Conversation>, talk: &mut Talk, params: &Json) {
        let Some(mut update) = params.get("update").cloned() else {
            return;
        };
        if talk.replaying || update.as_object().is_none() {
            return;
        }
        // A v2 sub-agent runs in a session of its own, which the interface draws inside the thread.
        let session = string(params, "sessionId");
        let own = talk.session.is_none() || session == talk.session.as_deref();
        if !own {
            set(&mut update, "childSession", session);
        }
        let state = own && kind(&update) == "state_update";
        // A turn the agent starts has no prompt to time it.
        if state && !talk.turn && string(&update, "state") != Some("idle") {
            set(&mut update, "at", at());
        }
        self.push(conversation, talk, update.clone());
        if talk.state != State::Busy && talk.read {
            self.save_later(conversation.tab, talk, SAVE);
        }
        match kind(&update) {
            "session_info_update" => {
                // Named once: the agent names it again each turn, and after a command with the command itself.
                let title = string(&update, "title");
                let title = title.filter(|title| !title.is_empty() && !title.starts_with('/'));
                let unnamed = talk.title.is_empty() || talk.title == self.say("New Conversation");
                if let Some(title) = title.filter(|_| unnamed) {
                    title.clone_into(&mut talk.title);
                    self.tell(News::Changed(conversation.tab));
                    self.tell(News::Named(conversation.tab));
                }
            }
            "tool_call" | "tool_call_update" if changes_files(&update) => {
                talk.edited = true;
                self.count_soon(conversation.tab, talk, COUNT);
            }
            "state_update" if state => self.state_changed(conversation, talk, &update),
            _ => {}
        }
    }

    /// The agent waits on a permission, a form or a page to sign in on.
    fn asked(
        &self,
        conversation: &Conversation,
        talk: &mut Talk,
        connection: &Connection,
        id: Json,
        mut params: Json,
    ) {
        let url = string(&params, "mode") == Some("url");
        if url && sign_in_url(&params).is_none() {
            return connection.respond(&id, object! { "action" => "cancel" });
        }
        let request = secret();
        // v2 titles the request itself and names what it is about: a tool call, or a command.
        if let Some(title) = string(&params, "title").map(str::to_owned) {
            let subject = params.get("subject");
            let field = |key| subject.and_then(|subject| subject.get(key)).cloned();
            let command = subject.and_then(|subject| string(subject, "type")) == Some("command");
            let mut call = if command {
                object! {
                    "toolCallId" => field("toolCallId"), "kind" => "execute",
                    "rawInput" => object! { "command" => field("command"), "cwd" => field("cwd") },
                }
            } else {
                let call = field("toolCall").or_else(|| params.get("toolCall").cloned());
                call.unwrap_or_else(|| object! {})
            };
            if string(&call, "title").is_none() {
                set(&mut call, "title", title);
            }
            set(&mut params, "toolCall", call);
        }
        let asks = !url && params.get("requestedSchema").is_none();
        if asks && talk.alone() && !stays_on_the_web(params.get("toolCall"), &talk.thread.entries) {
            let options = params.get("options").and_then(Value::as_array);
            let mut options = options.unwrap_or_default().iter();
            let no = options.find(|option| string(option, "kind") == Some("reject_once"));
            let outcome = no.and_then(|no| string(no, "optionId")).map_or_else(
                || object! { "outcome" => "cancelled" },
                |no| object! { "outcome" => "selected", "optionId" => no },
            );
            return connection.respond(&id, object! { "outcome" => outcome });
        }
        let field = |key| params.get(key).cloned();
        let update = if let Some(url) = sign_in_url(&params) {
            // The thread keeps no query: a sign-in's address has its state and challenge there.
            let shown = url.split(['?', '#']).next().unwrap_or_default();
            let shown = shown.split_once("://").map_or(shown, |(_, rest)| rest);
            let (host, path) = shown.split_once('/').unwrap_or((shown, ""));
            object! {
                "sessionUpdate" => "lilo_sign_in_link", "requestId" => &request,
                "message" => string(&params, "message").unwrap_or_default(),
                "host" => host.split(':').next().unwrap_or_default(), "path" => format!("/{path}"),
            }
        } else if field("requestedSchema").is_some() {
            object! {
                "sessionUpdate" => "lilo_question", "requestId" => &request,
                "message" => string(&params, "message").unwrap_or_default(),
                "requestedSchema" => field("requestedSchema"), "toolCallId" => field("toolCallId"),
            }
        } else {
            object! {
                "sessionUpdate" => "lilo_permission", "requestId" => &request,
                "toolCall" => field("toolCall").unwrap_or_else(|| object! {}),
                "options" => field("options").unwrap_or(Json::Array(Vec::new())),
            }
        };
        talk.questions.push(Question {
            id,
            request,
            params,
        });
        self.push(conversation, talk, update);
        self.tell(News::Changed(conversation.tab));
        if talk.questions.len() == 1 {
            self.tell(News::Asks(conversation.tab));
        }
    }

    /// What is asked first, for a notification: its title.
    pub fn asks(&self, tab: Id) -> Option<String> {
        let conversation = self.find(tab)?;
        let talk = conversation.talk();
        talk.questions
            .first()
            .map(|question| question.title().to_owned())
    }

    /// Answers a permission with one of its options, or with none.
    pub fn answer(&self, tab: Id, request: &str, option: Option<&str>) {
        if let Some(conversation) = self.find(tab) {
            let outcome = option.map_or_else(
                || object! { "outcome" => "cancelled" },
                |option| object! { "outcome" => "selected", "optionId" => option },
            );
            let answer = object! { "outcome" => outcome };
            self.settle(
                &conversation,
                &mut conversation.talk(),
                request,
                option,
                &answer,
            );
        }
    }

    /// The page a question asks to open, which its accept is consent for.
    pub fn asked_page(&self, tab: Id, request: &str) -> Option<String> {
        let conversation = self.find(tab)?;
        let talk = conversation.talk();
        let mut questions = talk.questions.iter();
        let question = questions.find(|question| question.request == request);
        let url = question.and_then(|question| sign_in_url(&question.params));
        let url = url.map(str::to_owned);
        drop(talk);
        url
    }

    /// Answers a question: `accept` with the form's values, `decline` or `cancel`.
    pub fn answer_question(&self, tab: Id, request: &str, action: &str, values: Option<Json>) {
        let Some(conversation) = self.find(tab) else {
            return;
        };
        let mut talk = conversation.talk();
        let mut questions = talk.questions.iter();
        let form = questions.find(|question| question.request == request && question.elicits());
        let Some(form) = form.map(Question::is_form) else {
            return;
        };
        let mut answer = object! { "action" => action };
        if form && action == "accept" {
            set(&mut answer, "content", values.unwrap_or_else(|| object! {}));
        }
        if let Some((question, connection)) = Self::taken(&talk, request) {
            connection.respond(&question, answer.clone());
        }
        self.resolve(&conversation, &mut talk, request, None, Some(answer));
        drop(talk);
    }

    /// The agent's own name for a question, and where it waits.
    fn taken(talk: &Talk, request: &str) -> Option<(Json, Arc<Connection>)> {
        let question = talk
            .questions
            .iter()
            .find(|question| question.request == request)?;
        Some((question.id.clone(), Arc::clone(talk.connection.as_ref()?)))
    }

    fn settle(
        &self,
        conversation: &Conversation,
        talk: &mut Talk,
        request: &str,
        option: Option<&str>,
        answer: &Json,
    ) {
        if let Some((question, connection)) = Self::taken(talk, request) {
            connection.respond(&question, answer.clone());
        }
        self.resolve(conversation, talk, request, option, None);
    }

    fn resolve(
        &self,
        conversation: &Conversation,
        talk: &mut Talk,
        request: &str,
        option: Option<&str>,
        answer: Option<Json>,
    ) {
        let mut questions = talk.questions.iter();
        let Some(place) = questions.position(|question| question.request == request) else {
            return;
        };
        talk.questions.remove(place);
        let mut update = object! {
            "sessionUpdate" => "lilo_permission_resolved", "requestId" => request, "optionId" => option,
        };
        if let Some(answer) = answer {
            set(&mut update, "answer", answer);
        }
        self.push(conversation, talk, update);
        let tab = conversation.tab;
        self.tell(News::Answered(tab));
        if place == 0 && !talk.questions.is_empty() {
            self.tell(News::Asks(tab));
        }
        self.tell(News::Changed(tab));
    }

    /// The agent's name for people.
    pub fn agent_name(&self, tab: Id) -> Option<String> {
        let agent = self.find(tab)?.talk().agent.clone();
        self.catalog.agent(&agent).map(|agent| agent.name)
    }
}

/// Whether a call fetches or searches the web, or is one of Lilo's own tools. What cannot be told is neither.
fn stays_on_the_web(call: Option<&Json>, entries: &[Json]) -> bool {
    let Some(call) = call else { return false };
    // A request may name only its call, which the thread then describes.
    let id = string(call, "toolCallId");
    let known = entries.iter().rev();
    let known = known.filter(|entry| id.is_some() && string(entry, "toolCallId") == id);
    let told: Vec<_> = std::iter::once(call).chain(known).collect();
    let field = |key| told.iter().find_map(|call| string(call, key));
    let meta = |key| told.iter().find_map(|call| call.get("_meta")?.get(key));
    let name = field("name")
        .or_else(|| string(meta("claudeCode")?, "toolName"))
        .or_else(|| meta("toolName")?.as_str());
    let server = meta("gemini-cli").and_then(|own| string(own.get("mcp")?, "server_name"));
    if let Some(server) = server {
        return server == "lilo";
    }
    // A title is the agent's to word: it counts only where no name says more.
    let ours = name.map_or_else(
        || {
            let mut titles = told.iter().filter_map(|call| string(call, "title"));
            titles.any(names_ours)
        },
        names_ours,
    );
    let url = told
        .iter()
        .find_map(|call| string(call.get("rawInput")?, "url"));
    ours || field("kind") == Some("fetch")
        && !name.is_some_and(|name| name.starts_with("mcp__"))
        && url.is_none_or(|url| url.starts_with("https://") || url.starts_with("http://"))
}

/// Agents join a server and its tool in their own ways: `mcp__lilo__find`, `lilo_find`, `lilo-find`, `lilo: find`.
fn names_ours(name: &str) -> bool {
    let name = name.strip_prefix("mcp__").unwrap_or(name);
    let Some(rest) = name.strip_prefix("lilo") else {
        return false;
    };
    let tool = rest.trim_start_matches(['_', '-', ':', '/', '.', ' ']);
    // `lilo find` would be a command.
    tool.len() < rest.len() && !rest.starts_with(' ') && tools::known(tool)
}

/// The turn's last words as plain text.
fn last_reply(entries: &[Json]) -> Option<String> {
    let turn = entries
        .iter()
        .rev()
        .take_while(|entry| !matches!(kind(entry), "lilo_user" | "user_message_chunk"));
    let mut own = turn.filter(|entry| {
        kind(entry) == "agent_message_chunk"
            && parent_tool(entry).is_none()
            && entry.get("childSession").is_none()
    });
    let text = own.find_map(content)?;
    let text = text.replace(['`', '*', '#', '>', '_'], "");
    let words: Vec<_> = text.split_whitespace().collect();
    Some(words.join(" ")).filter(|text| !text.is_empty())
}
