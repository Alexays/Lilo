//! A conversation as its user has it: asked from a page, on a card over it, with the agent's questions, options, files
//! and sign-in, and what it changed put back.
use super::{
    Browser, Result, Value, WAIT, WindowApp,
    agents::{AGENT, reaches, set, told},
    desk::Desk,
    fixture, json, loaded,
    terminal::{git, printed},
    terminals::{rows, shell, text},
    tools::ask,
    visibility::address,
};
use crate::restore::probe;
use lilo_core::handler::tabs::format_id;
use std::{
    cell::RefCell, fs, os::unix::fs::PermissionsExt as _, path::Path, path::PathBuf, time::Duration,
};
use stitch_sdk::Context;

const PAGE: &str = "<title>Orchard</title><body><p>Apple and pear</p></body>";

/// The question the front conversation waits on.
fn question(b: &Browser) -> Result<String> {
    let asked = told(b, "permission").ok_or("nothing is asked")?;
    let asked = json::parse(&asked)?;
    assert!(asked.get("question").is_some_and(Value::truthy));
    Ok(text(&asked, "requestId").to_owned())
}

/// A program of the user's own that speaks for an agent, in a folder of its own.
fn agent(home: &Path, name: &str) -> Result<PathBuf> {
    let agent = home.join(name).join("agent");
    fs::create_dir_all(home.join(name))?;
    fs::write(&agent, AGENT)?;
    fs::set_permissions(&agent, fs::Permissions::from_mode(0o755))?;
    Ok(agent)
}

