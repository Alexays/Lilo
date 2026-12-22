//! Starting a conversation's agent, opening its session and signing in to it. Everything here waits on the agent: each
//! entry runs on a thread of its own.
use super::{
    Abilities, Conversation, For, Host, Launch, News, State, Talk,
    acp::{AUTH, Connection, Reply, Trouble},
    catalog::Source,
    config_id, failure, initialize, lock, now, readiness, spawn,
};
use crate::{
    agents::{
        Failure,
        log::timestamp,
        value::{Json, ToJson as _, set, string},
    },
    object,
};
use std::{
    sync::{Arc, MutexGuard},
    time::{Duration, SystemTime},
};
use stitch_sdk::json::Value;

fn array(value: Option<&Json>) -> &[Json] {
    value.and_then(Value::as_array).unwrap_or_default()
}

fn abilities(version: i64, initialized: &Json) -> Abilities {
    let has = |from: Option<&Json>, path: &[&str]| {
        let mut at = from;
        for key in path {
            at = at.and_then(|at| at.get(key));
        }
        at.is_some_and(|at| at.as_object().is_some() || *at == Json::Bool(true))
    };
    let system_prompt = ["systemPrompt", "mode", "override"];
    let methods = array(initialized.get("authMethods")).iter().cloned();
    let methods = methods.map(|mut method| {
        if let Some(id) = readiness::method_id(&method).map(str::to_owned) {
            set(&mut method, "id", id);
        }
        method
    });
    let mut can = Abilities {
        version,
        methods: methods.collect(),
        ..Abilities::default()
    };
    if version >= 2 {
        // `session/resume`, with or without a replay, comes with any session support.
        let session = initialized
            .get("capabilities")
            .and_then(|c| c.get("session"));
        can.loads = session.is_some();
        can.resumes = session.is_some();
        can.images = has(session, &["prompt", "image"]);
        can.prompts = has(session, &system_prompt);
    } else {
        let own = initialized.get("agentCapabilities");
        let session = own.and_then(|own| own.get("sessionCapabilities"));
        can.loads = has(own, &["loadSession"]);
        can.resumes = has(session, &["resume"]);
        can.images = has(own, &["promptCapabilities", "image"]);
        can.prompts = has(session, &system_prompt);
    }
    can
}

/// A command as a shell reads it, every word quoted.
pub fn shell_line(command: &[String]) -> String {
    let quoted = command
        .iter()
        .map(|word| format!("'{}'", word.replace('\'', "'\\''")));
    quoted.collect::<Vec<_>>().join(" ")
}

impl Host {
    pub(super) fn launch(&self, agent: &str) -> Result<Launch, Trouble> {
        let own = self.catalog.agent(agent);
        let own = own.filter(|agent| matches!(agent.source, Source::Command { .. }));
        // Only the registry's agents wait on the network.
        let agent = own
            .or_else(|| {
                self.catalog.load();
                self.catalog.agent(agent)
            })
            .ok_or_else(|| Failure::new("This agent is no longer in the ACP registry.", &[]))?;
        self.catalog.launch(&agent)
    }

    /// The agent's program with what one of its methods adds, as a terminal runs it.
    pub(super) fn sign_in_command(
        &self,
        agent: &str,
        method: &Json,
    ) -> Result<Vec<String>, Trouble> {
        let launch = self.launch(agent)?;
        let mut command = vec!["/usr/bin/env".to_owned()];
        let variables = launch.environment.iter();
        command.extend(variables.map(|(key, value)| format!("{key}={value}")));
        command.push(launch.program.to_string_lossy().into_owned());
        command.extend(launch.arguments);
        let more = array(method.get("args")).iter().filter_map(Value::as_str);
        command.extend(more.map(str::to_owned));
        Ok(command)
    }

