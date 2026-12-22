//! What stands between the user and a page: the content blocker, certificates and hangs, with the history menus, the
//! load card, the Process Manager and the search engine's suggestions.
use super::{Browser, Result, WAIT, WindowApp, desk, hang, loaded};
use desk::{Desk, text};
use lilo_core::handler::tabs::format_id;
use std::{
    fs,
    io::{self, BufRead as _, BufReader, Write as _},
    net::{TcpListener, TcpStream},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use stitch_sdk::{Context, json::Value};

/// Tells in its title what the blocker leaves of it.
const SHOP: &str = "<!doctype html><title>Shop</title><p class='promo'>Offer</p><p id='said'>Sponsored post</p>
<script>window.adsOn = true; let banner = 'waits'; const image = new Image();
image.onload = () => banner = 'loaded'; image.onerror = () => banner = 'blocked'; image.src = '/ad-banner.svg';
const shown = (css) => document.querySelector(css).offsetHeight ? 'shown' : 'hidden';
setInterval(() => document.title = [banner, shown('.promo'), shown('#said'), adsOn].join(' '), 50);</script>";
const CLEAN: &str = "blocked hidden hidden false";
const WHOLE: &str = "loaded shown shown true";

/// A network rule, a cosmetic one and a procedural one, then a scriptlet from the list that is trusted with them.
const RULES: &str = "/ad-banner.svg$image\n127.0.0.1##.promo\n127.0.0.1##p:has-text(Sponsored)\n";
const FIXES: &str = "127.0.0.1##+js(set-constant, adsOn, false)\n";

fn answer(request: &str) -> Option<(&'static str, Vec<u8>)> {
    let path = request.split(' ').nth(1)?;
    let page = |title: &str| Some(("text/html", format!("<title>{title}</title>").into()));
    match path {
        "/one" => page("One"),
        "/two" => page("Two"),
        "/three" => page("Three"),
        "/shop" => Some(("text/html", SHOP.into())),
        "/ad-banner.svg" => Some((
            "image/svg+xml",
            b"<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'/>".to_vec(),
        )),
        _ if path.ends_with("/easylist.txt") => Some(("text/plain", RULES.into())),
        _ if path.ends_with("/quick-fixes.txt") => Some(("text/plain", FIXES.into())),
        _ if path.contains(".txt") => Some(("text/plain", b"! empty\n".to_vec())),
        _ if path.contains("/complete/search?q=red%20panda&") => {
            let found = br#"["red panda",["red panda one","red \"fox\""]]"#;
            Some(("application/json", found.to_vec()))
        }
        _ => None,
    }
}

fn history(b: &Browser, app: &WindowApp, desk: &Desk<'_>, url: &str) -> Result<()> {
    desk.open(&format!("{url}one"), "One")?;
    for (path, title) in [("two", "Two"), ("three", "Three")] {
        desk.run("navigate", &format!(r#"{{"url":"{url}{path}"}}"#))?;
        loaded(b, app, path, title);
    }
    let under = r#"{"x":10,"y":10,"width":20,"height":20}"#;
    desk.pick(None);
    desk.run("showBackHistoryMenu", under)?;
    assert_eq!(desk.takes("menu").0, "Two|One");
    desk.pick(Some("One"));
    desk.run("showBackHistoryMenu", under)?;
    desk.takes("menu");
    loaded(b, app, "/one", "One");
    // With nothing behind, there is no menu.
    desk.run("showBackHistoryMenu", under)?;
    desk.pick(Some("Three"));
    desk.run("showForwardHistoryMenu", under)?;
    assert_eq!(desk.takes("menu").0, "Two|Three");
    loaded(b, app, "/three", "Three");

    let id = format_id(b.active().unwrap());
    b.command("reload", &Value::Null)?;
    app.run_until(Duration::from_millis(500), || false);
    loaded(b, app, "/three", "Three");
    desk.run("getPageMetrics", "null")?;
    let told = desk.hears("pageMetricsLoaded", |e| text(e, "tabId") == id);
    let at = |key| told.get(key).and_then(Value::as_f64).unwrap_or(-1.);
    assert!(
        at("firstByte") > 0. && at("load") >= at("firstByte"),
        "{told}"
    );

    let on_tab = format!(r#"{{"tabId":"{id}"}}"#);
    desk.run("reloadProcessTab", &on_tab)?;
    let done = desk.hears("processManagerActionCompleted", |_| true);
    let done = ["action", "message", "level"].map(|key| text(&done, key));
    assert_eq!(done, ["reloadProcessTab", "Tab reloaded", "info"]);
    let pid = b.view().unwrap().state()?.helper_pid();
    let end = format!(r#"{{"processId":"webContent-{pid}","confirmed":false}}"#);
    desk.run("terminateProcess", &end)?;
    desk.hears("processManagerActionCompleted", |e| {
        text(e, "action") == "terminateProcess" && text(e, "level") == "error"
    });
    desk.run("closeTab", "null")
}

fn blocker(b: &Browser, app: &WindowApp, desk: &Desk<'_>, url: &str) -> Result<()> {
    desk.forget("contentBlockerStatus");
    desk.run("updateFilterLists", "null")?;
    let updating = |on| move |e: &Value<'_>| e.get("updating").is_some_and(Value::truthy) == on;
    desk.hears("contentBlockerStatus", updating(true));
    let told = desk.hears("contentBlockerStatus", updating(false));
    let number = |key| told.get(key).and_then(Value::as_i64).unwrap_or_default();
    assert!(number("lists") > 13 && number("updated") > 0, "{told}");

    let shop = format!("{url}shop");
    desk.forget("trackersBlockedChanged");
    desk.open(&shop, CLEAN)?;
    let count = |n| move |e: &Value<'_>| e.get("count").and_then(Value::as_i64) == Some(n);
    desk.hears("trackersBlockedChanged", count(1));

    // Paused for the site, nothing is blocked nor hidden in it; then all of it is again.
    let site = format_id(b.active().unwrap());
    let site = format!(r#"{{"host":"127.0.0.1","reloadTabId":"{site}"}}"#);
    for (list, left, blocked) in [(r#"["127.0.0.1"]"#, WHOLE, 0), ("[]", CLEAN, 1)] {
        desk.run("toggleBlockerAllowlist", &site)?;
        desk.hears("blockerAllowlistChanged", |e| {
            e.get("allowlist").unwrap().to_string() == list
        });
        desk.hears("trackersBlockedChanged", count(blocked));
        loaded(b, app, "/shop", left);
    }
    desk.run("closeTab", "null")
}

fn suggestions(desk: &Desk<'_>, asked: &Mutex<Vec<String>>) -> Result<()> {
    let ask = r#"{"query":"red panda","engine":"google"}"#;
    let found = |list: &'static str| {
        move |e: &Value<'_>| {
            text(e, "query") == "red panda" && e.get("suggestions").unwrap().to_string() == list
        }
    };
    desk.run("searchSuggestions", ask)?;
    desk.hears(
        "searchSuggestions",
        found(r#"["red panda one","red \"fox\""]"#),
    );
    asked.lock().unwrap().clear();
    desk.set("searchSuggestions", "false");
    desk.run("searchSuggestions", ask)?;
    desk.hears("searchSuggestions", found("[]"));
    desk.idle();
    let asked = asked.lock().unwrap().clone();
    assert!(asked.is_empty(), "asked with suggestions off: {asked:?}");
    desk.set("searchSuggestions", "true");
    Ok(())
}

struct Secure(Child);

impl Drop for Secure {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Serves `folder` over TLS with a certificate nobody vouches for.
fn secure(folder: &Path) -> Result<(Secure, String)> {
    fs::create_dir(folder)?;
    let openssl = || {
        let mut command = Command::new("/usr/bin/openssl");
        command.current_dir(folder).stderr(Stdio::null());
        command
    };
    let names = "[req]\ndistinguished_name=name\nx509_extensions=more\n[name]\n[more]\nsubjectAltName=DNS:localhost\n";
    fs::write(folder.join("names.cnf"), names)?;
    let make = "req -x509 -config names.cnf -newkey rsa:2048 -nodes -keyout key.pem -out leaf.pem -days 30 -subj /CN=localhost";
    assert!(openssl().args(make.split(' ')).status()?.success());
    let der = "x509 -in leaf.pem -outform der -out leaf.der";
    assert!(openssl().args(der.split(' ')).status()?.success());
    let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    let serve = format!("s_server -accept {port} -cert leaf.pem -key key.pem -quiet");
    let mut server = openssl();
    server.args(serve.split(' '));
    server.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut server = Secure(server.spawn()?);
    let (mut to, from) = (
        server.0.stdin.take().unwrap(),
        server.0.stdout.take().unwrap(),
    );
    // It keeps the connection open, without which the engine has no certificate to show.
    thread::spawn(move || {
        let requests = BufReader::new(from).lines().map_while(io::Result::ok);
        for _ in requests.filter(|line| line.starts_with("GET ")) {
            let page = "<title>Secure</title>";
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}",
                page.len()
            );
            if write!(to, "{head}\r\n\r\n{page}")
                .and_then(|()| to.flush())
                .is_err()
            {
                break;
            }
        }
    });
    let since = Instant::now();
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(since.elapsed() < WAIT, "the secure server does not answer");
        thread::sleep(Duration::from_millis(20));
    }
    Ok((server, format!("https://localhost:{port}/page.html")))
}

fn certificate(b: &Browser, app: &WindowApp, desk: &Desk<'_>, root: &Path) -> Result<()> {
    let folder = root.join("secure");
    let (_server, url) = secure(&folder)?;
    let leaf = fs::read(folder.join("leaf.der"))?;
    desk.run("createTab", &format!(r#"{{"url":"{url}"}}"#))?;
    let view = b.view().unwrap();
    let refused = || {
        let state = view.state();
        state.is_ok_and(|state| state.certificate().is_some_and(|shown| shown.error != 0))
    };
    assert!(app.run_until(WAIT, refused), "{}", super::told(view));
    desk.run("showTabSecurityInfo", "null")?;
    assert_eq!(
        desk.takes("certificate"),
        ("localhost".into(), leaf.clone())
    );

    // An exception is for the site shown, not for another.
    let allow = |host: &str| {
        desk.run(
            "allowCertificateException",
            &format!(r#"{{"host":"{host}"}}"#),
        )
    };
    allow("other.example")?;
    app.run_until(Duration::from_millis(500), || false);
    assert!(refused(), "another host's exception let the page in");
    allow("localhost")?;
    loaded(b, app, "/page.html", "Secure");
    desk.run("showTabSecurityInfo", "null")?;
    assert_eq!(desk.takes("certificate"), ("localhost".into(), leaf));
    desk.idle();
    desk.run("closeTab", "null")
}

pub fn exercise(b: &Browser, app: &WindowApp, root: &Path) -> Result<()> {
    let context = Context::new()?;
    let desk = Desk::new(b, app, &context)?;
    let hung = hang::start(b, &desk)?;
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&asked);
    let url = desk::serve(move |request| {
        let line = request.lines().next().unwrap_or_default();
        log.lock().unwrap().push(line.to_owned());
        answer(request)
    })?;
    desk.web(&url);
    history(b, app, &desk, &url)?;
    blocker(b, app, &desk, &url)?;
    suggestions(&desk, &asked)?;
    certificate(b, app, &desk, root)?;
    hang::finish(b, app, &desk, hung)?;
    // The other steps go without these lists.
    fs::remove_dir_all(root.join("filter-lists"))?;
    desk.set("contentBlockerAllowedDomains", "");
    Ok(())
}
