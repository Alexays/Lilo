//! An agent of the user's own that drives the browser over Lilo's socket: its entry in its app's configuration, what
//! the user is asked, what it does to a page, what is noted of it, and its end.
use super::{
    Browser, Result, Value, WAIT, WindowApp,
    agents::set,
    desk::Desk,
    fixture, json,
    terminals::{rows, text},
};
use crate::restore::probe;
use std::{
    cell::RefCell,
    fs,
    io::{BufRead as _, BufReader, Write as _},
    os::unix::net::UnixStream,
    path::Path,
    sync::mpsc::{Receiver, channel},
};
use stitch_sdk::Context;

const PAGE: &str = concat!(
    "<title>Orchard</title><body><button style='width:300px;height:200px'>Delete the orchard</button><script>",
    "let n=0;document.querySelector('button').onclick=()=>document.title='Deleted '+ ++n</script></body>"
);

/// The agent's end of the socket.
struct Agent<'a> {
    app: &'a WindowApp,
    out: UnixStream,
    lines: Receiver<String>,
    asked: usize,
}

impl<'a> Agent<'a> {
    fn connect(app: &'a WindowApp, root: &Path) -> Result<Self> {
        let out = UnixStream::connect(root.join("agent.sock"))?;
        let heard = BufReader::new(out.try_clone()?);
        let (tell, lines) = channel();
        std::thread::spawn(move || {
            for line in heard.lines().map_while(std::io::Result::ok) {
                let _ = tell.send(line);
            }
        });
        let mut agent = Self {
            app,
            out,
            lines,
            asked: 0,
        };
        agent.request(
            "initialize",
            r#"{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"cursor"}}"#,
        )?;
        assert!(agent.answer().contains("serverInfo"));
        Ok(agent)
    }

    fn request(&mut self, method: &str, params: &str) -> Result<()> {
        self.asked += 1;
        let id = self.asked;
        Ok(writeln!(
            self.out,
            r#"{{"jsonrpc":"2.0","id":{id},"method":"{method}","params":{params}}}"#
        )?)
    }

    fn answer(&self) -> String {
        let mut line = None;
        self.app.run_until(WAIT, || {
            line = self.lines.try_recv().ok();
            line.is_some()
        });
        line.expect("the agent gets no answer")
    }

    fn call(&mut self, tool: &str, arguments: &str) -> Result<()> {
        let call = format!(r#"{{"name":"{tool}","arguments":{arguments}}}"#);
        self.request("tools/call", &call)
    }

    fn done(&mut self, tool: &str, arguments: &str) -> Result<String> {
        self.call(tool, arguments)?;
        Ok(self.answer())
    }

    /// Whether the connection is over.
    fn ended(&self) -> bool {
        let over = Err(std::sync::mpsc::TryRecvError::Disconnected);
        self.app.run_until(WAIT, || self.lines.try_recv() == over)
    }
}

/// The digits that follow `before`.
fn number<'a>(answer: &'a str, before: &str) -> &'a str {
    let rest = answer.split(before).nth(1);
    let rest = rest.unwrap_or_else(|| panic!("no {before} in {answer}"));
    let end = rest.find(|c: char| !c.is_ascii_digit());
    &rest[..end.unwrap_or(rest.len())]
}