    /// The agent's process up and greeted, without a session: what signing in needs. The caller holds `starting`.
    fn connect(
        self: &Arc<Self>,
        conversation: &Arc<Conversation>,
    ) -> Result<Arc<Connection>, Trouble> {
        let talk = conversation.talk();
        if let Some(connection) = &talk.connection {
            return Ok(Arc::clone(connection));
        }
        let (agent, folder) = (talk.agent.clone(), talk.folder.clone());
        drop(talk);
        let mut launch = self.launch(&agent)?;
        let token = ("LILO_CONVERSATION".to_owned(), conversation.token.clone());
        launch.environment.push(token);
        // Claude Code keeps its task list to itself when a program runs it; the conversation shows it as a plan.
        let tasks = "CLAUDE_CODE_ENABLE_TODO_TOOLS";
        if std::env::var_os(tasks).is_none()
            && !launch.environment.iter().any(|(key, _)| key == tasks)
        {
            launch.environment.push((tasks.to_owned(), "1".to_owned()));
        }
        let (hears, ends) = (Arc::clone(self), Arc::clone(self));
        let (from, of) = (Arc::downgrade(conversation), Arc::downgrade(conversation));
        // Held until the connection is known, which what it sends is checked against.
        let mut talk = conversation.talk();
        if talk.closed {
            return Err(Trouble::Closed);
        }
        let connection = Connection::start(
            &launch,
            &folder,
            move |connection, message| {
                if let Some(conversation) = from.upgrade() {
                    hears.receive(&conversation, connection, message);
                }
            },
            move |connection, status, words| {
                if let Some(conversation) = of.upgrade() {
                    ends.exited(&conversation, connection, status, &words);
                }
            },
        )
        .map_err(|error| failure(&error))?;
        talk.connection = Some(Arc::clone(&connection));
        talk.opened = false;
        drop(talk);
        match initialize(&connection) {
            Ok((version, answer)) => {
                conversation.talk().can = abilities(version, &answer);
                Ok(connection)
            }
            Err(trouble) => {
                self.disconnect(conversation, &connection);
                Err(trouble)
            }
        }
    }

    fn disconnect(&self, conversation: &Conversation, connection: &Arc<Connection>) {
        connection.end();
        let mut talk = conversation.talk();
        talk.connection
            .take_if(|known| Arc::ptr_eq(known, connection));
        drop(talk);
        self.tell(News::Changed(conversation.tab));
    }

    /// The agent ready for a prompt.
    pub(super) fn start(self: &Arc<Self>, conversation: &Arc<Conversation>) -> Result<(), Trouble> {
        self.clock.cancel(conversation.tab, super::Later::Stop);
        let _one = lock(&conversation.starting);
        let mut talk = conversation.talk();
        if talk.closed {
            return Err(Trouble::Closed);
        }
        if talk.connection.is_some() && talk.opened {
            return Ok(());
        }
        // A turn shows as working already.
        if talk.state != State::Busy {
            self.enter(conversation, &mut talk, State::Starting);
        }
        drop(talk);
        let connection = self.connect(conversation)?;
        match self.open_session(conversation, &connection) {
            // A connection that broke starts over with the next prompt.
            Err(trouble @ Trouble::Lilo(_)) => {
                self.disconnect(conversation, &connection);
                return Err(trouble);
            }
            opened => opened?,
        }
        let mut talk = conversation.talk();
        talk.opened = true;
        if talk.state == State::Starting {
            self.enter(conversation, &mut talk, State::Idle);
        }
        drop(talk);
        Ok(())
    }

    /// The user's system prompt in place of the agent's, which no agent keeps from one process to the next.
    fn system_prompt(&self, talk: &Talk) -> Option<Json> {
        let setting = |(key, default): (&str, &str)| {
            let read = |text: Option<&str>| text.unwrap_or(default).to_owned();
            self.settings.get(key, read)
        };
        let [kind, text] = super::DEFAULTS.map(setting);
        if !talk.can.prompts || kind != "lilo" || text.is_empty() {
            return None;
        }
        // The agent's own carries its folder and the date.
        let today = timestamp(SystemTime::now());
        let day = today.get(..10).unwrap_or_default();
        let folder = talk.folder.display();
        let text = format!("{text}\n\nWorking directory: {folder}\nToday's date: {day}");
        let content = vec![object! { "type" => "text", "text" => text }];
        Some(object! { "mode" => "override", "content" => content })
    }

