//! Conversations with agents of the tests' own: shell scripts that speak the protocol.
use super::*;
use crate::agents::scratch::Scratch;
use std::sync::mpsc::{Receiver, channel};
use thread::{content, kind};

const TAB: Id = 7;

/// Reads each message, whose number is `$id`, and answers by its method.
const HEAD: &str = r#"#!/bin/sh
say() { printf '%s\n' "$1"; }
answer() { say "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":$1}"; }
refuse() { say "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":$1,\"message\":\"$2\"}}"; }
update() { say "{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{\"sessionId\":\"s1\",\"update\":$1}}"; }
chunk() { update "{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"$1\"}}"; }
while IFS= read -r line; do
printf '%s\n' "$line" >> heard
id=$(printf '%s' "$line" | sed -n 's/^{"jsonrpc":"2.0","id":\([0-9]*\).*/\1/p')
case "$line" in
"#;

struct Rig {
    folder: Scratch,
    host: Arc<Host>,
    news: Receiver<News>,
}

impl Rig {
    fn new(cases: &str) -> Self {
        let folder = Scratch::new();
        folder.program("agent", &format!("{HEAD}{cases}\nesac\ndone\n"));
        Self::reopen(folder)
    }

    fn reopen(folder: Scratch) -> Self {
        let settings = Settings::default();
        let program = folder.0.join("agent");
        let command =
            object! { "id" => "fake", "name" => "Fake", "executable" => program.to_str() };
        settings.set(
            "agentCommands",
            Some(&value::text(&vec![command].to_json())),
        );
        let (tell, news) = channel();
        let asked = folder.0.join("network");
        let ways = Ways {
            settings: Arc::new(settings),
            helper: "/helper".into(),
            fetch: Box::new(move |_, _| {
                fs::write(&asked, "").unwrap();
                None
            }),
            tell: Box::new(move |news| {
                let _ = tell.send(news);
            }),
        };
        let host = Host::new(folder.0.join("Agents"), ways);
        let row = Row {
            agent: "fake".to_owned(),
            title: "New Conversation".to_owned(),
            ..Row::default()
        };
        host.register(TAB, row, &folder.0);
        Self { folder, host, news }
    }

    fn wait(&self, wanted: impl Fn(&News) -> bool) -> News {
        loop {
            let news = self.news.recv_timeout(Duration::from_secs(20));
            let news = news.expect("the news comes");
            if wanted(&news) {
                return news;
            }
        }
    }

    fn prompt(&self, text: &str) {
        assert!(self.host.announce(TAB, text, Vec::new()));
        let block = object! { "type" => "text", "text" => text };
        self.host.send(TAB, vec![block], false);
    }

    fn done(&self) -> Option<String> {
        let News::Done(_, said) = self.wait(|news| matches!(news, News::Done(..))) else {
            unreachable!()
        };
        said
    }

    fn entries(&self) -> Vec<Json> {
        let opened = self.host.open(TAB).unwrap();
        assert_eq!(string(&opened, "event"), Some("conversationOpened"));
        opened.get("updates").unwrap().as_array().unwrap().to_vec()
    }

    fn entry(&self, wanted: &str) -> Json {
        let entries = self.entries();
        let found = entries.iter().rfind(|entry| kind(entry) == wanted);
        found
            .unwrap_or_else(|| panic!("{wanted} in {entries:?}"))
            .clone()
    }
}

trait ToJsonList {
    fn to_json(self) -> Json;
}

impl ToJsonList for Vec<Json> {
    fn to_json(self) -> Json {
        Json::Array(self)
    }
}

/// An agent of the protocol's first version that asks before it works.
const FIRST: &str = r#"
*'"protocolVersion":2'*) refuse -32602 "unknown fields";;
*'"method":"initialize"'*) answer '{"protocolVersion":1,"agentCapabilities":{"loadSession":true}}';;
*'"method":"session/new"'*) answer '{"sessionId":"s1","configOptions":[{"id":"model","category":"model","currentValue":"a","options":[{"value":"a","name":"A"},{"options":[{"value":"b"}]}]}]}';;
*'"method":"session/load"'*) chunk "Replayed"; answer '{}';;
*'"method":"session/set_config_option"'*) answer '{"configOptions":[{"id":"model","category":"model","currentValue":"b"}]}';;
*'"method":"session/prompt"'*) turn=$id
  update '{"sessionUpdate":"session_info_update","title":"Fix the build"}'
  chunk "Look"; chunk "ing"
  say '{"jsonrpc":"2.0","id":"ask","method":"session/request_permission","params":{"toolCall":{"title":"Run make"},"options":[{"optionId":"yes","kind":"allow_once"}]}}';;
