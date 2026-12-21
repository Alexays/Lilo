use super::{Browser, Path, Result, WindowApp};
use crate::{
    payload,
    support::{
        fixture,
        visibility::layout::{check_zoom, sidebar_width},
    },
};
use lilo_core::page;
use lilo_store::tabs::Tabs;
use stitch_sdk::json::{self, Value};

pub(super) fn check(b: &Browser<'_>, app: &WindowApp) -> Result<()> {
    let dir = std::env::var("LILO_TEST_CHECKPOINT")?;
    let dir = Path::new(&dir);
    let home = b.active().unwrap();
    let regular = Tabs::open(dir, 0)?.node(home).unwrap().space;
    assert_eq!(b.private_space(), None);
    let base = fixture::serve(
        br"<script>
    const key = location.pathname.slice(1);
    if(key !== 'read'){
        localStorage.setItem('scope',key);
        document.cookie='scope='+key+'; Path=/';
    }
    const cookie=document.cookie.split('; ').find(c=>c.startsWith('scope='));
    document.title=(localStorage.getItem('scope')||'empty')+'|'+(cookie||'none');
    </script>",
    )?;
    let load = |action: &str, path: &str, expected: &str| -> Result<()> {
        let data = format!(r#"{{"url":"{base}{path}"}}"#);
        b.command(action, &json::parse(&data)?)?;
        crate::support::loaded(b, app, path, expected);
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
        let space = b.private_space().unwrap();
        load("createTab", "read", "empty|none")?;
        load("navigate", key, &format!("{key}|scope={key}"))?;
        spaces.push((space, b.active().unwrap()));
    }
    let (one, tab) = spaces[0];
    b.command("switchSpace", &payload("id", one))?;
    assert_eq!(b.active(), Some(tab));
    let peek = format!(r#"{{"url":"{base}read"}}"#);
    b.command("peekURL", &json::parse(&peek)?)?;
    assert!(
        app.run_until(crate::WAIT, || b.peek().is_some_and(|v| {
            v.state()
                .is_ok_and(|s| s.title() == "private-one|scope=private-one")
        })),
        "Peek title {:?}",
        b.peek().unwrap().state()?.title()
    );
    let metrics = format!("{}second#metrics", crate::support::server()?);
    let metrics = format!(r#"{{"url":"{metrics}"}}"#);
    let open = || b.command("createTab", &json::parse(&metrics)?);
    open()?;
    let width = sidebar_width(b, app);
    b.command("zoomIn", &Value::Null)?;
    check_zoom(b, app, width, 110);
    b.command("switchSpace", &payload("id", regular))?;
    assert!(b.peek().is_none());
    assert_eq!(b.active(), Some(normal));
    open()?;
    check_zoom(b, app, width, 100);
    b.command("closeTab", &Value::Null)?;
    b.command("switchTab", &payload("id", normal))?;
    b.command("switchSpace", &payload("id", one))?;
    check_zoom(b, app, width, 110);
    b.command("zoomReset", &Value::Null)?;
    check_zoom(b, app, width, 100);
    b.command("switchSpace", &payload("id", regular))?;
    load("navigate", "read", "normal|scope=normal")?;
    for (space, id) in spaces {
        b.command("deleteSpace", &payload("id", space))?;
        assert!(page::view(id).is_none());
    }
    b.command("closeTab", &payload("id", normal))?;
    b.command("switchTab", &payload("id", home))?;
    assert_eq!(b.private_space(), None);
    lilo_store::drain();
    assert!(holds(dir, "/normal")?);
    assert!(
        !holds(fixture::root(dir), "private-")?,
        "a private page reached the disk"
    );
    Ok(())
}

fn holds(path: &Path, text: &str) -> std::io::Result<bool> {
    if !path.is_dir() {
        let bytes = std::fs::read(path)?;
        return Ok(bytes.windows(text.len()).any(|w| w == text.as_bytes()));
    }
    for entry in std::fs::read_dir(path)? {
        if holds(&entry?.path(), text)? {
            return Ok(true);
        }
    }
    Ok(false)
}