    fn open_session(
        self: &Arc<Self>,
        conversation: &Arc<Conversation>,
        connection: &Arc<Connection>,
    ) -> Result<(), Trouble> {
        let mut talk = conversation.talk();
        let second = talk.can.version >= 2;
        let token = object! { "name" => "LILO_CONVERSATION", "value" => &conversation.token };
        let mut server = object! {
            "name" => "lilo", "command" => &*self.helper.to_string_lossy(),
            "args" => Vec::<Json>::new(), "env" => vec![token],
        };
        if second {
            set(&mut server, "type", "stdio");
        }
        let mut params =
            object! { "cwd" => &*talk.folder.to_string_lossy(), "mcpServers" => vec![server] };
        if let Some(prompt) = self.system_prompt(&talk) {
            set(&mut params, "systemPrompt", prompt);
        }
        let alone = talk.alone();
        if alone {
            // Claude's adapter alone reads these: only the web's tools, with no settings, hooks or servers of the user's.
            let options = object! {
                "tools" => vec!["WebSearch", "WebFetch"], "settingSources" => Vec::<Json>::new(),
                "strictMcpConfig" => true,
            };
            let meta = object! { "claudeCode" => object! { "options" => options } };
            set(&mut params, "_meta", meta);
        }
        let empty = talk.thread.entries.is_empty();
        // With the thread at hand, `session/resume` spares the history `session/load` replays. v2 has only the first,
        // which replays when asked to.
        let method = if talk.can.resumes && (second || !empty) {
            Some("session/resume")
        } else {
            talk.can.loads.then_some("session/load")
        };
        let (agent, session) = (talk.agent.clone(), talk.session.clone());
        if let (Some(session), Some(method)) = (session, method) {
            talk.replaying = !empty;
            drop(talk);
            let mut params = params.clone();
            set(&mut params, "sessionId", &session);
            if second && empty {
                set(&mut params, "replayFrom", object! { "type" => "start" });
            }
            let loaded = self.signed_in(conversation, connection, || {
                let (tell, told) = std::sync::mpsc::channel();
                let of = Arc::clone(conversation);
                connection.ask(method, params.clone(), move |reply| {
                    // What comes after the reply is new.
                    if reply.is_ok() {
                        of.talk().replaying = false;
                    }
                    let _ = tell.send(reply);
                });
                told.recv().unwrap_or(Err(Trouble::Closed))
            });
            let loaded = loaded.and_then(|mut state| {
                if alone {
                    restrain(connection, &session, second, &mut state)?;
                }
                Ok(state)
            });
            talk = conversation.talk();
            talk.replaying = false;
            match loaded {
                Ok(state) => {
                    self.learn(&agent, readiness::ready(&state, &talk.can.methods));
                    self.apply(conversation, &mut talk, &state);
                    return Ok(());
                }
                // A session the agent no longer has starts over in a new one.
                Err(Trouble::Refused { code, .. }) if code != AUTH => {}
                Err(trouble) => return Err(trouble),
            }
        }
        drop(talk);
        let mut state = self.signed_in(conversation, connection, || {
            connection.request("session/new", params.clone())
        })?;
        let session = string(&state, "sessionId").map(str::to_owned);
        let session = session.ok_or_else(|| Trouble::Refused {
            code: -32603,
            message: "The agent did not open a session".to_owned(),
        })?;
        conversation.talk().session = Some(session.clone());
        self.choose_again(&agent, connection, &session, second, &mut state);
        if alone {
            restrain(connection, &session, second, &mut state)?;
        }
        let mut talk = conversation.talk();
        self.apply(conversation, &mut talk, &state);
        self.learn(&agent, readiness::ready(&state, &talk.can.methods));
        drop(talk);
        self.tell(News::Changed(conversation.tab));
        Ok(())
    }

    /// Gives a new session the options last picked for its agent.
    fn choose_again(
        &self,
        agent: &str,
        connection: &Connection,
        session: &str,
        second: bool,
        state: &mut Json,
    ) {
        let choices = self.kept(super::CHOICES);
        let choices = choices.get(agent).and_then(Value::as_object);
        for (config, choice) in choices.unwrap_or_default() {
            let mut options = array(state.get("configOptions")).iter();
            let option = options.find(|option| config_id(option) == Some(config));
            let Some(current) = option.map(|option| option.get("currentValue")) else {
                continue;
            };
            if current == Some(choice) {
                continue;
            }
            match connection.request(SET, set_option(session, config, choice, second)) {
                Ok(answer) => {
                    if let Some(options) = answer.get("configOptions") {
                        set(state, "configOptions", options.clone());
                    }
                }
                // One the agent no longer offers is forgotten, and the session keeps its default.
                Err(_) => self.remember(agent, config, None),
            }
        }
    }