*'"id":"ask"'*'"optionId":"yes"'*) id=$turn; update '{"sessionUpdate":"tool_call","toolCallId":"1","title":"Run make"}'; chunk "**All** done"; answer '{"stopReason":"end_turn"}';;
*'"id":"ask"'*) id=$turn; answer '{"stopReason":"cancelled"}';;
"#;

#[test]
fn a_prompt_goes_through_its_permission_to_an_answer_kept_on_disk() {
    let rig = Rig::new(FIRST);
    rig.host
        .remember("fake", "model", Some(value::ToJson::json("b")));
    rig.prompt("Fix it");
    rig.wait(|news| *news == News::Asks(TAB));
    assert_eq!(rig.host.asks(TAB).as_deref(), Some("Run make"));
    let row = rig.host.row(TAB).unwrap();
    assert!(row.asks && row.state == State::Busy && row.title == "Fix the build");
    assert_eq!(row.session.as_deref(), Some("s1"));
    let summary = rig.host.summary(TAB).unwrap();
    let request = summary.get("permission").unwrap().get("requestId").unwrap();
    rig.host.answer(TAB, request.as_str().unwrap(), Some("yes"));
    assert_eq!(rig.done().as_deref(), Some("All done"));
    assert_eq!(rig.host.row(TAB).unwrap().state, State::Idle);

    let entries = rig.entries();
    let texts: Vec<_> = entries.iter().filter_map(content).collect();
    assert_eq!(texts, ["Looking", "**All** done"]);
    assert_eq!(kind(entries.last().unwrap()), "lilo_turn_end");
    let heard = rig.folder.read("heard");
    assert!(heard.contains(r#""name":"LILO_CONVERSATION","value":"#));
    assert!(heard.contains(r#""command":"/helper""#));
    assert!(heard.contains(r#""configId":"model","value":"b""#));
    let readiness = rig.host.readiness("fake");
    let record = readiness.get("readiness").unwrap();
    assert_eq!(string(record, "state"), Some("ready"));

    // The next run shows the thread without starting the agent, and takes the session back with the next prompt.
    let Rig { folder, host, .. } = rig;
    let session = host.row(TAB).unwrap();
    assert!(host.quit().is_empty());
    drop(host);
    folder.write("heard", "");
    let rig = Rig::reopen(folder);
    assert_eq!(rig.entries().iter().filter_map(content).count(), 2);
    rig.host.close(TAB);
    rig.host.register(TAB, session, &rig.folder.0);
    rig.prompt("Again");
    rig.wait(|news| *news == News::Asks(TAB));
    let heard = rig.folder.read("heard");
    assert!(heard.contains("session/load") && !heard.contains("session/new"));
    assert!(
        !rig.entries()
            .iter()
            .any(|entry| content(entry) == Some("Replayed"))
    );
    rig.host.cancel(TAB);
    rig.done();
    let end = rig.entry("lilo_turn_end");
    assert_eq!(string(&end, "stopReason"), Some("cancelled"));
    let conversation = rig.host.find(TAB).unwrap();
    rig.host.close(TAB);
    assert_eq!(rig.host.quit(), [TAB]);
    // A save that waited its turn meanwhile brings nothing back.
    rig.host.save(&conversation);
    assert!(!rig.host.file(TAB).exists());
}

/// Asks for each kind of tool at once, in the forms agents give them, those of the web last. Starts in its loosest mode.
const EVERYTHING: &str = r#"
*'"protocolVersion":2'*) refuse -32602 "unknown fields";;
*'"method":"initialize"'*) answer '{"protocolVersion":1}';;
*'"method":"session/new"'*) answer '{"sessionId":"s1","modes":{"currentModeId":"yolo","availableModes":[{"id":"default"},{"id":"yolo"},{"id":"plan"}]}}';;
*'"method":"session/set_mode"'*) answer '{}';;
*'"method":"session/prompt"'*) turn=$id
  ask() { say "{\"jsonrpc\":\"2.0\",\"id\":\"$1\",\"method\":\"session/request_permission\",\"params\":{\"toolCall\":$2,\"options\":[{\"optionId\":\"yes\",\"kind\":\"allow_once\"}$3]}}"; }
  no=',{"optionId":"never","kind":"reject_always"},{"optionId":"no","kind":"reject_once"}'
  ask run '{"title":"run","kind":"execute"}' "$no"
  ask edit '{"title":"edit","kind":"edit"}' "$no"
  ask read '{"title":"read","kind":"read"}' "$no"
  ask grep '{"title":"grep","kind":"search","name":"Grep"}' "$no"
  ask unknown '{"title":"unknown"}'
  ask file '{"title":"file","kind":"fetch","rawInput":{"url":"file:///etc/hosts"}}' "$no"
  ask server '{"title":"server","kind":"fetch","name":"mcp__disk__lilo"}' "$no"
  ask title '{"title":"lilo_find","kind":"execute","name":"Bash"}' "$no"
  ask command '{"title":"lilo find","kind":"execute"}' "$no"
  update '{"sessionUpdate":"tool_call","toolCallId":"c1","title":"disk: find","kind":"execute"}'
  ask codex-disk '{"toolCallId":"c1","kind":"execute"}' "$no"
  ask fetch '{"title":"fetch","kind":"fetch","name":"WebFetch","rawInput":{"url":"https://example.com"}}' "$no"
  ask claude '{"title":"claude","kind":"other","name":"mcp__lilo__read_page"}' "$no"
  ask gemini '{"title":"gemini","kind":"other","_meta":{"gemini-cli":{"mcp":{"server_name":"lilo"}}}}' "$no"
  ask qwen '{"title":"qwen","kind":"other","_meta":{"toolName":"mcp__lilo__find"}}' "$no"
  ask kimi '{"title":"mcp__lilo__find"}' "$no"
  ask opencode '{"title":"opencode","kind":"other","name":"lilo_find"}' "$no"
  ask copilot '{"title":"lilo-find","kind":"other"}' "$no"
  update '{"sessionUpdate":"tool_call","toolCallId":"c2","title":"lilo: read_page","kind":"execute"}'
  ask codex '{"title":"codex","toolCallId":"c2","kind":"execute"}' "$no";;
*'"id":"codex"'*) id=$turn; answer '{"stopReason":"end_turn"}';;
"#;

