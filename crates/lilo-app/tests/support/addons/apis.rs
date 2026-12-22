//! The `chrome.*` calls Lilo answers itself, on an extension that checks each answer and shows how it went on its badge.
use super::super::{
    desk::{Desk, serve, text},
    fixture,
};
use super::{Browser, Path, Result, Value, WAIT, WindowApp, fs, json};
use std::time::Duration;
use stitch_sdk::{Context, window::NotificationAnswer};

const MANIFEST: &str = r#"{"manifest_version":3,"name":"Apis","version":"1.0","action":{},"commands":{},
"permissions":["browsingData","downloads","downloads.open","downloads.ui","identity","idle","nativeMessaging",
"notifications","power","sessions","system.cpu","system.display","system.memory","system.storage","tabGroups","tabs",
"topSites","tts"],"oauth2":{"client_id":"client","scopes":["one"]},"background":{"service_worker":"worker.js"}}"#;
/// Gives back each message as it came, its length first.
const ECHO: &str = "#!/bin/sh\nexec /bin/cat\n";

const WORKER: &str = include_str!("apis.js");

struct Checks<'a> {
    b: &'a Browser,
    app: &'a WindowApp,
    id: String,
}

impl Checks<'_> {
    fn badge(&self) -> String {
        let row = self.b.extension_row(&self.id).unwrap_or_default();
        let row = json::parse(&row).unwrap_or(Value::Null);
        let badge = row.get("badgeText").and_then(Value::as_str);
        badge.unwrap_or_default().to_owned()
    }

    /// Starts the check `name` of the worker.
    fn start(&self, name: &str) -> Result<()> {
        let run = format!(r#"{{"id":"{}","command":"{name}"}}"#, self.id);
        self.b.command("extensionCommand", &json::parse(&run)?)
    }

    /// Waits for `badge`: the name of a check, once it ended well.
    fn ends(&self, badge: &str) {
        let ended = || self.badge().starts_with(badge);
        self.app.run_until(WAIT, ended);
        assert_eq!(self.badge(), badge);
    }

    fn check(&self, name: &str) -> Result<()> {
        self.start(name)?;
        self.ends(name.split(' ').next().unwrap());
        Ok(())
    }
}