    /// Shows what a session offers.
    fn apply(&self, conversation: &Conversation, talk: &mut Talk, state: &Json) {
        let mut update = object! { "sessionUpdate" => "lilo_session" };
        let modes = state
            .get("modes")
            .filter(|modes| modes.as_object().is_some());
        if let Some(modes) = modes {
            set(&mut update, "modes", modes.clone());
        } else if talk.can.version >= 2 {
            // v2 has none: a thread of v1 must drop its picker for the option that sets the mode.
            set(&mut update, "modes", object! {});
        }
        let options = state
            .get("configOptions")
            .filter(|options| options.as_array().is_some());
        if let Some(options) = options {
            set(&mut update, "configOptions", options.clone());
        }
        if update.as_object().is_some_and(|fields| fields.len() > 1) {
            self.push(conversation, talk, update);
        }
        if let Some(commands) = state
            .get("availableCommands")
            .filter(|c| c.as_array().is_some())
        {
            let update = object! {
                "sessionUpdate" => "available_commands_update", "availableCommands" => commands.clone(),
            };
            self.push(conversation, talk, update);
        }
    }

    /// Asks the agent for something it may refuse for want of a sign-in: Lilo signs in the way the agent does itself,
    /// then asks again. A sign-in on a terminal is the user's to do, and the prompt waits for it.
    pub(super) fn signed_in(
        self: &Arc<Self>,
        conversation: &Arc<Conversation>,
        connection: &Connection,
        ask: impl Fn() -> Reply,
    ) -> Reply {
        let refused = match ask() {
            Err(refused @ Trouble::Refused { code: AUTH, .. }) => refused,
            answer => return answer,
        };
        let mut talk = conversation.talk();
        let of_kind = |kind: &str| {
            let mut methods = talk.can.methods.iter();
            let found = methods.find(|method| string(method, "type").unwrap_or("agent") == kind);
            found.cloned()
        };
        let (own, terminal) = (of_kind("agent"), of_kind("terminal"));
        if let Some(id) = own.as_ref().and_then(|method| string(method, "id")) {
            self.push(conversation, &mut talk, signing_in(false));
            let sign_in = sign_in(&talk);
            drop(talk);
            connection.request(sign_in, object! { "methodId" => id })?;
            return ask();
        }
        self.learn(
            &talk.agent,
            readiness::record("needsSignIn", None, &talk.can.methods),
        );
        if let Some(method) = terminal.filter(|_| !talk.offered) {
            talk.offered = true;
            self.sign_in_inline(conversation, talk, method);
            return Err(Trouble::SigningIn);
        }
        drop(talk);
        Err(refused)
    }

    /// Runs the agent's own sign-in on a terminal no tab shows: the thread draws what its screen asks and types the
    /// answers given there.
    fn sign_in_inline(
        self: &Arc<Self>,
        conversation: &Arc<Conversation>,
        mut talk: MutexGuard<'_, Talk>,
        method: Json,
    ) {
        self.hang_up(conversation.tab, &mut talk);
        self.enter(conversation, &mut talk, State::Busy);
        self.push(conversation, &mut talk, signing_in(true));
        talk.signing_in = true;
        drop(talk);
        self.run_sign_in(conversation, method, true);
    }

    fn run_sign_in(self: &Arc<Self>, conversation: &Arc<Conversation>, method: Json, hidden: bool) {
        let (host, conversation) = (Arc::clone(self), Arc::clone(conversation));
        spawn(move || {
            let talk = conversation.talk();
            let (agent, folder) = (talk.agent.clone(), talk.folder.clone());
            drop(talk);
            let who = For::Conversation(conversation.tab);
            match host.sign_in_command(&agent, &method) {
                Ok(command) => host.tell(News::SignIn {
                    who,
                    command,
                    folder,
                    hidden,
                }),
                Err(_) => host.terminal_failed(&who),
            }
        });
    }

    /// Lets go of a sign-in on a hidden terminal.
    pub(super) fn hang_up(&self, tab: lilo_store::tabs::Id, talk: &mut Talk) {
        talk.screen = None;
        if std::mem::take(&mut talk.signing_in) {
            self.tell(News::HangUp(tab));
        }
    }