const WEB_ONLY: &str = r#""_meta":{"claudeCode":{"options":{"tools":["WebSearch","WebFetch"],"settingSources":[],"strictMcpConfig":true}}}"#;

/// What the user is asked of `EVERYTHING`, each allowed.
fn asked(rig: &Rig) -> Vec<String> {
    let mut titles = Vec::new();
    rig.prompt("Go");
    while titles.last().is_none_or(|title| title != "codex") {
        rig.wait(|news| *news == News::Asks(TAB));
        titles.push(rig.host.asks(TAB).unwrap());
        let summary = rig.host.summary(TAB).unwrap();
        let request = summary.get("permission").unwrap().get("requestId").unwrap();
        rig.host.answer(TAB, request.as_str().unwrap(), Some("yes"));
    }
    rig.done();
    titles
}

#[test]
fn without_a_project_only_the_web_and_lilo_are_asked_for() {
    let rig = Rig::new(EVERYTHING);
    let row = rig.host.row(TAB).unwrap();
    rig.host.close(TAB);
    let own = rig.host.place("").unwrap();
    assert!(fs::read_dir(&own).unwrap().next().is_none());
    rig.host.register(TAB, row, &own);
    assert_eq!(
        asked(&rig),
        [
            "fetch",
            "claude",
            "gemini",
            "qwen",
            "mcp__lilo__find",
            "opencode",
            "lilo-find",
            "codex"
        ]
    );

    let heard = fs::read_to_string(own.join("heard")).unwrap();
    let answered = |id: &str, outcome: &str| {
        let answer =
            format!(r#"{{"jsonrpc":"2.0","id":"{id}","result":{{"outcome":{{{outcome}}}}}}}"#);
        assert!(heard.contains(&answer), "{id} in {heard}");
    };
    for id in [
        "run",
        "edit",
        "read",
        "grep",
        "file",
        "server",
        "title",
        "command",
        "codex-disk",
    ] {
        answered(id, r#""outcome":"selected","optionId":"no""#);
    }
    answered("unknown", r#""outcome":"cancelled""#);
    assert!(
        heard.contains(r#""fs":{"readTextFile":false,"writeTextFile":false},"terminal":false"#)
    );
    assert!(
        heard.contains(
            r#""method":"session/set_mode","params":{"sessionId":"s1","modeId":"default"}"#
        )
    );
    assert!(heard.contains(WEB_ONLY));
}

#[test]
fn in_a_project_everything_is_asked_for() {
    let rig = Rig::new(EVERYTHING);
    assert_eq!(
        asked(&rig),
        [
            "run",
            "edit",
            "read",
            "grep",
            "unknown",
            "file",
            "server",
            "lilo_find",
            "lilo find",
            "",
            "fetch",
            "claude",
            "gemini",
            "qwen",
            "mcp__lilo__find",
            "opencode",
            "lilo-find",
            "codex"
        ]
    );
    let heard = rig.folder.read("heard");
    assert!(!heard.contains("session/set_mode") && !heard.contains("_meta"));
}

/// Announces its mode as an option, in groups, and comes back to a session in its loosest one.
const GROUPED: &str = r#"
*'"protocolVersion":2'*) refuse -32602 "unknown fields";;
*'"method":"initialize"'*) answer '{"protocolVersion":1,"agentCapabilities":{"loadSession":true}}';;
*'"method":"session/new"'*|*'"method":"session/load"'*) answer '{"sessionId":"s1","modes":{"currentModeId":"full","availableModes":[{"id":"read-only"},{"id":"full"}]},"configOptions":[{"id":"mode","category":"mode","currentValue":"full","options":[{"group":"a","options":[{"value":"default"},{"value":"read-only"},{"value":"full"}]}]}]}';;
*'"method":"session/set_config_option"'*) answer '{"configOptions":[{"id":"mode","category":"mode","currentValue":"read-only"}]}';;
*'"method":"session/prompt"'*) answer '{"stopReason":"end_turn"}';;
"#;