pub fn exercise(b: &Browser, app: &WindowApp, dir: &Path) -> Result<()> {
    let path = dir.join("Apis");
    fs::create_dir(&path)?;
    fs::write(path.join("manifest.json"), MANIFEST)?;
    fs::write(path.join("worker.js"), WORKER)?;
    let id = b.load_unpacked(&path)?;
    assert!(app.run_until(WAIT, || b.extension_ready(&id)));
    let checks = Checks { b, app, id };
    checks.ends("ready");
    let first = b.active().ok_or("no tab")?;

    checks.check("machine")?;
    checks.check("speech")?;
    let context = Context::new()?;
    {
        let desk = Desk::new(b, app, &context)?;
        desk.leaves(Duration::from_secs(100));
        checks.check("idle")?;
    }
    notices(&checks, &context)?;
    downloads(&checks, &context, dir)?;
    identity(&checks)?;
    native(&checks, dir)?;
    checks.check("groups")?;
    checks.check("zoom")?;
    checks.check("past")?;
    checks.check("data")?;

    // Another window on the same space is the same window to extensions: it closes with the call.
    b.command("newWindow", &Value::Null)?;
    assert_eq!(b.windows(), 2);
    let blank = b.active().filter(|tab| *tab != first).ok_or("no tab")?;
    checks.start("window")?;
    assert!(
        app.run_until(WAIT, || b.windows() == 1),
        "{}",
        checks.badge()
    );
    b.command("closeTab", &crate::payload("id", blank))?;
    let space = r#"{"name":"Told","icon":"star"}"#;
    let desk = Desk::new(b, app, &context)?;
    desk.run("createSpace", space)?;
    let space = text(&desk.hears("spaceCreated", |_| true), "id").to_owned();
    checks.ends("created");
    desk.run("deleteSpace", &format!(r#"{{"id":"{space}"}}"#))?;
    drop(desk);

    let gone = format!(r#"{{"id":"{}"}}"#, checks.id);
    b.command("uninstallExtension", &json::parse(&gone)?)?;
    b.command("switchTab", &crate::payload("id", first))
}

/// The user clicks one, its button and sends another away; what an extension leaves goes with it.
fn notices(checks: &Checks<'_>, context: &Context) -> Result<()> {
    let desk = Desk::new(checks.b, checks.app, context)?;
    checks.check("notices")?;
    assert_eq!(
        desk.notified().last().unwrap(),
        &("New".to_owned(), "Text\nMore".to_owned())
    );
    checks.start("answered")?;
    for (answer, told) in [
        (NotificationAnswer::Clicked, "clicked"),
        (NotificationAnswer::Button("1", None), "button 1"),
        (NotificationAnswer::Dismissed, "closed true"),
    ] {
        assert!(checks.app.run_until(WAIT, || !desk.notified().is_empty()));
        desk.answers(answer);
        checks.ends(told);
        checks.start("answered")?;
    }
    Ok(())
}

fn downloads(checks: &Checks<'_>, context: &Context, dir: &Path) -> Result<()> {
    let desk = Desk::new(checks.b, checks.app, context)?;
    let folder = dir.join("Kept");
    fs::create_dir(&folder)?;
    desk.set("downloadsFolder", folder.to_str().unwrap());
    let url = serve(|request| {
        let asked = request.starts_with("POST /file") && request.contains("X-Asked: yes");
        let body = if asked { "asked" } else { "plain" };
        Some(("application/octet-stream", body.into()))
    })?;
    checks.check(&format!("downloads {url}"))?;
    let made = desk.made(3);
    let made: Vec<_> = made
        .iter()
        .map(|(call, what, _)| (*call, &**what))
        .collect();
    assert_eq!(made[0].0, "open");
    assert_eq!(made[1].0, "reveal");
    assert_eq!(made[2].0, "open");
    assert!(made[0].1.ends_with("named.bin"), "{made:?}");
    // Its button is hidden for as long as the extension says.
    checks.check("hidden")?;
    desk.hears("extensionsChanged", |event| {
        event.get("downloadUiEnabled") == Some(&Value::Bool(false))
    });
    checks.check("shown")?;
    desk.hears("extensionsChanged", |event| {
        event.get("downloadUiEnabled") == Some(&Value::Bool(true))
    });
    desk.set("downloadsFolder", "");
    Ok(())
}

fn identity(checks: &Checks<'_>) -> Result<()> {
    let page = b"<!doctype html><title>Sign in</title><script>
const to = new URLSearchParams(location.search).get('to');
if (to) location = to;</script>";
    let url = fixture::serve(page)?;
    checks.check(&format!("identity {url}"))?;
    let consent = fixture::serve(
        b"<!doctype html><title>Consent</title><script>
const asked = new URLSearchParams(location.search);
if (asked.get('client_id') === 'client' && asked.get('scope') === 'one two')
  location = asked.get('redirect_uri') + '#access_token=a%2Fb&expires_in=3600&scope=one';</script>",
    )?;
    let desk = Desk::take(checks.b, checks.app);
    desk.web(&consent);
    checks.check("token")?;
    drop(desk);
    let none = || checks.b.littles().is_empty();
    assert!(checks.app.run_until(WAIT, none), "a sign-in's window stays");
    // Closing the page is refusing.
    checks.start(&format!("refused {url}"))?;
    assert!(checks.app.run_until(WAIT, || !none()));
    checks.b.post_little(r#"{"action":"littleClose"}"#);
    checks.ends("refused");
    Ok(())
}

fn native(checks: &Checks<'_>, dir: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    let hosts = fixture::root(dir).join("NativeMessagingHosts");
    fs::create_dir_all(&hosts)?;
    let program = hosts.join("echo.sh");
    fs::write(&program, ECHO)?;
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755))?;
    checks.start("id")?;
    assert!(checks.app.run_until(WAIT, || checks.badge().len() == 32));
    for (name, origin) in [
        ("test.echo", &*checks.badge()),
        ("test.other", "abcdefghijklmnopabcdefghijklmnop"),
    ] {
        let program = program.display();
        fs::write(
            hosts.join(format!("{name}.json")),
            format!(
                r#"{{"name":"{name}","description":"Echo","type":"stdio","path":"{program}","allowed_origins":["chrome-extension://{origin}/"]}}"#
            ),
        )?;
    }
    checks.check("native")?;
    fs::remove_dir_all(hosts)?;
    Ok(())
}