    /// What the hidden terminal of a sign-in shows: its last lines, and a menu's question and choices.
    pub fn sign_in_screen(&self, tab: lilo_store::tabs::Id, mut screen: Json) {
        let Some(conversation) = self.find(tab) else {
            return;
        };
        let mut talk = conversation.talk();
        set(&mut screen, "sessionUpdate", "lilo_sign_in_screen");
        if talk.signing_in && talk.screen.as_ref() != Some(&screen) {
            talk.screen = Some(screen.clone());
            self.show(&conversation, &mut talk, screen);
        }
        drop(talk);
    }

    /// Moves a sign-in the thread cannot follow to a terminal tab, started over there.
    pub fn move_sign_in(self: &Arc<Self>, tab: lilo_store::tabs::Id) {
        let Some(conversation) = self.find(tab) else {
            return;
        };
        let mut talk = conversation.talk();
        let mut methods = talk.can.methods.iter();
        let method = methods
            .find(|method| string(method, "type") == Some("terminal"))
            .cloned();
        let Some(method) = method.filter(|_| talk.signing_in) else {
            return;
        };
        self.hang_up(tab, &mut talk);
        self.show(&conversation, &mut talk, signing_in(true));
        drop(talk);
        self.run_sign_in(&conversation, method, false);
    }

    /// No terminal could open for a sign-in: the prompt it held is dropped, as nothing would ever send it.
    pub fn terminal_failed(&self, who: &For) {
        let For::Conversation(tab) = who else { return };
        let Some(conversation) = self.find(*tab) else {
            return;
        };
        let mut talk = conversation.talk();
        talk.signing_in = false;
        talk.held = None;
        talk.queue.clear();
        let error = self.say("The sign-in terminal could not open.");
        self.fail(&conversation, &mut talk, error);
        drop(talk);
    }

    /// The program of a sign-in ended, or its tab closed: the prompt it held goes again, to a fresh agent that reads
    /// the new credentials.
    pub fn terminal_ended(self: &Arc<Self>, who: &For) {
        let tab = match who {
            For::Agent(agent) => return self.check(agent, None),
            For::Conversation(tab) => *tab,
        };
        let Some(conversation) = self.find(tab) else {
            return;
        };
        let mut talk = conversation.talk();
        talk.signing_in = false;
        talk.screen = None;
        if let Some(connection) = talk.connection.take() {
            talk.opened = false;
            connection.end();
        }
        let Some(blocks) = talk.held.take() else {
            if talk.state == State::Busy {
                self.enter(&conversation, &mut talk, State::Idle);
            }
            return;
        };
        if !talk.can.loads {
            talk.session = None;
        }
        drop(talk);
        let host = Arc::clone(self);
        spawn(move || host.run(&conversation, blocks, None));
    }

    /// Signs in with one of the agent's methods, as the user chose in the thread.
    pub fn authenticate(self: &Arc<Self>, tab: lilo_store::tabs::Id, method: &str) {
        let Some(conversation) = self.find(tab) else {
            return;
        };
        let talk = conversation.talk();
        let mut methods = talk.can.methods.iter();
        let known = methods
            .find(|known| string(known, "id") == Some(method))
            .cloned();
        let Some(known) = known else { return };
        if string(&known, "type") == Some("terminal") {
            return self.sign_in_inline(&conversation, talk, known);
        }
        drop(talk);
        let (host, id) = (Arc::clone(self), method.to_owned());
        spawn(move || {
            let starting = lock(&conversation.starting);
            let signed = host.connect(&conversation).and_then(|connection| {
                let mut talk = conversation.talk();
                host.push(&conversation, &mut talk, signing_in(false));
                let sign_in = sign_in(&talk);
                drop(talk);
                connection.request(sign_in, object! { "methodId" => id })
            });
            drop(starting);
            if let Err(trouble) = signed {
                return host.failed_aside(&conversation, &trouble);
            }
            let mut talk = conversation.talk();
            let signed = object! { "sessionUpdate" => "lilo_notice", "notice" => "signedIn" };
            host.push(&conversation, &mut talk, signed);
            let held = talk.held.take();
            if held.is_none() {
                host.rest(&conversation, &talk);
            }
            drop(talk);
            if let Some(blocks) = held {
                host.run(&conversation, blocks, None);
            }
        });
    }

