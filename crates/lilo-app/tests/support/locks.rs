//! A folder's password, from its menu and the panel in the sidebar to the store of secrets, and Touch ID.
use super::{
    Browser, Result, WindowApp,
    around::{Around, Heard, on, run, text, type_in, wait},
    loaded,
    menus::{command, context, delete_folder, filled},
};
use lilo_core::handler::tabs::format_id;
use std::time::Duration;
use stitch_sdk::Context;

const SERVICE: &str = "fr.arouillard.lilo.stitch.folder-lock";

pub fn exercise(b: &Browser, app: &WindowApp, url: &str, around: &Around) -> Result<()> {
    let first = b.active().unwrap();
    run(b, "createTab", &format!(r#"{{"url":"{url}locked"}}"#))?;
    loaded(b, app, "/locked", "Loaded");
    let tab = b.active().unwrap();
    let around_tab = format!(r#"{{"name":"Papers","ids":["{}"]}}"#, format_id(tab));
    run(b, "createFolder", &around_tab)?;
    let into = command(&filled(b, "moveToFolder"), "Papers");
    let folder = into.split(r#""parentFolderId":""#).nth(1).unwrap();
    let folder = folder.split('"').next().unwrap();
    let on_folder = format!(r#"{{"id":"{folder}"}}"#);
    let menu = || context(b, "showFolderContextMenu", &on_folder).unwrap();
    let offers = |title: &str| menu().iter().any(|item| item.0 == title);
    let locked = || offers("Unlock Folder…");

    // The panel of the sidebar takes the password twice.
    b.choose(&command(&menu(), "Lock Folder…"));
    app.run_until(Duration::from_millis(400), || false);
    type_in(b, "sesame\tsesame\r")?;
    wait(app, "the folder stays open", locked);
    assert_eq!(
        menu().len(),
        1,
        "a locked folder shows nothing: {:?}",
        menu()
    );
    let live = lilo_core::page::view(tab).is_some();
    assert!(
        !live && b.active() != Some(tab),
        "its page stays, live: {live}"
    );
    let kept = Around::secrets(SERVICE);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].0, folder);
    assert!(kept[0].1.len() == 48 && !kept[0].1.windows(6).any(|part| part == b"sesame"));

    // The panel stays, empty, for another try after a wrong one.
    b.choose(&command(&menu(), "Unlock Folder…"));
    app.run_until(Duration::from_millis(400), || false);
    let reads = Around::reads();
    type_in(b, "sesamo\r")?;
    wait(app, "the password was not read", || Around::reads() > reads);
    app.run_until(Duration::from_millis(1500), || false);
    assert!(locked(), "a wrong password opens the folder");
    type_in(b, "sesame\r")?;
    wait(app, "the folder stays locked", || !locked());
    assert!(around.did("authenticate").is_empty());

    let context = Context::new()?;
    let heard = Heard::new(app, &context, 1)?;
    let ours = |event: &stitch_sdk::json::Value<'_>| text(event, "id") == folder;
    let to = |action: &str, rest: &str| run(b, action, &format!(r#"{{"id":"{folder}"{rest}}}"#));
    let lock = || {
        to("lockTabFolder", "").unwrap();
        assert!(locked());
    };
    // Touch ID, refused then granted.
    lock();
    b.choose(&command(&menu(), "Unlock Folder…"));
    heard.hears("beginFolderUnlock", ours);
    around.say(false);
    to("unlockTabFolder", r#","method":"biometrics""#)?;
    heard.hears("folderUnlockFailed", ours);
    assert!(locked());
    around.say(true);
    to("unlockTabFolder", r#","method":"biometrics""#)?;
    heard.wait("Touch ID does not open the folder", || !locked());
    assert_eq!(around.did("authenticate"), ["Unlock Papers"; 2]);
    // The login password opens a folder whose own is forgotten, and asks for a new one.
    lock();
    around.say(true);
    to("unlockTabFolder", r#","method":"deviceOwner""#)?;
    heard.hears("beginFolderLockSetup", ours);
    assert!(!locked());

    // Without Touch ID the system is not even asked. Turning it on again takes the password.
    to("setTabFolderBiometrics", r#","allowsBiometrics":false"#)?;
    lock();
    around.did("");
    to("unlockTabFolder", r#","method":"biometrics""#)?;
    heard.hears("folderUnlockFailed", ours);
    assert!(around.did("authenticate").is_empty() && locked());
    to("unlockTabFolder", r#","password":"nothing""#)?;
    heard.hears("folderUnlockFailed", ours);
    to("unlockTabFolder", r#","password":"sesame""#)?;
    heard.wait("the password does not open the folder", || !locked());
    let turn_on = |password: &str| {
        let rest = format!(r#","allowsBiometrics":true,"password":"{password}""#);
        to("setTabFolderBiometrics", &rest)
    };
    turn_on("nothing")?;
    heard.hears("folderPasswordRejected", ours);
    let allowed = |allows: bool| {
        run(b, "requestBrowserStateSync", "{}").unwrap();
        heard.hears("browserStateChanged", |event| {
            let space = &event.get("states").and_then(|s| s.as_array()).unwrap()[0];
            let folders = space.get("folders").and_then(|f| f.as_array()).unwrap();
            let own = folders.iter().find(|folder| ours(folder)).unwrap();
            assert_eq!(on(own.get("lock").unwrap(), "allowsBiometrics"), allows);
            true
        });
    };
    allowed(false);
    let reads = Around::reads();
    turn_on("sesame")?;
    heard.wait("the password was not read", || Around::reads() > reads);
    app.run_until(Duration::from_secs(1), || false);
    allowed(true);

    // Another password, for who proves to be the owner of the machine.
    for granted in [false, true] {
        around.say(granted);
        b.choose(&command(&menu(), "Change Password…"));
        heard.wait("the change is not guarded", || {
            // changeTabFolderPassword
            around.did("authenticate") == ["Change the password of Papers"]
        });
        let asks = heard
            .rest()
            .iter()
            .any(|name| name == "beginFolderLockSetup");
        assert_eq!(asks, granted);
    }
    to(
        "setTabFolderLock",
        r#","password":"other","allowsBiometrics":true"#,
    )?;
    heard.wait("the new password does not lock", locked);
    assert_ne!(Around::secrets(SERVICE), kept);
    to("unlockTabFolder", r#","password":"sesame""#)?;
    heard.hears("folderUnlockFailed", ours);
    to("unlockTabFolder", r#","password":"other""#)?;
    heard.wait("the new password does not open", || !locked());

    // Left idle past the setting it locks, at the latest when what was left of the time is over.
    let limit = Duration::from_mins(5);
    let soon = Duration::from_millis(300);
    around.idle.set(limit.checked_sub(soon).unwrap());
    let minutes = r#"{"key":"folderAutoLockMinutes","value":"5"}"#;
    run(b, "setSetting", minutes)?;
    app.run_until(soon * 2, || false);
    assert!(!locked(), "it locks before its time");
    around.idle.set(limit);
    heard.wait("an idle user leaves the folder open", locked);
    around.idle.set(Duration::ZERO);
    to("unlockTabFolder", r#","password":"other""#)?;
    heard.wait("it does not open again", || !locked());
    around.idle.set(limit);
    run(b, "setSetting", minutes)?;
    heard.wait("a new limit is not looked at", locked);
    around.idle.set(Duration::ZERO);
    to("unlockTabFolder", r#","password":"other""#)?;
    heard.wait("it does not open again", || !locked());

    for granted in [false, true] {
        around.say(granted);
        b.choose(&command(&menu(), "Remove Lock"));
        heard.wait("the removal is not guarded", || {
            // removeTabFolderLock
            around.did("authenticate") == ["Remove the lock of Papers"]
        });
        app.run_until(Duration::from_millis(400), || false);
        assert_eq!(offers("Lock Folder…"), granted);
        assert_eq!(Around::secrets(SERVICE).is_empty(), granted);
    }
    drop(heard);
    delete_folder(b, app, &on_folder)?;
    b.command("switchToRecentTab", &crate::payload("id", first))
}
