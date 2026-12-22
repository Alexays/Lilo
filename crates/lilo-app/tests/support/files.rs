//! What goes from a page to the disk and to other apps, and back: downloads, saved pages, the share sheet, print, the QR
//! code and opened files.
use super::{Browser, Result, WAIT, WindowApp, desk, loaded, menus};
use desk::{Desk, text};
use std::{
    fs,
    io::{Read as _, Write as _},
    net::TcpListener,
    path::Path,
    process::Command,
    time::Duration,
};
use stitch_sdk::{
    Context,
    json::Value,
    window::{ContextMenuRequest, MenuItem, WindowEvent},
};

const PAGE: &str = "<!doctype html><title>Rose/Red: one</title><h1>Rivers</h1>
<style>h1{color:rgb(1,2,3)}</style><a style='position:fixed;inset:0' download href='/report.txt'>Save</a>";
const REPORT: &[u8] = b"a report";

/// A server that gives a file bit by bit: all of `/slow.bin`, the start of `/cut.bin`.
fn slow() -> Result<String> {
    let server = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/", server.local_addr()?);
    std::thread::spawn(move || {
        for mut stream in server.incoming().flatten() {
            std::thread::spawn(move || {
                let mut bytes = [0; 8192];
                let read = stream.read(&mut bytes).unwrap_or_default();
                let whole = bytes[..read].starts_with(b"GET /slow.bin ");
                let head = "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 100000\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(head.as_bytes());
                for _ in 0..if whole { 10 } else { 2 } {
                    let _ = stream.write_all(&[1; 10_000]);
                    std::thread::sleep(Duration::from_millis(200));
                }
            });
        }
    });
    Ok(url)
}

/// A press on a link, or on what is selected.
fn press(link: &str, selection: &str) -> ContextMenuRequest {
    ContextMenuRequest {
        x: 0.,
        y: 0.,
        media: 0,
        editable: false,
        link_url: link.into(),
        link_text: String::new(),
        src_url: String::new(),
        selection_text: selection.into(),
        misspelled: false,
        guesses: Vec::new(),
    }
}