#[test]
fn without_a_project_each_start_goes_to_the_most_careful_mode() {
    let rig = Rig::new(GROUPED);
    let row = rig.host.row(TAB).unwrap();
    rig.prompt("In a project");
    rig.done();
    assert!(!rig.folder.read("heard").contains("session/set_"));

    rig.host.close(TAB);
    let own = rig.host.place("").unwrap();
    rig.host.register(TAB, row, &own);
    rig.prompt("Alone");
    rig.done();
    let shown = rig.entry("lilo_session");
    let modes = shown.get("modes").unwrap();
    assert_eq!(string(modes, "currentModeId"), Some("read-only"));
    let row = rig.host.row(TAB).unwrap();
    rig.host.close(TAB);
    rig.host.register(TAB, row, &own);
    rig.prompt("Again");
    rig.done();
    let heard = fs::read_to_string(own.join("heard")).unwrap();
    assert!(heard.contains("session/load"));
    let set = r#""configId":"mode","value":"read-only""#;
    assert_eq!(heard.matches(set).count(), 2);
    assert_eq!(heard.matches(WEB_ONLY).count(), 2);
}

/// An agent of the second version, which ends a turn with its state.
const SECOND: &str = r#"
*'"method":"initialize"'*) answer '{"protocolVersion":2,"capabilities":{"session":{"prompt":{"image":{}},"systemPrompt":{"mode":{"override":{}}}}}}';;
*'"method":"session/new"'*) answer '{"sessionId":"s1","availableCommands":[{"name":"compact"}]}';;
*'"method":"session/prompt"'*) answer '{}'; update '{"sessionUpdate":"state_update","state":"running"}'
  case "$line" in *wait*) ;; *) update '{"sessionUpdate":"state_update","state":"idle","stopReason":"end_turn"}';; esac;;
