use super::{Browser, Path, Result, WindowApp};
use crate::{payload, support::fixture};
use lilo_core::{
    handler::tabs::{format_id, parse_id},
    page,
};
use lilo_store::tabs::{Id, Tabs};
use stitch_sdk::json;

/// A space of a second profile shares the window with the first's, and none of its sign-ins.
pub(super) fn check(b: &Browser, app: &WindowApp) -> Result<()> {
    let dir = std::env::var("LILO_TEST_CHECKPOINT")?;
    let dir = Path::new(&dir);
    let home = b.active().unwrap();
    let regular = Tabs::open(dir, 0)?.node(home).unwrap().space;
    let base = fixture::serve(
        br"<script>
    const seen=document.cookie.match(/who=(\w+)/)?.[1]||'nobody';
    if(location.pathname!=='/read')document.cookie='who='+location.pathname.slice(1)+'; Path=/';
    document.title=seen;
    </script>",
    )?;
    let open = |path: &str, expected: &str| -> Result<_> {
        let data = format!(r#"{{"url":"{base}{path}"}}"#);
        b.command("createTab", &json::parse(&data)?)?;
        crate::support::loaded(b, app, path, expected);
        Ok(b.active().unwrap())
    };
    open("first", "nobody")?;
    let kept = open("read", "first")?;
    let view = b.view();
    b.command(
        "createSpace",
        &json::parse(br#"{"name":"Office","newProfileName":"Work"}"#)?,
    )?;
    assert!(b.view().is_none(), "the new space shows a page");
    open("read", "nobody")?;
    let second = open("second", "nobody")?;
    open("read", "second")?;

    b.command("switchSpace", &payload("id", regular))?;
    assert_eq!((b.active(), b.view()), (Some(kept), view));
    let office = office(dir, second)?;
    let moved = format!(
        r#"{{"tabId":"{}","spaceId":"{}"}}"#,
        format_id(kept),
        format_id(office)
    );
    b.command("moveTabToSpace", &json::parse(&moved)?)?;
    assert_ne!(b.active(), Some(kept));
    assert!(
        page::view(kept).is_none(),
        "the page kept its first sign-in"
    );
    b.command("switchSpace", &payload("id", office))?;
    b.command("switchTab", &payload("id", kept))?;
    crate::support::loaded(b, app, "read", "second");

    // The space editor hands the shown space to a new profile, which starts signed out; the page comes back in it.
    let edit = format!(
        r#"{{"action":"updateSpace","payload":{{"id":"{}","newProfileName":"Trip","name":"Away"}}}}"#,
        format_id(office)
    );
    b.post("core", &edit);
    assert_eq!(b.active(), Some(kept));
    crate::support::loaded(b, app, "read", "nobody");
    open("third", "nobody")?;
    let trip = owner(dir, kept)?;
    let bye = format!(
        r#"{{"id":"{}","moveTo":"{}"}}"#,
        format_id(trip),
        dir.file_name().unwrap().to_str().unwrap()
    );
    b.command("deleteProfile", &json::parse(&bye)?)?;
    crate::support::loaded(b, app, "third", "first");
    assert!(!dir.with_file_name(format_id(trip)).exists());
    b.command("switchTab", &payload("id", kept))?;
    crate::support::loaded(b, app, "read", "third");

    // Deleting the shown space hands the window to the first space of the list.
    b.command("deleteSpace", &payload("id", office))?;
    for id in [kept, second] {
        assert!(page::view(id).is_none());
    }
    assert!(b.view().is_some(), "the window shows no space");
    b.command("switchSpace", &payload("id", regular))?;
    crate::support::loaded(b, app, "first", "nobody");
    b.command("closeTab", &json::Value::Null)?;
    b.command("switchTab", &payload("id", home))?;
    assert_eq!(b.active(), Some(home));
    Ok(())
}

fn office(dir: &Path, tab: Id) -> Result<Id> {
    let profile = dir.with_file_name(format_id(owner(dir, tab)?));
    Ok(Tabs::open(&profile, 0)?.node(tab).unwrap().space)
}

/// The profile of the folder that holds `tab`.
pub(super) fn owner(dir: &Path, tab: Id) -> Result<Id> {
    lilo_store::drain();
    for profile in std::fs::read_dir(dir.parent().unwrap())? {
        let path = profile?.path();
        if let Some(id) = path.file_name().and_then(|n| parse_id(n.to_str()?))
            && Tabs::open(&path, 0)?.node(tab).is_some()
        {
            assert!(path.join("Stitch").is_dir(), "the profile has no session");
            return Ok(id);
        }
    }
    Err("no profile holds the tab".into())
}