    /// Something asked outside of a turn failed: the thread says why. A running turn tells it itself, and a sign-in
    /// ends with its terminal.
    pub(super) fn failed_aside(&self, conversation: &Conversation, trouble: &Trouble) {
        let mut talk = conversation.talk();
        let quiet = matches!(trouble, Trouble::SigningIn | Trouble::Closed);
        if !quiet && talk.state != State::Busy {
            self.fail(conversation, &mut talk, self.words(trouble));
        }
    }

    /// Starts the agent for something other than a prompt, then lets it rest.
    fn aside(
        self: &Arc<Self>,
        conversation: &Arc<Conversation>,
        work: impl FnOnce(&Arc<Self>, &Conversation, &Connection, &str) -> Result<(), Trouble>
        + Send
        + 'static,
    ) {
        let (host, conversation) = (Arc::clone(self), Arc::clone(conversation));
        spawn(move || {
            let done = host.start(&conversation).and_then(|()| {
                let talk = conversation.talk();
                let (connection, session) = (talk.connection.clone(), talk.session.clone());
                drop(talk);
                match (connection, session) {
                    (Some(connection), Some(session)) => {
                        work(&host, &conversation, &connection, &session)
                    }
                    _ => Err(Trouble::Closed),
                }
            });
            match done {
                Ok(()) => host.rest(&conversation, &conversation.talk()),
                Err(trouble) => host.failed_aside(&conversation, &trouble),
            }
        });
    }

    pub(super) fn wake(self: &Arc<Self>, conversation: &Arc<Conversation>) {
        self.aside(conversation, |_, _, _, _| Ok(()));
    }

    /// The composer wants commands the agent has not listed yet: they come with its session.
    pub fn load_commands(self: &Arc<Self>, tab: lilo_store::tabs::Id) {
        if let Some(conversation) = self.find(tab) {
            let talk = conversation.talk();
            let stopped = talk.connection.is_none() && talk.state != State::Busy;
            drop(talk);
            if stopped {
                self.wake(&conversation);
            }
        }
    }

    pub fn set_mode(self: &Arc<Self>, tab: lilo_store::tabs::Id, mode: &str) {
        let Some(conversation) = self.find(tab) else {
            return;
        };
        let mode = mode.to_owned();
        self.aside(
            &conversation,
            move |host, conversation, connection, session| {
                let params = object! { "sessionId" => session, "modeId" => &mode };
                connection.request("session/set_mode", params)?;
                let update =
                    object! { "sessionUpdate" => "current_mode_update", "currentModeId" => mode };
                host.push(conversation, &mut conversation.talk(), update);
                Ok(())
            },
        );
    }

    pub fn set_option(self: &Arc<Self>, tab: lilo_store::tabs::Id, config: &str, choice: Json) {
        let Some(conversation) = self.find(tab) else {
            return;
        };
        let config = config.to_owned();
        self.aside(
            &conversation,
            move |host, conversation, connection, session| {
                let second = conversation.talk().can.version >= 2;
                let params = set_option(session, &config, &choice, second);
                let answer = connection.request(SET, params)?;
                let Some(options) = answer
                    .get("configOptions")
                    .filter(|o| o.as_array().is_some())
                else {
                    return Ok(());
                };
                let mut known = array(Some(options)).iter();
                let known = known.find(|option| config_id(option) == Some(&config));
                // A mode that skips the user's approval is picked for each conversation.
                let mode = known.and_then(|option| string(option, "category")) == Some("mode");
                let update = object! {
                    "sessionUpdate" => "config_option_update", "configOptions" => options.clone(),
                };
                let mut talk = conversation.talk();
                host.push(conversation, &mut talk, update);
                if !mode {
                    host.remember(&talk.agent, &config, Some(choice));
                }
                drop(talk);
                Ok(())
            },
        );
    }

    /// The agent's process ended by itself.
    fn exited(
        self: &Arc<Self>,
        conversation: &Conversation,
        connection: &Arc<Connection>,
        status: i32,
        words: &str,
    ) {
        let mut talk = conversation.talk();
        let known = talk
            .connection
            .take_if(|known| Arc::ptr_eq(known, connection));
        if known.is_none() {
            return;
        }
        talk.opened = false;
        self.forget_questions(conversation, &mut talk);
        if talk.state == State::Idle && status == 0 {
            self.tell(News::Changed(conversation.tab));
            return;
        }
        let words: Vec<_> = words.lines().filter(|line| !line.is_empty()).collect();
        let error = if words.is_empty() {
            let said = self.say("The agent stopped (code %d).");
            said.replace("%d", &status.to_string())
        } else {
            words[words.len().saturating_sub(3)..].join("\n")
        };
        self.fail(conversation, &mut talk, error);
        drop(talk);
    }

