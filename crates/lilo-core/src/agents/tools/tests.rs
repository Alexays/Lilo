use super::*;
use crate::agents::{
    log::Log,
    page::tests::{fake, valued},
    scratch::Scratch,
    server::{Greeting, Session},
};
use std::sync::{Mutex, atomic::AtomicUsize};

/// An app of one tab, whose user answers `allows`.
struct App {
    page: Arc<Page>,
    allows: bool,
    asked: Mutex<Vec<String>>,
    flows: flows::Flows,
}

impl Desk for App {
    fn admit(&self, _: &Arc<Session>, _: &Greeting<'_>) -> bool {
        true
    }
    fn ask(&self, _: &Arc<Session>) -> Option<bool> {
        None
    }
    fn welcome(&self, _: &Arc<Session>) {}
    fn call(&self, call: &Call) -> Answer {
        let work = Work {
            call,
            page: &self.page,
            desk: self,
            personal: true,
        };
        match call.tool.as_str() {
            "browser_batch" => return batch(call, self),
            "run" => return program(call, self),
            "flow_start" => return self.flows.start(call),
            "flow_save" => return self.flows.save(call),
            "flow_run" => return self.flows.run(&work, self),
            _ => {}
        }
        let answer = work.run();
        self.flows.record(&work);
        answer
    }
    fn hosts(&self, _: &Call) -> Vec<String> {
        vec!["www.example.com".to_owned()]
    }
    fn blank(&self) -> Result<Arc<Page>, ToolError> {
        Ok(Arc::clone(&self.page))
    }
    fn approve(&self, _: &Call, action: &Action) -> Result<bool, ToolError> {
        let asked = format!("{} {} {}", action.kind, action.label, action.sensitive);
        self.asked.lock().unwrap().push(asked);
        if self.allows {
            Ok(true)
        } else {
            Err(ToolError::coded("declined", "needs_user"))
        }
    }
    fn host(&self, _: &Call) -> Option<String> {
        None
    }
    fn log(&self) -> Option<&Log> {
        None
    }
    fn changed(&self, _: &Arc<Session>) {}
    fn left(&self, _: &Arc<Session>) {}
}

fn app(page: Arc<Page>, folder: &Scratch) -> App {
    App {
        page,
        allows: true,
        asked: Mutex::default(),
        flows: flows::Flows::new(folder.0.join("Flows")),
    }
}

fn ask(app: &App, session: &Arc<Session>, tool: &str, arguments: Json) -> (String, bool) {
    let mut arguments = arguments;
    value::set(&mut arguments, "tabId", 1);
    let call = Call::for_test(session, tool, arguments);
    let said = match app.call(&call) {
        Ok(answer) => match answer.first() {
            Some(Content::Text(text)) => text.clone(),
            other => format!("{other:?}"),
        },
        Err(error) => format!("error: {}", error.message),
    };
    (said, call.sent.load(Ordering::Acquire))
}

fn script(params: &Json) -> &str {
    string(params, "expression").unwrap_or_default()
}

#[test]
fn the_tools_are_the_ones_agents_know() {
    let tools = definitions().as_array().unwrap();
    assert_eq!(tools.len(), 34);
    assert!(tools.iter().all(|tool| tool.get("inputSchema").is_some()));
    assert!(known("computer") && known("flow_run") && !known("no_such_tool"));
}

