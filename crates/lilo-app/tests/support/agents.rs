//! Local agents that drive the browser, and conversations with one: a script of the test's own, in a home of its own.
use super::{Browser, Result, WAIT, WindowApp, json};
use lilo_core::handler::tabs::format_id;
use std::{fs, os::unix::fs::PermissionsExt as _, path::Path};

/// Speaks the protocol's first version. A prompt asks for a permission, one of a survey for a form, one of a visit for a
/// page, and one to prune writes in the project. `login` is its sign-in on a terminal.
pub const AGENT: &str = r#"#!/bin/sh
say() { printf '%s\n' "$1"; }
answer() { say "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":$1}"; }
chunk() { say "{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{\"sessionId\":\"s\",\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"$1\"}}}}"; }
model() { printf '%s' "{\"id\":\"model\",\"name\":\"Model\",\"category\":\"model\",\"type\":\"select\",\"currentValue\":\"$1\",\"options\":[{\"value\":\"small\",\"name\":\"Small\"},{\"value\":\"large\",\"name\":\"Large\"}]}"; }
if [ "$1" = login ]; then echo 'Paste the code'; read code; exit 0; fi
while IFS= read -r line; do
printf '%s\n' "$line" >> "$(dirname "$0")/heard"
id=$(printf '%s' "$line" | sed -n 's/^{"jsonrpc":"2.0","id":\([0-9]*\).*/\1/p')
case "$line" in
*'"protocolVersion":2'*) say "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32602,\"message\":\"unknown\"}}";;
*'"method":"initialize"'*) answer '{"protocolVersion":1,"agentCapabilities":{"loadSession":true},"authMethods":[{"id":"code","name":"Code","type":"terminal","args":["login"]}]}';;
*'"method":"session/new"'*|*'"method":"session/load"'*) answer '{"sessionId":"s","modes":{"currentModeId":"ask","availableModes":[{"id":"ask","name":"Ask"},{"id":"code","name":"Code"}]},"configOptions":['"$(model small)"'],"availableCommands":[{"name":"plant","description":"Plants a tree"}]}';;
*'"method":"session/set_config_option"'*) answer "{\"configOptions\":[$(model "$(printf '%s' "$line" | sed -n 's/.*"value":"\([^"]*\)".*/\1/p')")]}";;
*'prune the trees'*) sleep 0.5; echo pruned > notes.md; echo cut > branches.md
  say '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"tool_call","toolCallId":"edit","title":"Edit notes.md","kind":"edit","status":"completed"}}}'
  answer '{"stopReason":"end_turn"}';;
*'survey the trees'*) turn=$id
  say '{"jsonrpc":"2.0","id":"form","method":"elicitation/create","params":{"sessionId":"s","mode":"form","message":"Which trees?","requestedSchema":{"type":"object","properties":{"kind":{"type":"string"}}}}}';;
*'visit http'*) turn=$id; page=$(printf '%s' "$line" | sed -n 's/.*visit \(http[^" ]*\).*/\1/p')
  say "{\"jsonrpc\":\"2.0\",\"id\":\"page\",\"method\":\"elicitation/create\",\"params\":{\"sessionId\":\"s\",\"mode\":\"url\",\"elicitationId\":\"e\",\"message\":\"See the gate\",\"url\":\"$page\"}}";;
*'"method":"session/prompt"'*) turn=$id; chunk Working
  say '{"jsonrpc":"2.0","id":"may","method":"session/request_permission","params":{"toolCall":{"title":"Run make"},"options":[{"optionId":"yes","kind":"allow_once"}]}}';;
*'"id":"may"'*|*'"id":"form"'*|*'"id":"page"'*) id=$turn; chunk Done; answer '{"stopReason":"end_turn"}';;
*'"id":'*) answer '{}';;
esac
done
"#;

pub fn send(b: &Browser, action: &str, payload: &str) -> Result<()> {
    b.command(action, &json::parse(payload)?)
}