pub fn exercise(b: &Browser, app: &WindowApp, root: &Path) -> Result<()> {
    let desk = Desk::take(b, app);
    let home = root.join("control-home");
    fs::create_dir_all(home.join(".cursor"))?;
    // The user's own configurations stay out of reach.
    b.import_from(&home);
    set(b, "agentControlEnabled", "true");
    let context = Context::new()?;
    let observer = RefCell::new(probe::watch(&context)?);
    let hears = |name: &str, holds: &dyn Fn(&Value<'_>) -> bool| {
        observer.borrow_mut().hear(app, name, holds);
    };
    let run = |action: &str, payload: &str| b.command(action, &json::parse(payload)?);
    let configured = |on: bool| {
        move |e: &Value<'_>| {
            let mut clients = rows(e, "clients").iter();
            let cursor = clients.find(|client| text(client, "id") == "cursor");
            cursor.is_some_and(|c| c.get("configured").is_some_and(Value::truthy) == on)
        }
    };

    // The entry in the app's configuration: seen before it is written, copied, written, shown.
    let config = home.join(".cursor/mcp.json");
    run("getAgentClients", "{}")?;
    hears("agentClientsLoaded", &configured(false));
    run("previewAgentClient", r#"{"client":"cursor"}"#)?;
    hears("agentClientPreview", &|e| {
        let mut lines = rows(e, "lines").iter();
        text(e, "client") == "cursor"
            && text(e, "path").ends_with(".cursor/mcp.json")
            && lines.any(|line| text(line, "text").contains("lilo-mcp"))
    });
    assert!(!config.exists());
    run("copyAgentClientEntry", r#"{"client":"cursor"}"#)?;
    run("connectAgentClient", r#"{"client":"cursor"}"#)?;
    hears("agentClientsLoaded", &configured(true));
    run("revealAgentClientConfig", r#"{"client":"cursor"}"#)?;
    let made = desk.made(2);
    assert!(made[0].0 == "copy" && String::from_utf8_lossy(&made[0].2).contains("lilo-mcp"));
    assert_eq!((made[1].0, Path::new(&made[1].1)), ("reveal", &*config));
    assert!(fs::read_to_string(&config)?.contains("lilo-mcp"));

    // Nothing is done before the user answers, nor after a no.
    let question = RefCell::new(String::new());
    let asks = |holds: &dyn Fn(&Value<'_>) -> bool| {
        hears("agentControlRequested", &|e| {
            text(e, "requestId").clone_into(&mut question.borrow_mut());
            text(e, "clientName") == "Cursor" && holds(e)
        });
    };
    let respond = |granted: bool, more: &str| {
        let id = question.borrow().clone();
        let answer = format!(r#"{{"requestId":"{id}","granted":{granted}{more}}}"#);
        run("agentControlResponse", &answer)?;
        hears("permissionRequestClosed", &|e| text(e, "requestId") == id);
        Result::Ok(())
    };
    let look = r#"{"createIfEmpty":true,"title":"Harvest"}"#;
    let mut refused = Agent::connect(app, root)?;
    asks(&|_| true);
    let answer = refused.done("tabs_context_mcp", look)?;
    assert!(answer.contains("waiting for the user"), "{answer}");
    respond(false, "")?;
    let mut answer = String::new();
    for _ in 0..50 {
        answer = refused.done("tabs_context_mcp", look)?;
        if answer.contains("did not allow") {
            break;
        }
    }
    assert!(answer.contains("did not allow"), "{answer}");
    drop(refused);

    // Let in, it works in a folder of its own while the user's tab stays.
    let front = b.active();
    let mut agent = Agent::connect(app, root)?;
    asks(&|_| true);
    respond(true, "")?;
    let working = |e: &Value<'_>| {
        let clients = rows(e, "clients");
        clients.len() == 1 && text(&clients[0], "name") == "cursor"
    };
    hears("agentActivity", &working);
    let answer = agent.done("tabs_context_mcp", look)?;
    let tab = number(&answer, r#"\"tabId\":"#);
    hears("agentActivity", &|e| {
        working(e) && rows(&rows(e, "clients")[0], "spaceIds").len() == 1
    });
    assert_eq!(b.active(), front);
    let url = fixture::serve(PAGE.as_bytes())?;
    let on = |more: &str| format!(r#"{{"tabId":{tab}{more}}}"#);
    let answer = agent.done("navigate", &on(&format!(r#","url":"{url}""#)))?;
    assert!(!answer.contains("isError"), "{answer}");
    let found = agent.done("find", &on(r#","query":"orchard""#))?;
    let click = format!(
        r#","action":"left_click","ref":"ref_{}""#,
        number(&found, "ref_")
    );

    // What deletes is asked about each time, until its site is trusted.
    let consequence = |e: &Value<'_>| {
        let action = e.get("action").unwrap();
        text(action, "kind") == "click"
            && text(action, "label").contains("Delete the orchard")
            && text(action, "site") == "127.0.0.1"
            && text(action, "tab") == "Orchard"
    };
    agent.call("computer", &on(&click))?;
    asks(&consequence);
    respond(false, "")?;
    let answer = agent.answer();
    assert!(answer.contains("declined"), "{answer}");
    let shown = agent.done("tabs_context_mcp", look)?;
    assert!(shown.contains("Orchard"), "{shown}");
    agent.call("computer", &on(&click))?;
    asks(&consequence);
    respond(true, r#","alwaysAllowSite":"127.0.0.1""#)?;
    let answer = agent.answer();
    assert!(!answer.contains("isError"), "{answer}");
    let answer = agent.done("computer", &on(&click))?;
    assert!(!answer.contains("isError"), "{answer}");
    let title = agent.done("javascript_tool", &on(r#","text":"document.title""#))?;
    assert!(title.contains("Deleted 2"), "{title}");
    run("getAgentActivity", "{}")?;
    hears("agentActivity", &working);

    // How it acts, what it did, and its end.
    run(
        "setAgentClientPermission",
        r#"{"key":"cursor","act":"sites","sites":["a.example"]}"#,
    )?;
    hears("agentClientsLoaded", &|e| {
        let own = e.get("permissions").and_then(|all| all.get("cursor"));
        let allowed = rows(e, "allowed");
        assert_eq!(text(&allowed[0], "displayName"), "Cursor");
        own.is_some_and(|own| {
            text(own, "act") == "sites" && rows(own, "sites")[0].as_str() == Some("a.example")
        })
    });
    run("getAgentActionLog", "{}")?;
    hears("agentActionLog", &|e| {
        let client = &rows(e, "clients")[0];
        let calls = rows(client, "calls");
        let refused = |call: &Value<'_>| {
            text(call, "tool") == "computer"
                && text(call, "code") == "needs_user"
                && text(call, "host") == "127.0.0.1"
        };
        text(client, "name") == "Cursor"
            && calls.iter().any(refused)
            && calls.iter().any(|call| text(call, "tool") == "navigate")
    });
    run("openAgentActionLog", "{}")?;
    let folder = root.join("Agents/Actions");
    assert_eq!(Path::new(&desk.takes("open").0), folder);
    assert!(folder.join("client-cursor.jsonl").exists());
    run("revokeAgentClient", r#"{"name":"cursor"}"#)?;
    hears("agentClientsLoaded", &|e| {
        rows(e, "allowed").is_empty()
            && e.get("permissions")
                .is_none_or(|all| all.get("cursor").is_none())
    });
    assert!(agent.ended(), "the agent is still connected");
    hears("agentActivity", &|e| rows(e, "clients").is_empty());

    run("removeAgentClient", r#"{"client":"cursor"}"#)?;
    hears("agentClientsLoaded", &configured(false));
    set(b, "agentControlEnabled", "false");
    assert!(!b.serves_agents());
    assert_eq!(b.active(), front);
    Ok(())
}