#[test]
fn a_click_that_pays_waits_for_the_user() {
    let (page_side, page) = fake("https://shop.example.com/", |_, params| {
        let script = script(params);
        if script.contains("[\"consequential\"]") {
            valued(object! { "label" => "Pay now", "sensitive" => true })
        } else if script.contains("[\"rect\"]") {
            valued(object! { "x" => 10, "y" => 20 })
        } else if script.contains("[\"hitAt\"]") {
            valued("button \"Pay now\"")
        } else {
            valued("")
        }
    });
    let folder = Scratch::new();
    let mut app = app(page, &folder);
    let session = Session::for_test();
    let click = || object! { "action" => "left_click", "ref" => "ref_1" };
    let (said, sent) = ask(&app, &session, "computer", click());
    assert_eq!(
        said,
        "Clicked button \"Pay now\" at (10, 20)\nNo page changes (the user allowed it in Lilo)"
    );
    assert!(sent);
    assert_eq!(*app.asked.lock().unwrap(), ["click Pay now true"]);
    let events = page_side.of("Input.dispatchMouseEvent");
    let kinds: Vec<_> = events
        .iter()
        .filter_map(|event| string(event, "type"))
        .collect();
    assert_eq!(kinds, ["mouseMoved", "mousePressed", "mouseReleased"]);
    // The cursor drawn over the page follows each.
    assert_eq!(*page_side.points.lock().unwrap(), [(10., 20.); 3]);
    app.allows = false;
    let (said, sent) = ask(&app, &session, "computer", click());
    assert_eq!((said.as_str(), sent), ("error: declined", false));
    assert_eq!(page_side.of("Input.dispatchMouseEvent").len(), 3);
}

