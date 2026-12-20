use lilo_core::handler::{Core, tabs::format_id};
use lilo_store::tabs::{Field, Section, SpaceProps, Tab};
use std::io;
use stitch_sdk::json;

#[test]
fn activation_order_survives_reopen_and_drives_switching_and_archiving() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lilo-activation-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let core = Core::open(&dir, |_| {})?;
    core.edit_tabs(|tabs, _| {
        tabs.put_space_props(1, SpaceProps::default());
        for id in 10..14 {
            let mut tab = Tab::default();
            tab.set(Field::Url, Some("https://example.com/"));
            tabs.create_tab(1, id, tab, Section::Unpinned, None, 1)?;
        }
        for id in [11, 10, 12, 11] {
            tabs.activate(1, 1, id, 2)?;
        }
        Ok(())
    })?;
    drop(core);
    let core = Core::open(&dir, |_| {})?;
    let space = format_id(1);
    let call = |action: &str, fields: &str| {
        core.handle(
            format!(
                r#"{{"action":"{action}","payload":{{"space":"{space}","window":1,{fields}}}}}"#
            )
            .as_bytes(),
        )
    };
    let rows = call(
        "tabs.switcher",
        &format!(r#""allowedSpaces":["{space}"],"limit":3"#),
    );
    let state = call("tabs.lifecycle", &format!(r#""spaces":["{space}"]"#));
    let switch = json::parse(&rows)
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row.get("id").unwrap().as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    let last = json::parse(&state).unwrap().as_array().unwrap()[0]
        .get("lastActive")
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned();
    let candidates = core
        .with_tabs(|tabs| tabs.archive_candidates(1, Some(3), &std::collections::HashSet::new()));
    assert_eq!(
        (switch, last, candidates),
        (
            vec![format_id(11), format_id(12), format_id(10)],
            format_id(11),
            vec![10, 12, 13]
        )
    );
    for expected in [12, 10, 13] {
        core.edit_tabs(|tabs, now| tabs.close(tabs.active(1, 1).unwrap(), false, &[], now))?;
        assert_eq!(core.with_tabs(|tabs| tabs.active(1, 1)), Some(expected));
    }
    drop(core);
    lilo_store::drain();
    std::fs::remove_dir_all(dir)
}
