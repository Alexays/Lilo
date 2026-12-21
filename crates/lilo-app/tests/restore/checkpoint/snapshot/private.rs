use super::{Browser, Path, Result, WindowApp};
use crate::{payload, restore::probe, support::fixture};
use lilo_core::{chrome, handler::tabs::parse_id, page};
use lilo_store::tabs::Tabs;
use stitch_sdk::{
    Context,
    json::{self, Value},
};

pub(super) fn check(b: &Browser<'_>, app: &WindowApp) -> Result<()> {
    let dir = std::env::var("LILO_TEST_CHECKPOINT")?;
    let dir = Path::new(&dir);
    let home = b.active().unwrap();
    let regular = Tabs::open(dir, 0)?.node(home).unwrap().space;
    let ctx = Context::new()?;
    let mut observer = probe::attach(&ctx)?;
    let base = fixture::serve(
        br#"<script>
    const key = location.pathname.slice(1);
    if(key !== 'read'){
        localStorage.setItem('scope',key);
        document.cookie='scope='+key+'; Path=/';
    }
    requestAnimationFrame(()=>{
        const cookie=document.cookie.split('; ').find(c=>c.startsWith('scope='));
        document.title=(localStorage.getItem('scope')||'empty')+'|'+(cookie||'none');
    });
    </script>"#,
    )?;
    let load = |action: &str, path: &str, expected: &str| -> Result<()> {
        let data = format!(r#"{{"url":"{base}{path}"}}"#);
        b.command(action, &json::parse(&data)?)?;
        assert!(
            app.run_until(crate::WAIT, || b.view().is_some_and(|v| v
                .state()
                .is_ok_and(|s| !s.loading()
                    && s.url().ends_with(path)
                    && s.title() == expected))),
            "expected {expected}, got {:?}",
            b.view().unwrap().state()?.title()
        );
        Ok(())
    };
    load("createTab", "normal", "normal|scope=normal")?;
    let normal = b.active().unwrap();
    let mut spaces = Vec::new();
    for key in ["private-one", "private-two"] {
        b.command(
            "createSpace",
            &json::parse(br#"{"name":"Temporary","isPrivate":true}"#)?,
        )?;
        assert!(b.view().is_none(), "private space not created");
        let mut space = None;
        probe::drain(&mut observer, |msg| {
            if msg.get("event").and_then(Value::as_str) == Some("spaceCreated") {
                assert!(msg.get("isPrivate").unwrap().truthy());
                space = msg.get("id").and_then(Value::as_str).and_then(parse_id);
            }
        })?;
        load("createTab", "read", "empty|none")?;
        load("navigate", key, &format!("{key}|scope={key}"))?;
        spaces.push((space.unwrap(), b.active().unwrap()));
    }
    let (one, tab) = spaces[0];
    b.command("switchSpace", &payload("id", one))?;
    assert_eq!(b.active(), Some(tab));
    let peek = format!(r#"{{"url":"{base}read"}}"#);
    b.command("peekURL", &json::parse(&peek)?)?;
    assert!(app.run_until(crate::WAIT, || b.peek().is_some_and(|v| {
        v.state()
            .is_ok_and(|s| s.title() == "private-one|scope=private-one")
    })));
    b.command("switchSpace", &payload("id", regular))?;
    assert!(b.peek().is_none());
    assert_eq!(b.active(), Some(normal));
    load("navigate", "read", "normal|scope=normal")?;
    for (space, id) in spaces {
        b.command("deleteSpace", &payload("id", space))?;
        assert!(page::view(id).is_none());
    }
    b.command("closeTab", &payload("id", normal))?;
    b.command("switchTab", &payload("id", home))?;
    chrome::detach(1);
    lilo_store::drain();
    let log = std::fs::read(dir.join("tabs.log"))?;
    assert!(!String::from_utf8_lossy(&log).contains("private-"));
    Ok(())
}