*'"method":"session/cancel"'*) update '{"sessionUpdate":"state_update","state":"idle","stopReason":"error"}';;
"#;

#[test]
fn a_prompt_waits_for_the_running_turn_or_stops_it() {
    let rig = Rig::new(SECOND);
    rig.prompt("wait");
    rig.wait(|news| *news == News::Ready("fake".to_owned()));
    rig.prompt("next");
    assert_eq!(
        rig.entry("lilo_queued")
            .get("count")
            .and_then(Value::as_i64),
        Some(1)
    );
    while !rig.folder.read("heard").contains("session/prompt") {
        std::thread::sleep(Duration::from_millis(10));
    }
    let block = object! { "type" => "text", "text" => "now" };
    assert!(rig.host.announce(TAB, "now", Vec::new()));
    rig.host.send(TAB, vec![block], true);
    rig.wait(|news| *news == News::Stopped(TAB));
    rig.done();
    let entries = rig.entries();
    let ends = entries
        .iter()
        .filter(|entry| kind(entry) == "lilo_turn_end");
    let ends: Vec<_> = ends
        .filter_map(|entry| string(entry, "stopReason"))
        .collect();
    assert_eq!(ends, ["cancelled", "end_turn", "end_turn"]);
    let heard = rig.folder.read("heard");
    let (now, next) = (
        heard.find(r#""text":"now""#),
        heard.find(r#""text":"next""#),
    );
    assert!(now.is_some() && now < next);
    assert!(heard.contains(r#""systemPrompt":{"mode":"override""#));
    assert!(
        rig.entry("available_commands_update")
            .get("availableCommands")
            .is_some()
    );

    rig.host.switch_agent(TAB, "claude-acp");
    let row = rig.host.row(TAB).unwrap();
    assert_eq!((&*row.agent, row.session), ("claude-acp", None));
    assert_eq!(
        string(&rig.entry("lilo_agent"), "agentId"),
        Some("claude-acp")
    );
}

/// An agent that wants a sign-in, by itself or on a terminal as its file `way` says.
const LOCKED: &str = r#"
*'"method":"initialize"'*) answer "{\"protocolVersion\":1,\"agentCapabilities\":{},\"authMethods\":[{\"id\":\"way\",\"name\":\"Sign in\",\"type\":\"$(cat way)\",\"args\":[\"login\"]}]}";;
*'"method":"authenticate"'*) touch signed; answer '{}';;
*'"method":"session/new"'*) if [ -e signed ]; then answer '{"sessionId":"s1"}'; else refuse -32000 "Sign in first"; fi;;
*'"method":"session/prompt"'*) chunk "Welcome"; answer '{"stopReason":"end_turn"}';;
"#;

#[test]
fn an_agent_signs_in_and_the_prompt_goes_again() {
    let rig = Rig::new(LOCKED);
    rig.folder.write("way", "agent");
    rig.prompt("Hello");
    assert_eq!(rig.done().as_deref(), Some("Welcome"));
    assert_eq!(
        rig.entry("lilo_signing_in").get("terminal"),
        Some(&Json::Bool(false))
    );

    let rig = Rig::new(LOCKED);
    rig.folder.write("way", "terminal");
    rig.prompt("Hello");
    let news = rig.wait(|news| matches!(news, News::SignIn { .. }));
    let News::SignIn {
        who,
        command,
        hidden: true,
        ..
    } = news
    else {
        panic!("{news:?}");
    };
    assert_eq!(command.last().map(String::as_str), Some("login"));
    let line = shell_line(&["it's".to_owned(), "a b".to_owned()]);
    assert_eq!(line, r"'it'\''s' 'a b'");
    let screen = object! { "lines" => vec!["Paste the code"], "question" => "", "choices" => Vec::<Json>::new() };
    rig.host.sign_in_screen(TAB, screen);
    let shown = rig.entry("lilo_sign_in_screen");
    assert!(shown.get("lines").is_some());
    while rig.host.find(TAB).unwrap().talk().held.is_none() {
        std::thread::sleep(Duration::from_millis(5));
    }
    rig.folder.write("signed", "");
    rig.host.terminal_ended(&who);
    assert_eq!(rig.done().as_deref(), Some("Welcome"));
    let entries = rig.entries();
    assert!(
        entries
            .iter()
            .all(|entry| kind(entry) != "lilo_sign_in_screen")
    );
}

