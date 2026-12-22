//! What goes from a page to the disk and to other apps, and back: downloads, saved pages, the share sheet, print, the QR
//! code and opened files.
use super::{Browser, Result, WAIT, WindowApp, desk, loaded};
use desk::{Desk, text};
use std::{fs, path::Path};
use stitch_sdk::{Context, json::Value};

const PAGE: &str = "<!doctype html><title>Rose/Red: one</title><h1>Rivers</h1>
<style>h1{color:rgb(1,2,3)}</style><a style='position:fixed;inset:0' download href='/report.txt'>Save</a>";
const REPORT: &[u8] = b"a report";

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