/// What the menu of a press on the page offers, and what choosing in it does.
fn page_menu(
    b: &Browser,
    app: &WindowApp,
    desk: &Desk<'_>,
    folder: &Path,
    url: &str,
) -> Result<()> {
    let start = b.active();
    let choose = |on: &ContextMenuRequest, title: &str| {
        let items = menus::listed(b.page_menu(on));
        b.choose_on_page(on, &menus::command(&items, title))
    };
    let offered = |on: &ContextMenuRequest, wanted: &str| {
        b.page_menu(on).into_iter().any(
            |item| matches!(item, MenuItem::Item { title, enabled: true, .. } if title == wanted),
        )
    };
    let page = press("", "");
    for title in ["Reload", "Copy Page URL", "Bookmark This Page"] {
        assert!(offered(&page, title), "{title}");
    }
    assert!(!offered(&page, "Back") && !offered(&page, "Open Link in New Tab"));
    choose(&page, "Copy Page URL")?;
    assert_eq!(desk.takes("copy").1, format!("{url}page").as_bytes());

    // A link and a search open beside the page, which stays in front.
    let link = press(&format!("{url}page"), "");
    assert!(!offered(&link, "Reload"));
    let engine = format!(r#"[{{"id":"mine","name":"Mine","urlTemplate":"{url}page#%s"}}]"#);
    desk.set("searchEngines", &engine);
    desk.set("searchEngine", "mine");
    for (on, title, opened) in [
        (&link, "Open Link in New Tab", "/page"),
        (
            &press("", "red rose"),
            "Search with Mine",
            "/page#red%20rose",
        ),
    ] {
        choose(on, title)?;
        assert_eq!(b.active(), start);
        b.choose("nextTab");
        assert_ne!(b.active(), start);
        loaded(b, app, opened, "Rose/Red: one");
        desk.run("closeTab", "null")?;
        b.command("switchTab", &crate::payload("id", start.unwrap()))?;
    }
    desk.set("searchEngine", "google");
    desk.set("searchEngines", "");

    choose(&link, "Open Link in Little Window")?;
    assert!(app.run_until(WAIT, || b.littles().iter().any(Option::is_some)));
    b.post_little(r#"{"action":"littleClose"}"#);
    assert!(app.run_until(WAIT, || b.littles().is_empty()));

    choose(
        &press(&format!("{url}linked.bin"), ""),
        "Download Linked File",
    )?;
    desk.hears("downloadUpdated", |e| {
        text(e, "state") == "complete" && text(e, "filename") == "linked.bin"
    });
    assert_eq!(fs::read(folder.join("linked.bin"))?, REPORT);
    let image = ContextMenuRequest {
        media: 1,
        src_url: format!("{url}image.bin"),
        ..press("", "")
    };
    assert!(offered(&image, "Search Image with Google Lens") && !offered(&image, "Reload"));
    choose(&image, "Download Image")?;
    desk.hears("downloadUpdated", |e| {
        text(e, "state") == "complete" && text(e, "filename") == "image.bin"
    });

    choose(&link, "Open Link in Split View")?;
    assert!(b.menu_state("closeSplitPane").unwrap().enabled);
    assert_ne!(b.active(), start);
    loaded(b, app, "/page", "Rose/Red: one");
    choose(&page, "Inspect Element")?;
    assert!(app.run_until(WAIT, || b.devtools().len() == 1));
    desk.run("closeTab", "null")?;
    assert!(app.run_until(WAIT, || b.devtools().is_empty()));
    assert_eq!(b.active(), start);

    desk.forget("spaceCreated");
    choose(&link, "Open Link in New Private Space")?;
    let space = text(&desk.hears("spaceCreated", |_| true), "id").to_owned();
    loaded(b, app, "/page", "Rose/Red: one");
    assert_ne!(b.active(), start);
    desk.run("deleteSpace", &format!(r#"{{"id":"{space}"}}"#))?;
    b.command("switchToRecentTab", &crate::payload("id", start.unwrap()))?;
    assert_eq!(b.active(), start);

    let first = b.window();
    let windows = b.windows();
    choose(&link, "Open Link in New Window")?;
    assert_eq!(b.windows(), windows + 1);
    assert!(app.run_until(WAIT, || b.ready()));
    loaded(b, app, "/page", "Rose/Red: one");
    desk.run("closeTab", "null")?;
    b.window_event(WindowEvent::CloseRequested);
    assert!(app.run_until(WAIT, || b.windows() == windows));
    first.focus();
    assert_eq!(b.active(), start);
    Ok(())
}

fn downloads(
    b: &Browser,
    app: &WindowApp,
    desk: &Desk<'_>,
    folder: &Path,
    url: &str,
) -> Result<()> {
    let at = |name: &str| folder.join(name).to_str().unwrap().to_owned();
    // The folder chosen in the settings takes the files, without a question.
    desk.pick(None);
    desk.run("chooseDownloadsFolder", "null")?;
    assert!(!desk.heard("settingsLoaded"));
    desk.pick(folder.to_str());
    desk.run("chooseDownloadsFolder", "null")?;
    desk.hears("settingsLoaded", |e| {
        text(e.get("settings").unwrap(), "downloadsFolder") == folder.to_str().unwrap()
    });
    let fetch = |name: &str| -> Result<String> {
        desk.click(0.65, 0.5)?;
        let done = desk.hears("downloadUpdated", |e| text(e, "state") == "complete");
        assert_eq!(text(&done, "filename"), name);
        assert_eq!(fs::read(at(name))?, REPORT);
        let id = done.get("id").and_then(Value::as_i64).unwrap();
        Ok(format!(r#"{{"id":{id}}}"#))
    };
    desk.open(&format!("{url}page"), "Rose/Red: one")?;
    let row = fetch("report.txt")?;
    for (action, call) in [
        ("openDownload", "open"),
        ("quickLookDownload", "quick look"),
        ("showDownloadInFinder", "reveal"),
        ("startDownloadDrag", "drag"),
    ] {
        desk.run(action, &row)?;
        assert_eq!(desk.takes(call).0, at("report.txt"), "{action}");
    }
    desk.run("showDownloadsFolder", "null")?;
    assert_eq!(desk.takes("open").0, folder.to_str().unwrap());

    // Or one asked for each time.
    desk.set("askDownloadLocation", "true");
    let elsewhere = at("elsewhere.txt");
    for pick in [None, Some(&*elsewhere)] {
        desk.pick(pick);
        desk.click(0.65, 0.5)?;
        assert_eq!(desk.takes("save").0, "report.txt");
    }
    desk.hears("downloadUpdated", |e| {
        text(e, "filename") == "elsewhere.txt" && text(e, "state") == "complete"
    });
    assert_eq!(fs::read(&elsewhere)?, REPORT);
    desk.set("askDownloadLocation", "false");

    // A program opens only once the user says so.
    let script = "document.querySelector('a').href='/tool.command'";
    super::tools::ask(app, b.view().unwrap(), script)?;
    let tool = fetch("tool.command")?;
    desk.pick(None);
    desk.run("openDownload", &tool)?;
    let asked = "tool.command was downloaded from the internet. Open it anyway?";
    assert_eq!(desk.takes("confirm").0, asked);
    desk.pick(Some("open"));
    desk.run("openDownload", &tool)?;
    let made = desk.made(2);
    let made: Vec<_> = made.iter().map(|did| (did.0, &*did.1)).collect();
    assert_eq!(made, [("confirm", asked), ("open", &at("tool.command"))]);

    // A long one tells its speed and what is left of it, and ends in a notification, as one the server cuts does.
    let ended = |title: &str, name: &str| (title.to_owned(), name.to_owned());
    let told = desk.notified();
    assert_eq!(
        told.last(),
        Some(&ended("Download Complete", "tool.command"))
    );
    let slow = slow()?;
    for (name, state, title) in [
        ("slow.bin", "complete", "Download Complete"),
        ("cut.bin", "interrupted", "Download Failed"),
    ] {
        let script = format!("document.querySelector('a').href='{slow}{name}'");
        super::tools::ask(app, b.view().unwrap(), &script)?;
        desk.click(0.65, 0.5)?;
        if state == "complete" {
            desk.hears("downloadUpdated", |e| {
                let number = |key| e.get(key).and_then(Value::as_i64).unwrap_or_default();
                number("speedBytesPerSec") > 0 && number("eta") > 0
            });
        }
        desk.hears("downloadUpdated", |e| {
            text(e, "filename") == name && text(e, "state") == state
        });
        assert_eq!(desk.notified(), [ended(title, name)]);
    }
    // The system asks before what came from the web runs.
    let marked = Command::new("/usr/bin/xattr")
        .args(["-p", "com.apple.quarantine", &at("tool.command")])
        .output()?;
    assert!(marked.status.success() && !marked.stdout.is_empty());

    // A row goes, its file stays.
    desk.run("eraseDownload", &row)?;
    desk.hears("downloadErased", |e| {
        row == format!(
            r#"{{"id":{}}}"#,
            e.get("id").and_then(Value::as_i64).unwrap()
        )
    });
    assert!(Path::new(&at("report.txt")).exists());
    desk.run("openDownload", &row)?;
    desk.idle();
    Ok(())
}

/// Save Page As keeps the page as one file or as its markup, by the name's end; another document is the file it is.
fn saves(b: &Browser, app: &WindowApp, desk: &Desk<'_>, folder: &Path, url: &str) -> Result<()> {
    let at = |name: &str| folder.join(name);
    desk.pick(None);
    b.choose("savePageAs");
    assert_eq!(desk.takes("save").0, "Rose-Red- one.mhtml");
    for name in ["page.mhtml", "page.html"] {
        let path = at(name);
        desk.pick(path.to_str());
        b.choose("savePageAs");
        desk.takes("save");
        let text = || fs::read_to_string(&path).unwrap_or_default();
        assert!(app.run_until(WAIT, || !text().is_empty()), "no {name}");
        let mut saved = text();
        if name == "page.mhtml" {
            assert!(saved.contains("MIME-Version: 1.0"), "{saved}");
            let page = saved.split("\n\n").chain(saved.split("\r\n\r\n"));
            let page = page.filter_map(|part| {
                let part: String = part.split("--").next()?.split_whitespace().collect();
                String::from_utf8(lilo_store::import::unbase64(&part)?).ok()
            });
            saved = page.collect();
        }
        assert!(saved.contains("Rivers</h1>"), "{name}: {saved}");
    }
    desk.run("navigate", &format!(r#"{{"url":"{url}notes.txt"}}"#))?;
    loaded(b, app, "/notes.txt", "");
    b.choose("savePageAs");
    desk.hears("downloadUpdated", |e| {
        text(e, "filename") == "notes.txt" && text(e, "state") == "complete"
    });
    assert_eq!(fs::read(at("notes.txt"))?, REPORT);
    desk.idle();
    Ok(())
}

pub fn exercise(b: &Browser, app: &WindowApp, root: &Path) -> Result<()> {
    let context = Context::new()?;
    let desk = Desk::new(b, app, &context)?;
    let folder = root.join("files");
    fs::create_dir(&folder)?;
    let url = desk::serve(|request| {
        let page = request.starts_with("GET /page ");
        Some(if page {
            ("text/html", PAGE.into())
        } else if request.starts_with("GET /notes.txt ") {
            ("text/plain", REPORT.into())
        } else {
            ("application/octet-stream", REPORT.into())
        })
    })?;
    downloads(b, app, &desk, &folder, &url)?;
    page_menu(b, app, &desk, &folder, &url)?;

    b.choose("sharePage");
    assert_eq!(desk.takes("share").0, format!("{url}page"));
    b.choose("printPage");
    let pdf = desk.takes("print").1;
    assert!(
        pdf.starts_with(b"%PDF-") && pdf.len() > 500,
        "{}",
        pdf.len()
    );
    b.choose("showQRCode");
    let code = desk.takes("quick look").0;
    assert!(code.ends_with("/127.0.0.1 QR.png"), "{code}");
    assert!(fs::read(&code)?.starts_with(b"\x89PNG"));
    fs::remove_dir_all(Path::new(&code).parent().unwrap())?;
    saves(b, app, &desk, &folder, &url)?;
    desk.run("closeTab", "null")?;

    // Open File opens a tab for each, whatever their names hold.
    let start = b.active();
    for name in ["a b.html", "c#d?.html"] {
        fs::write(folder.join(name), format!("<title>{name}</title>"))?;
    }
    let both = ["a b.html", "c#d?.html"].map(|name| folder.join(name).display().to_string());
    desk.pick(Some(&both.join("\n")));
    b.choose("openFile");
    loaded(b, app, "/c%23d%3F.html", "c#d?.html");
    desk.run("closeTab", "null")?;
    b.choose("restoreClosedTab");
    loaded(b, app, "/c%23d%3F.html", "c#d?.html");
    b.choose("previousTab");
    loaded(b, app, "/a%20b.html", "a b.html");
    desk.run("closeTab", "null")?;
    let last = b.active().unwrap();
    if Some(last) != start {
        desk.run("closeTab", "null")?;
    }
    desk.pick(None);
    b.choose("openFile");
    desk.idle();
    // A page that is not on the web has no address to share.
    desk.run("createTab", "null")?;
    assert!(!b.menu_state("sharePage").unwrap().enabled);
    assert!(!b.menu_state("printPage").unwrap().enabled);
    desk.run("closeTab", "null")?;
    Ok(())
}