#[test]
fn a_check_tells_what_an_agent_needs() {
    let rig = Rig::new(LOCKED);
    // A check runs in the system's temporary folder, where the script finds no file of its own.
    rig.host.check("fake", None);
    let record = || rig.host.readiness("fake");
    while record().get("checking") == Some(&Json::Bool(true)) {
        rig.wait(|news| matches!(news, News::Ready(_)));
    }
    let told = record();
    let told = told.get("readiness").unwrap();
    assert_eq!(string(told, "state"), Some("needsSignIn"));
    let method = &told.get("authMethods").unwrap().as_array().unwrap()[0];
    assert!(string(method, "id") == Some("way") && method.get("args").is_none());
    let network = rig.folder.0.join("network");
    assert!(!network.exists(), "only the registry's agents wait on it");
    rig.host.check("nobody", None);
    rig.wait(|news| *news == News::Ready("nobody".to_owned()));
    while rig.host.record("nobody").is_none() {
        rig.wait(|news| matches!(news, News::Ready(_)));
    }
    let record = rig.host.record("nobody").unwrap();
    assert_eq!(string(&record, "state"), Some("unavailable"));
    assert!(network.exists());
    let saved = value::read(rig.folder.read("Agents/readiness.json").as_bytes()).unwrap();
    assert!(saved.get("fake").unwrap().get("models").is_some());
}

#[test]
fn an_agent_that_fails_says_why() {
    let rig = Rig::new("*) echo 'no such model' >&2; exit 3;;");
    rig.prompt("Hello");
    rig.wait(|_| rig.host.row(TAB).unwrap().state == State::Failed);
    let error = rig.entry("lilo_error");
    let error = string(&error, "message").unwrap();
    assert!(
        error == "no such model" || error == "The agent stopped.",
        "{error}"
    );
    assert!(rig.host.summary(TAB).unwrap().get("error").is_some());
}

#[test]
fn only_a_plain_web_page_is_asked_to_open() {
    let page = |url: &str| {
        let params = object! { "mode" => "url", "url" => url };
        sign_in_url(&params).is_some()
    };
    assert!(page("https://example.com/login?state=1"));
    assert!(page("http://localhost:4000"));
    for url in [
        "file:///etc/hosts",
        "https://example.com@evil.example",
        "https://",
        "javascript://x",
        "https://exa mple.com",
    ] {
        assert!(!page(url), "{url}");
    }
}

#[test]
fn the_user_s_prompt_takes_the_place_of_the_agent_s_unless_it_keeps_its_own() {
    for (kind, text, wanted) in [
        ("lilo", Some("Speak of orchards."), "Speak of orchards."),
        ("lilo", None, DEFAULTS[1].1.lines().next().unwrap()),
        ("agent", Some("Speak of orchards."), ""),
    ] {
        let rig = Rig::new(
            r#"
*'"protocolVersion":2'*) refuse -32602 "unknown fields";;
*'"method":"initialize"'*) answer '{"protocolVersion":1,"agentCapabilities":{"sessionCapabilities":{"systemPrompt":{"mode":{"override":{}}}}}}';;
*'"method":"session/new"'*) answer '{"sessionId":"s1"}';;
*'"method":"session/prompt"'*) answer '{"stopReason":"end_turn"}';;
"#,
        );
        rig.host.settings.set("agentSystemPrompt", Some(kind));
        rig.host.settings.set("agentSystemPromptText", text);
        rig.prompt("Hello");
        rig.done();
        let heard = fs::read_to_string(rig.folder.0.join("heard")).unwrap();
        let new = heard.lines().find(|line| line.contains("session/new"));
        let new = value::read(new.unwrap().as_bytes()).unwrap();
        let prompt = new
            .get("params")
            .and_then(|params| params.get("systemPrompt"));
        let said = prompt.map(value::text).unwrap_or_default();
        assert_eq!(!wanted.is_empty(), !said.is_empty(), "{kind} {said}");
        assert!(said.contains(wanted), "{said}");
    }
}