pub fn exercise(b: &Browser, app: &WindowApp, root: &Path) -> Result<()> {
    let desk = Desk::take(b, app);
    let home = root.join("talk-home");
    let project = home.join("project");
    fs::create_dir_all(&project)?;
    fs::write(project.join("notes.md"), "Hello\n")?;
    git(&project, &["init", "-q", "-b", "main"])?;
    git(&project, &["add", "."])?;
    git(&project, &["commit", "-qm", "first"])?;
    let (fake, other) = (agent(&home, "fake")?, agent(&home, "other")?);
    b.import_from(&home);
    b.terminals_in(&shell(&home)?, &home);
    // Read from here, the list of known agents is not asked of the web.
    fs::create_dir_all(root.join("Agents"))?;
    fs::write(root.join("Agents/registry.json"), r#"{"agents":[]}"#)?;
    let command = format!(
        r#"[{{"id":"fake","name":"Fake","executable":"{}"}},{{"id":"other","name":"Other","executable":"{}"}}]"#,
        fake.display(),
        other.display()
    );
    set(b, "agentCommands", &command);
    set(b, "agentsLastAgent", "fake");
    set(b, "agentConversationPlacement", "card");
    set(b, "agentsEnabled", "true");
    // Set in the interface's name, which hears of it once it asks.
    b.post("core", r#"{"action":"getSettings"}"#);
    let run = |action: &str, payload: &str| b.command(action, &json::parse(payload)?);
    let heard =
        |agent: &Path| fs::read_to_string(agent.with_file_name("heard")).unwrap_or_default();

    // The Ask bar takes the page and its selection along.
    let web = b.active().unwrap();
    let url = fixture::serve(PAGE.as_bytes())?;
    run("createTab", &format!(r#"{{"url":"{url}orchard"}}"#))?;
    loaded(b, app, "/orchard", "Orchard");
    let source = b.active().unwrap();
    let select = "getSelection().selectAllChildren(document.querySelector('p'))";
    ask(app, b.view().unwrap(), select)?;
    b.choose("askAgent");
    // The bar loads at its first opening: what is typed before that is lost.
    for _ in 0..8 {
        address::type_text(b, "count the trees ")?;
        address::submit(b)?;
        if app.run_until(Duration::from_secs(1), || !b.conversations().is_empty()) {
            break;
        }
    }
    // Without a project, Lilo refuses the command by itself.
    let refused = r#""id":"may","result":{"outcome":{"outcome":"cancelled"}}"#;
    let refuses = app.run_until(WAIT, || heard(&fake).contains(refused));
    assert!(refuses, "not refused: {:?}", b.conversations());
    reaches(b, app, "idle", false);
    let said = heard(&fake);
    assert!(said.contains("count the trees") && said.contains("Apple and pear"));
    assert_eq!(b.active(), Some(source), "the page stays under its card");
    let tab = told(b, "tabId").unwrap();
    run("closeTab", &format!(r#"{{"id":"{tab}"}}"#))?;
    assert!(b.conversations().is_empty());

    let context = Context::new()?;
    let observer = RefCell::new(probe::watch(&context)?);
    let hears = |name: &str, holds: &dyn Fn(&Value<'_>) -> bool| {
        observer.borrow_mut().hear(app, name, holds);
    };
    let updated = |kind: &str, holds: &dyn Fn(&Value<'_>) -> bool| {
        hears("conversationUpdate", &|e| {
            let mut updates = rows(e, "updates").iter();
            updates.any(|update| text(update, "sessionUpdate") == kind && holds(update))
        });
    };
    ask(app, b.view().unwrap(), select)?;
    b.choose("askAgent");
    hears("openAskBar", &|e| text(e, "selection") == "Apple and pear");

    // The agents to choose from, one's state, and its sign-in on a terminal.
    run("loadAgentCatalog", "{}")?;
    hears("agentCatalog", &|e| {
        let mut agents = rows(e, "agents").iter();
        assert!(!rows(e, "projects").is_empty());
        agents.any(|agent| {
            text(agent, "name") == "Fake" && agent.get("command").is_some_and(Value::truthy)
        })
    });
    let checked = |e: &Value<'_>| {
        let ready = e.get("readiness");
        text(e, "agentId") == "fake"
            && !e.get("checking").is_some_and(Value::truthy)
            && ready.is_some_and(|ready| {
                text(ready, "state") == "ready"
                    && text(ready, "currentModel") == "small"
                    && rows(ready, "models").len() == 2
            })
    };
    run("checkAgent", r#"{"agentId":"fake"}"#)?;
    hears("agentReadiness", &|e| {
        e.get("checking").is_some_and(Value::truthy)
    });
    hears("agentReadiness", &checked);
    let signs_in = |shown: Option<lilo_store::tabs::Id>| {
        assert!(app.run_until(WAIT, || b.active() != shown), "no terminal");
        let terminal = printed(b, app, "Paste the code");
        let answer = format!(r#"{{"tabId":"{}","text":"1234\r"}}"#, format_id(terminal));
        run("answerTerminal", &answer)?;
        Result::Ok(terminal)
    };
    run("signInAgent", r#"{"agentId":"fake","methodId":"code"}"#)?;
    let terminal = signs_in(Some(source))?;
    hears("agentReadiness", &|e| {
        e.get("checking").is_some_and(Value::truthy)
    });
    hears("agentReadiness", &checked);
    b.command("closeTab", &crate::payload("id", terminal))?;
    b.command("switchTab", &crate::payload("id", source))?;

    // The project, and a file of it to go with a prompt.
    let cwd = project.display();
    desk.pick(project.to_str());
    run("chooseConversationProject", "{}")?;
    hears("conversationProjectChosen", &|e| {
        Path::new(text(e, "path")) == project
    });
    let search = format!(r#"{{"cwd":"{cwd}","query":"note"}}"#);
    run("searchConversationFiles", &search)?;
    hears("conversationFiles", &|e| {
        text(e, "query") == "note" && rows(e, "files")[0].as_str() == Some("notes.md")
    });

    // A conversation in the project, on a card over the page. The agent asks with a form, then for a page.
    let start = format!(r#"{{"agentId":"fake","cwd":"{cwd}","text":"survey the trees"}}"#);
    run("startConversation", &start)?;
    let talk = RefCell::new(String::new());
    hears("openConversationCard", &|e| {
        text(e, "tabId").clone_into(&mut talk.borrow_mut());
        text(e, "sourceTabId") == format_id(source)
    });
    let talk = talk.into_inner();
    let on = |fields: &str| format!(r#"{{"tabId":"{talk}"{fields}}}"#);
    hears("conversationsChanged", &|e| {
        let row = &rows(e, "conversations")[0];
        text(row, "tabId") == talk && row.get("permission").is_some()
    });
    run("showConversation", &on(""))?;
    hears("conversationOpened", &|e| {
        let mut updates = rows(e, "updates").iter();
        updates.any(|update| text(update, "text") == "survey the trees")
    });
    // Written once the project's files are kept.
    let saved = root.join(format!("Agents/Conversations/{talk}.json"));
    assert!(app.run_until(WAIT, || saved.exists()), "no checkpoint");
    let accept = |more: &str| -> Result<()> {
        let request = question(b)?;
        let fields = format!(r#","requestId":"{request}","action":"accept"{more}"#);
        run("answerConversationQuestion", &on(&fields))
    };
    accept(r#","content":{"kind":"apple"}"#)?;
    updated("lilo_turn_end", &|_| true);
    assert!(heard(&fake).contains(r#""content":{"kind":"apple"}"#));
    let prompt = |text: &str| {
        run(
            "sendConversationPrompt",
            &on(&format!(r#","text":"{text}""#)),
        )
    };
    prompt(&format!("visit {url}gate"))?;
    updated("lilo_sign_in_link", &|update| {
        text(update, "host") == "127.0.0.1" && text(update, "path") == "/gate"
    });
    accept("")?;
    loaded(b, app, "/gate", "Orchard");
    updated("lilo_turn_end", &|_| true);
    b.command("closeTab", &Value::Null)?;
    b.command("switchTab", &crate::payload("id", source))?;

    run("loadConversations", "{}")?;
    hears("conversationsChanged", &|e| {
        let row = &rows(e, "conversations")[0];
        text(row, "agentId") == "fake"
            && text(row, "state") == "idle"
            && !text(row, "spaceName").is_empty()
    });

    // An option of the agent, which its next sessions keep.
    run(
        "setConversationConfig",
        &on(r#","configId":"model","value":"large""#),
    )?;
    updated("config_option_update", &|update| {
        text(&rows(update, "configOptions")[0], "currentValue") == "large"
    });

    // What the agent wrote: one file put back, then all of them.
    let read = |name: &str| fs::read_to_string(project.join(name)).unwrap_or_default();
    // Its end is told out of sight, unless it is not to.
    let ends = |notified: bool| -> Result<()> {
        set(
            b,
            "agentsNotifyDone",
            if notified { "true" } else { "false" },
        );
        run("showConversation", &on(r#","visible":false"#))?;
        desk.notified();
        prompt("prune the trees")?;
        assert!(app.run_until(WAIT, || read("notes.md") == "pruned\n"));
        reaches(b, app, "idle", false);
        app.run_until(Duration::from_millis(300), || false);
        assert_eq!(desk.notified().len(), usize::from(notified));
        run("showConversation", &on(""))
    };
    ends(false)?;
    assert_eq!(
        (&*read("notes.md"), &*read("branches.md")),
        ("pruned\n", "cut\n")
    );
    run(
        "undoConversationFile",
        &on(r#","path":"notes.md","checkpoint":0"#),
    )?;
    updated("lilo_undo", &|update| {
        text(update, "path") == "notes.md" && update.get("ok").is_some_and(Value::truthy)
    });
    assert_eq!(
        (&*read("notes.md"), &*read("branches.md")),
        ("Hello\n", "cut\n")
    );
    ends(true)?;
    run("restoreConversation", &on(r#","checkpoint":0"#))?;
    updated("lilo_notice", &|update| {
        text(update, "notice") == "restored"
    });
    assert_eq!(read("notes.md"), "Hello\n");
    assert!(!project.join("branches.md").exists());
    for more in ["", r#","reveal":true"#] {
        let file = on(&format!(r#","path":"notes.md:3"{more}"#));
        run("openConversationFile", &file)?;
    }
    run("openConversationFile", &on(r#","path":"gone.md""#))?;
    let file = project.join("notes.md");
    let made = desk.made(2);
    let made: Vec<_> = made.iter().map(|did| (did.0, Path::new(&did.1))).collect();
    assert_eq!(made, [("open", &*file), ("reveal", &*file)]);

    // Its sign-in, begun in the thread, goes on in a terminal tab.
    run("authenticateConversation", &on(r#","methodId":"code""#))?;
    updated("lilo_sign_in_screen", &|update| {
        update.to_string().contains("Paste the code")
    });
    run("openConversationSignInTerminal", &on(""))?;
    let terminal = signs_in(Some(source))?;
    reaches(b, app, "idle", false);
    b.command("closeTab", &crate::payload("id", terminal))?;
    b.command("switchTab", &crate::payload("id", source))?;

    // Another agent takes over: its commands are there before a prompt.
    run("switchConversationAgent", &on(r#","agentId":"other""#))?;
    updated("lilo_agent", &|update| text(update, "agentId") == "other");
    run("loadConversationCommands", &on(""))?;
    updated("available_commands_update", &|update| {
        text(&rows(update, "availableCommands")[0], "name") == "plant"
    });
    assert!(heard(&other).contains(r#""method":"session/new""#));

    // The changes since the conversation began, which the interface lays out.
    prompt("prune the trees")?;
    updated("lilo_turn_end", &|_| true);
    drop(observer);
    run("openConversationChanges", &on(""))?;
    let changes = b.peek().unwrap();
    let mut shown = String::new();
    let differs = app.run_until(WAIT, || {
        shown = ask(app, changes, "document.body.innerText").unwrap_or_default();
        let mut words = ["notes.md", "Hello", "pruned", "branches.md"].iter();
        words.all(|word| shown.contains(word))
    });
    assert!(differs, "no difference shown: {shown}");
    run("closePeek", "{}")?;
    // The veil under it fades out, and takes clicks until then.
    app.run_until(Duration::from_millis(500), || false);

    run("closeTab", &format!(r#"{{"id":"{talk}"}}"#))?;
    b.command("closeTab", &crate::payload("id", source))?;
    b.command("switchTab", &crate::payload("id", web))?;
    set(b, "agentsEnabled", "false");
    set(b, "agentCommands", "[]");
    assert!(b.conversations().is_empty());
    Ok(())
}