pub fn set(b: &Browser, key: &str, value: &str) {
    let mut message = br#"{"action":"setSetting","payload":{"key":"#.to_vec();
    json::string(&mut message, key);
    message.extend_from_slice(br#","value":"#);
    json::string(&mut message, value);
    message.extend_from_slice(b"}}");
    b.post("core", std::str::from_utf8(&message).unwrap());
}

/// What the front conversation shows of `key`, as text.
pub fn told(b: &Browser, key: &str) -> Option<String> {
    let rows = b.conversations();
    let row = json::parse(rows.first()?).ok()?;
    let value = row.get(key)?;
    Some(
        value
            .as_str()
            .map_or_else(|| value.to_string(), str::to_owned),
    )
}

pub fn reaches(b: &Browser, app: &WindowApp, state: &str, asks: bool) {
    let there =
        || told(b, "state").as_deref() == Some(state) && told(b, "permission").is_some() == asks;
    let done = app.run_until(WAIT, there);
    assert!(done, "not {state}: {:?}", b.conversations());
}

fn control(b: &Browser, home: &Path) -> Result<()> {
    fs::create_dir_all(home.join(".cursor"))?;
    set(b, "agentControlEnabled", "true");
    assert!(b.serves_agents());
    send(b, "getAgentActivity", "{}")?;
    send(b, "getAgentClients", "{}")?;
    send(b, "previewAgentClient", r#"{"client":"cursor"}"#)?;
    send(b, "setAgentClientPermission", r#"{"key":"*","mode":"ask"}"#)?;
    // No question has this name: nothing is let in.
    send(
        b,
        "agentControlResponse",
        r#"{"requestId":"none","granted":true}"#,
    )?;
    send(b, "revokeAgentClient", r#"{"name":"nobody"}"#)?;
    send(b, "getAgentActionLog", "{}")?;
    Ok(())
}

pub fn exercise(b: &Browser, app: &WindowApp, url: &str, root: &Path) -> Result<()> {
    let home = root.join("agents-home");
    let project = home.join("project");
    fs::create_dir_all(&project)?;
    fs::write(project.join("notes.md"), "Hello")?;
    let agent = home.join("agent");
    fs::write(&agent, AGENT)?;
    fs::set_permissions(&agent, fs::Permissions::from_mode(0o755))?;
    // The user's own configurations stay out of reach.
    b.import_from(&home);
    control(b, &home)?;
    let config = home.join(".cursor/mcp.json");
    send(b, "connectAgentClient", r#"{"client":"cursor"}"#)?;
    assert!(app.run_until(WAIT, || config.exists()), "no entry written");
    send(b, "removeAgentClient", r#"{"client":"cursor"}"#)?;
    let gone = || fs::read_to_string(&config).is_ok_and(|text| !text.contains("lilo-mcp"));
    assert!(app.run_until(WAIT, gone), "the entry stayed");

    let source = b.active();
    let command = format!(
        r#"[{{"id":"fake","name":"Fake","executable":"{}"}}]"#,
        agent.display()
    );
    set(b, "agentCommands", &command);
    set(b, "agentsEnabled", "true");
    set(b, "agentConversationPlacement", "tab");
    assert_eq!(
        b.menu_state("askAgent").map(|state| state.enabled),
        Some(true)
    );
    b.choose("askAgent");
    send(b, "loadConversations", "{}")?;
    send(b, "loadAgentCatalog", "{}")?;
    send(b, "checkAgent", r#"{"agentId":"fake"}"#)?;
    let heard = || fs::read_to_string(home.join("heard")).unwrap_or_default();
    assert!(
        app.run_until(WAIT, || heard().contains("session/new")),
        "no check: {:?}",
        heard()
    );

    let cwd = project.display();
    send(
        b,
        "startConversation",
        &format!(
            r#"{{"agentId":"fake","cwd":"{cwd}","text":"Fix it","attachments":[{{"kind":"file","path":"{cwd}/notes.md"}}]}}"#
        ),
    )?;
    reaches(b, app, "busy", true);
    let tab = b.active().unwrap();
    assert_ne!(Some(tab), source);
    let key = format_id(tab);
    let on = |fields: &str| format!(r#"{{"tabId":"{key}"{fields}}}"#);
    assert!(heard().contains(r#""text":"Hello""#), "the file went along");
    send(b, "showConversation", &on(""))?;
    let request = told(b, "permission").unwrap();
    let request = json::parse(&request)?;
    let request = request
        .get("requestId")
        .and_then(json::Value::as_str)
        .unwrap();
    send(
        b,
        "answerConversation",
        &on(&format!(r#","requestId":"{request}","optionId":"yes""#)),
    )?;
    reaches(b, app, "idle", false);

    send(b, "sendConversationPrompt", &on(r#","text":"Again""#))?;
    reaches(b, app, "busy", true);
    send(b, "cancelConversation", &on(""))?;
    reaches(b, app, "idle", false);
    send(b, "setConversationMode", &on(r#","modeId":"code""#))?;
    assert!(app.run_until(WAIT, || heard().contains("session/set_mode")));
    send(
        b,
        "setConversationConfig",
        &on(r#","configId":"effort","value":"high""#),
    )?;
    send(b, "loadConversationCommands", &on(""))?;
    let search = format!(r#"{{"cwd":"{cwd}","query":"notes"}}"#);
    send(b, "searchConversationFiles", &search)?;
    send(b, "restoreConversation", &on(r#","checkpoint":0"#))?;
    send(
        b,
        "undoConversationFile",
        &on(r#","path":"notes.md","checkpoint":0"#),
    )?;
    send(
        b,
        "answerConversationQuestion",
        &on(r#","requestId":"none","action":"cancel""#),
    )?;

    // The agent's own sign-in, on a terminal behind the conversation.
    send(b, "authenticateConversation", &on(r#","methodId":"code""#))?;
    reaches(b, app, "busy", false);
    app.run_until(std::time::Duration::from_millis(500), || false);
    send(b, "answerConversationSignIn", &on(r#","text":"1234\r""#))?;
    reaches(b, app, "idle", false);
    send(b, "openConversationSignInTerminal", &on(""))?;
    send(b, "openConversationChanges", &on(""))?;

    // A block of the thread opens as a page, which closes and comes back with the conversation.
    let block = on(r#","code":"<title>Preview</title>","language":"html""#);
    send(b, "previewConversationArtifact", &block)?;
    let preview = b.active().unwrap();
    assert_ne!(preview, tab);
    super::loaded(b, app, ".html", "Preview");
    send(b, "switchTab", &format!(r#"{{"id":"{key}"}}"#))?;
    send(b, "navigate", &format!(r#"{{"url":"{url}beside"}}"#))?;
    assert_ne!(b.active(), Some(tab), "a conversation keeps its tab");
    super::loaded(b, app, "/beside", "Loaded");
    let beside = b.active().unwrap();
    send(
        b,
        "switchConversationAgent",
        &on(r#","agentId":"claude-acp""#),
    )?;
    assert!(app.run_until(WAIT, || told(b, "agentId").as_deref() == Some("claude-acp")));
    send(b, "showConversation", &on(r#","visible":false"#))?;
    send(b, "closeTab", &format!(r#"{{"id":"{key}"}}"#))?;
    assert!(b.conversations().is_empty());

    send(
        b,
        "closeTab",
        &format!(r#"{{"id":"{}"}}"#, format_id(beside)),
    )?;
    if let Some(source) = source {
        send(
            b,
            "switchTab",
            &format!(r#"{{"id":"{}"}}"#, format_id(source)),
        )?;
    }

    set(b, "agentsEnabled", "false");
    set(b, "agentControlEnabled", "false");
    assert!(!b.serves_agents());
    assert_eq!(
        b.menu_state("askAgent").map(|state| state.enabled),
        Some(false)
    );
    Ok(())
}
