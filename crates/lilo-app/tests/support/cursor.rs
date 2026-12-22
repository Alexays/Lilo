//! The cursor of an agent in the page it drives, up to the system that draws it: a stand-in takes its place.
use super::{Browser, Result, Value, WAIT, WindowApp, json, loaded};
use crate::restore::probe;
use lilo_core::{
    handler::tabs::format_id,
    outside::{self, Outside},
};
use std::{
    cell::RefCell,
    io::{BufRead as _, BufReader, Write as _},
    os::unix::net::UnixStream,
    path::Path,
    rc::Rc,
    sync::mpsc,
    thread,
};
use stitch_sdk::{Context, ViewHandle, window::DrawnCursor};

type Drawn = (ViewHandle, Option<(f64, f64)>);

#[derive(Default)]
struct Screen(RefCell<Vec<Drawn>>);

impl Outside for Screen {
    fn draw_cursor(
        &self,
        view: &ViewHandle,
        cursor: Option<&DrawnCursor<'_>>,
    ) -> stitch_sdk::Result<()> {
        let at = cursor.map(|cursor| (cursor.x, cursor.y));
        self.0.borrow_mut().push((*view, at));
        Ok(())
    }
}

/// An agent on Lilo's socket: a thread reads what it is told, since the answers need the main loop.
struct Agent<'a> {
    app: &'a WindowApp,
    out: UnixStream,
    told: mpsc::Receiver<String>,
    /// What Lilo calls its tab.
    tab: u32,
}

impl<'a> Agent<'a> {
    fn connect(app: &'a WindowApp, root: &Path) -> Result<Self> {
        let out = UnixStream::connect(root.join("agent.sock"))?;
        let lines = BufReader::new(out.try_clone()?).lines();
        let (tell, told) = mpsc::channel();
        thread::spawn(move || {
            for line in lines.map_while(std::io::Result::ok) {
                if tell.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            app,
            out,
            told,
            tab: 0,
        })
    }

    fn ask(&mut self, method: &str, params: &str) -> Result<String> {
        writeln!(
            self.out,
            r#"{{"jsonrpc":"2.0","id":1,"method":"{method}","params":{params}}}"#
        )?;
        let mut answer = None;
        self.app.run_until(WAIT, || {
            answer = answer.take().or_else(|| self.told.try_recv().ok());
            answer.is_some()
        });
        Ok(answer.ok_or_else(|| format!("{method} has no answer"))?)
    }

    fn call(&mut self, tool: &str, arguments: &str) -> Result<String> {
        let params = format!(r#"{{"name":"{tool}","arguments":{arguments}}}"#);
        self.ask("tools/call", &params)
    }

    fn hover(&mut self, x: u32, y: u32) -> Result<()> {
        let tab = self.tab;
        let at = format!(r#"{{"tabId":{tab},"action":"hover","coordinate":[{x},{y}]}}"#);
        let said = self.call("computer", &at)?;
        assert!(said.contains("Hovered "), "{said}");
        Ok(())
    }
}

pub fn exercise(b: &Browser, app: &WindowApp, url: &str, root: &Path) -> Result<()> {
    let context = Context::new()?;
    let mut observer = probe::watch(&context)?;
    let screen = Rc::new(Screen::default());
    let system = outside::replace(Rc::<Screen>::clone(&screen));
    let last = || screen.0.borrow().last().copied();
    let mine = format_id(b.active().unwrap());
    let go = |tab: &str| {
        let payload = format!(r#"{{"id":"{tab}"}}"#);
        b.command("switchToRecentTab", &json::parse(&payload)?)
    };
    let control = |on: bool| {
        b.post(
            "core",
            &format!(
                r#"{{"action":"setSetting","payload":{{"key":"agentControlEnabled","value":"{on}"}}}}"#
            ),
        );
    };

    control(true);
    let mut agent = Agent::connect(app, root)?;
    agent.ask("initialize", r#"{"clientInfo":{"name":"Tester"}}"#)?;
    let mut request = String::new();
    probe::wait(app, &mut observer, "agentControlRequested", |e| {
        let id = e.get("requestId").and_then(Value::as_str);
        id.unwrap_or_default().clone_into(&mut request);
        true
    });
    let granted = format!(r#"{{"requestId":"{request}","granted":true}}"#);
    b.command("agentControlResponse", &json::parse(&granted)?)?;
    let mut made = String::new();
    let welcomed = (0..20).any(|_| {
        made = agent.call("tabs_create_mcp", "{}").unwrap();
        let number = made.split_once("Tab ID: ").map(|(_, rest)| {
            let end = rest.find(|c: char| !c.is_ascii_digit());
            rest[..end.unwrap_or(rest.len())].parse()
        });
        number.is_some_and(|number| number.map(|number| agent.tab = number).is_ok())
    });
    assert!(welcomed, "{made}");
    let page = format!(r#"{{"tabId":{},"url":"{url}driven"}}"#, agent.tab);
    agent.call("navigate", &page)?;

    agent.hover(40, 50)?;
    assert_eq!(last(), None, "nothing is drawn for a hidden tab");
    let mut driven = String::new();
    probe::wait(app, &mut observer, "agentActivity", |e| {
        let clients = e.get("clients").and_then(Value::as_array).unwrap();
        let mut tabs = clients.iter().filter_map(|client| {
            let tabs = client.get("actingTabIds").and_then(Value::as_array)?;
            tabs.first()?.as_str()
        });
        tabs.next().is_some_and(|tab| {
            tab.clone_into(&mut driven);
            let driver = e.get("drivers").and_then(|drivers| drivers.get(tab));
            assert_eq!(driver.and_then(Value::as_str), Some("Tester"));
            true
        })
    });

    go(&driven)?;
    loaded(b, app, "/driven", "Loaded");
    let view = b.view().unwrap();
    assert_eq!(last(), Some((view, Some((40., 50.)))), "shown with its tab");
    agent.hover(60, 70)?;
    assert_eq!(last(), Some((view, Some((60., 70.)))));

    go(&mine)?;
    let drawn = screen.0.borrow().len();
    agent.hover(10, 20)?;
    assert_eq!(screen.0.borrow().len(), drawn, "hidden again");
    go(&driven)?;
    assert_eq!(last(), Some((view, Some((10., 20.)))));
    go(&mine)?;

    control(false);
    assert_eq!(last(), Some((view, None)), "the cursor goes with its agent");
    probe::wait(app, &mut observer, "agentActivity", |e| {
        let drivers = e.get("drivers").and_then(Value::as_object);
        drivers.is_some_and(<[_]>::is_empty)
    });
    outside::replace(system);
    Ok(())
}