#[test]
fn a_flow_keeps_locators_and_never_a_secret() {
    let (_, page) = fake("https://example.com/", |_, params| {
        let script = script(params);
        if script.contains("[\"locate\"]") {
            valued(
                object! { "role" => "textbox", "name" => "One-time code", "nth" => 0, "sensitive" => true },
            )
        } else if script.contains("[\"resolveTarget\"]") {
            valued(object! { "ref" => "ref_9" })
        } else if script.contains("[\"setValue\"]") {
            valued(if script.contains("ref_9") && script.contains("654321") {
                "replayed"
            } else {
                "set"
            })
        } else {
            valued("")
        }
    });
    let folder = Scratch::new();
    let app = app(page, &folder);
    let session = Session::for_test();
    ask(
        &app,
        &session,
        "flow_start",
        object! { "name" => "Sign In!" },
    );
    let typed = object! { "ref" => "ref_1", "value" => "123456" };
    ask(&app, &session, "form_input", typed);
    ask(&app, &session, "read_page", object! {});
    let click = object! { "action" => "left_click", "coordinate" => vec![1, 2] };
    ask(&app, &session, "computer", click);
    let (said, _) = ask(&app, &session, "flow_save", object! {});
    assert!(
        said.starts_with("Saved flow \"sign-in\" with 2 steps; parameters: one-time-code"),
        "{said}"
    );
    assert!(said.contains("1. form_input textbox \"One-time code\" = {param one-time-code}"));
    let file = folder.read("Flows/sign-in.jsonl");
    assert!(!file.contains("123456"));
    let run = |params: Json| {
        ask(
            &app,
            &session,
            "flow_run",
            object! { "name" => "sign-in", "params" => params },
        )
        .0
    };
    assert_eq!(
        run(object! {}),
        "error: Flow \"sign-in\" needs parameters: one-time-code"
    );
    let stopped = run(object! { "one-time-code" => "654321" });
    assert!(
        stopped.starts_with(r#"{"completed":1,"failedStep":2,"flow":"sign-in""#),
        "{stopped}"
    );
    folder.write("Flows/sign-in.jsonl", &file.replace("textbox", "button"));
    assert!(run(object! {}).contains("changed on disk"));
}

#[test]
fn a_program_and_a_batch_make_their_calls_in_turn() {
    let turn = AtomicUsize::new(0);
    let (_, page) = fake("https://example.com/", move |_, params| {
        let script = script(params);
        if script == "next()" {
            let turn = turn.fetch_add(1, Ordering::Relaxed);
            return valued(match turn {
                0 => {
                    object! { "id" => 1, "name" => "get_page_text", "input" => object! { "tabId" => 1 } }
                }
                1 => object! { "id" => 2, "name" => "run" },
                _ => object! { "said" => "done" },
            });
        }
        valued(if script.contains("[\"text\"]") {
            "the text"
        } else {
            ""
        })
    });
    let folder = Scratch::new();
    let app = app(page, &folder);
    let session = Session::for_test();
    let (said, _) = ask(&app, &session, "run", object! { "code" => "return 1" });
    assert_eq!(said, "done\n(2 tool calls)");
    let step = |name: &str| object! { "name" => name, "input" => object! { "tabId" => 1 } };
    let steps = object! { "actions" => vec![step("get_page_text"), step("nothing")] };
    let (said, _) = ask(&app, &session, "browser_batch", steps);
    assert_eq!(
        said,
        "error: the text\nAction 2 (nothing) failed: Unknown tool: nothing"
    );
}

#[test]
fn cookies_stay_with_the_agents_own_sites() {
    let (page_side, page) = fake("https://shop.example.com/", |method, _| {
        if method != "Network.getAllCookies" {
            return object! {};
        }
        let cookie = |name: &str, domain: &str| {
            object! { "name" => name, "value" => "v", "domain" => domain, "path" => "/", "session" => true }
        };
        let cookies = vec![
            cookie("a", ".example.com"),
            cookie("b", "bank.example"),
            cookie("c", "shop.example.com"),
        ];
        object! { "cookies" => cookies }
    });
    let folder = Scratch::new();
    let app = app(page, &folder);
    let session = Session::for_test();
    let cookies = |arguments| ask(&app, &session, "cookies", arguments).0;
    let read = cookies(object! { "action" => "get" });
    assert!(read.contains("\"a\"") && read.contains("\"c\"") && !read.contains("bank"));
    assert!(
        cookies(object! { "action" => "clear", "domain" => "com" })
            .contains("is not a site's domain")
    );
    let cleared = cookies(object! { "action" => "clear", "domain" => "example.com" });
    assert_eq!(cleared, "Deleted 2 cookies");
    assert_eq!(page_side.of("Network.deleteCookies").len(), 2);
}

#[test]
fn an_address_is_read_as_agents_write_it() {
    let load = |url: &str| Ok(Go::Load(url.to_owned()));
    assert_eq!(destination("example.com/a"), load("https://example.com/a"));
    assert_eq!(destination("localhost:3000"), load("http://localhost:3000"));
    assert_eq!(
        destination("data:text/html,a b"),
        load("data:text/html,a b")
    );
    assert_eq!(destination("back"), Ok(Go::Back));
    assert!(destination("two words").is_err());
    assert!(matches("*example.com/*/done", "https://example.com/a/done"));
    assert!(matches("/done", "https://example.com/done?x"));
    assert!(!matches("https://*.org", "https://example.com/"));
}

#[test]
fn a_recording_is_saved_as_a_gif() {
    /// A red pixel, then a blue one.
    const SHOT: &str = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAADUlEQVR42mP4zwAE/wEHAAH/PX2MSQAAAABJRU5ErkJggg==";
    let (_, page) = fake("https://example.com/", |method, _| {
        if method == "Page.captureScreenshot" {
            object! { "data" => SHOT }
        } else {
            valued(vec![2, 1, 1])
        }
    });
    let folder = Scratch::new();
    let app = app(page, &folder);
    let session = Session::for_test();
    let recordings = Recordings::default();
    let run = |action: &str| {
        let arguments = object! { "action" => action, "tabId" => 1, "filename" => "../demo.gif" };
        let call = Call::for_test(&session, "gif_creator", arguments);
        let work = Work {
            call: &call,
            page: &app.page,
            desk: &app,
            personal: true,
        };
        recordings.frame(&work);
        recordings.run(&work, &folder.0)
    };
    assert!(run("export").is_err());
    run("start_recording").unwrap();
    run("stop_recording").unwrap();
    let Content::Text(said) = &run("export").unwrap()[0] else {
        panic!("an export answers with text");
    };
    assert!(said.starts_with("Saved 2 frames to "), "{said}");
    let gif = fs::read(folder.0.join("demo.gif")).unwrap();
    assert!(gif.starts_with(b"GIF89a\x02\0\x01\0"));
}