    pub(super) fn fail(&self, conversation: &Conversation, talk: &mut Talk, error: String) {
        let update = object! { "sessionUpdate" => "lilo_error", "message" => &error };
        talk.error = Some(error);
        self.push(conversation, talk, update);
        self.enter(conversation, talk, State::Failed);
        self.tell(News::Changed(conversation.tab));
    }

    /// The questions and the background work of an agent go with it.
    pub(super) fn forget_questions(&self, conversation: &Conversation, talk: &mut Talk) {
        if std::mem::take(&mut talk.background) > 0 {
            self.push(conversation, talk, super::thread::resting());
        }
        for question in std::mem::take(&mut talk.questions) {
            let update = object! {
                "sessionUpdate" => "lilo_permission_resolved", "requestId" => question.request,
                "optionId" => Json::Null,
            };
            self.push(conversation, talk, update);
            self.tell(News::Answered(conversation.tab));
        }
    }

    /// Keeps what the agent does of its own, which no turn's end saves.
    pub(super) fn save_later(&self, tab: lilo_store::tabs::Id, talk: &mut Talk, delay: Duration) {
        if !std::mem::replace(&mut talk.saves, true) {
            self.clock.set(tab, super::Later::Save, delay);
        }
    }
}

const SET: &str = "session/set_config_option";

/// The modes in which agents only read or ask first, the strictest first. Neither version of the protocol says which do.
const CAREFUL: [&str; 3] = ["read-only", "ask", "default"];

/// Puts a session in the most careful mode it announces, whatever its agent or an earlier run left it in.
fn restrain(
    connection: &Connection,
    session: &str,
    second: bool,
    state: &mut Json,
) -> Result<(), Trouble> {
    let mut options = array(state.get("configOptions")).iter();
    let option = options.find(|option| string(option, "category") == Some("mode"));
    let config = option.and_then(config_id).map(str::to_owned);
    let modes = state.get("modes");
    let (offered, key, current) = match option {
        Some(option) => (
            array(option.get("options")),
            "value",
            string(option, "currentValue"),
        ),
        None => (
            array(modes.and_then(|modes| modes.get("availableModes"))),
            "id",
            modes.and_then(|modes| string(modes, "currentModeId")),
        ),
    };
    // Options may come in groups.
    let offers = |mode: &&str| {
        let mut all = offered
            .iter()
            .flat_map(|one| std::iter::once(one).chain(array(one.get("options"))));
        all.any(|one| string(one, key) == Some(mode))
    };
    let careful = CAREFUL.into_iter().find(offers);
    let Some(mode) = careful.filter(|mode| current != Some(mode)) else {
        return Ok(());
    };
    if let Some(config) = config {
        let answer = connection.request(SET, set_option(session, &config, &mode.json(), second))?;
        if let Some(options) = answer.get("configOptions") {
            set(state, "configOptions", options.clone());
        }
    } else {
        let params = object! { "sessionId" => session, "modeId" => mode };
        connection.request("session/set_mode", params)?;
    }
    if let Some(mut modes) = state.get("modes").cloned()
        && modes.as_object().is_some()
    {
        set(&mut modes, "currentModeId", mode);
        set(state, "modes", modes);
    }
    Ok(())
}

fn set_option(session: &str, config: &str, choice: &Json, second: bool) -> Json {
    let mut params =
        object! { "sessionId" => session, "configId" => config, "value" => choice.clone() };
    if matches!(choice, Json::Bool(_)) {
        set(&mut params, "type", "boolean");
    } else if second {
        set(&mut params, "type", "id");
    }
    params
}

const fn sign_in(talk: &Talk) -> &'static str {
    if talk.can.version >= 2 {
        "auth/login"
    } else {
        "authenticate"
    }
}

fn signing_in(terminal: bool) -> Json {
    object! { "sessionUpdate" => "lilo_signing_in", "terminal" => terminal }
}

/// Milliseconds since 1970 as the interface reads them.
pub(super) fn at() -> Json {
    now().json()
}
