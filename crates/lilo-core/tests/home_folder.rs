use lilo_core::handler::{
    Core,
    app::AppCore,
    tabs::{format_id, parse_id},
};
use lilo_store::{app::App, settings::Settings, tabs::Id};
use std::{error::Error, path::Path};
use stitch_sdk::json;

const WORK: Id = 0xA0;
const HOME: Id = 0xB0;

fn index(root: &Path) -> Vec<(Id, Id, String)> {
    lilo_store::drain();
    let app = App::open(root).unwrap();
    app.spaces()
        .iter()
        .map(|s| (s.id, s.profile, s.props.name.to_string()))
        .collect()
}

/// A folder of two profiles, as the app lays it out: spaces 1 and 3 at work, 2 and 4 at home.
fn folder(root: &Path) -> Result<(), Box<dyn Error>> {
    let state = Settings::open(root, "state")?.0;
    for (id, name) in [(WORK, "Work"), (HOME, "Home")] {
        let value = format!(r##"{{"name":"{name}","color":"#112233","isDefault":false}}"##);
        state.set(&format!("profile {}", format_id(id)), Some(&value));
    }
    let home = format_id(HOME);
    state.set("app lastActiveProfileId", Some(&format!("\"{home}\"")));
    let last = format!("\"{}\"", format_id(4));
    state.set(&format!("{home} lastActiveSpaceId"), Some(&last));
    let app = AppCore::open(root)?;
    for id in 1..=4 {
        let profile = format_id(if id % 2 == 1 { WORK } else { HOME });
        let space = format_id(id);
        let reply = app.handle(
            format!(
                r#"{{"action":"createSpace","id":"{space}","profileId":"{profile}","payload":{{"name":"{id}"}}}}"#
            )
            .as_bytes(),
        );
        assert!(!reply.starts_with(b"{\"error"));
        let dir = root.join("Profiles").join(&profile);
        std::fs::create_dir_all(&dir)?;
        let core = Core::open(&dir, |_| {})?;
        core.handle(
            format!(
                r#"{{"action":"spaces.put","payload":{{"id":"{space}","name":"{id}","sortOrder":{id}}}}}"#
            )
            .as_bytes(),
        );
    }
    // The index moves on without the profile: a new icon, and a space the profile never saw.
    for message in [
        format!(
            r#"{{"action":"updateSpace","payload":{{"id":"{}","icon":"star"}}}}"#,
            format_id(4)
        ),
        format!(
            r#"{{"action":"createSpace","id":"{}","profileId":"{home}","payload":{{"name":"5"}}}}"#,
            format_id(5)
        ),
    ] {
        assert!(!app.handle(message.as_bytes()).starts_with(b"{\"error"));
    }
    lilo_store::drain();
    Ok(())
}

#[test]
fn the_last_profile_opens_and_only_its_spaces_change_in_the_index() -> Result<(), Box<dyn Error>> {
    let root = std::env::temp_dir().join(format!("lilo-home-{}", std::process::id()));
    std::fs::create_dir(&root)?;
    folder(&root)?;
    lilo_store::drain();
    let before = std::fs::read(root.join("app.log"))?;
    let core = Core::open_home(&root, |_| {})?;
    let boot = core.restore_window(7)?;
    let state = json::parse(&boot)?;
    assert_eq!(core.profile_id(), HOME);
    assert_eq!(core.with_tabs(|t| t.shown_space(7)), Some(4));
    let profile = &state.get("profiles").unwrap().as_array().unwrap()[0];
    let text = |key| profile.get(key).and_then(json::Value::as_str);
    assert_eq!(text("name"), Some("Home"));
    assert_eq!(text("color"), Some("#112233"));
    lilo_store::drain();
    let opened = std::fs::read(root.join("app.log"))?;
    assert_eq!(opened, before, "opening changed the index");
    core.with_tabs(|t| {
        assert_eq!(t.space(4).unwrap().props.icon.as_ref(), "star");
        assert_eq!(t.space(5).unwrap().props.name.as_ref(), "5");
    });

    let act = |action: &str, payload: &str| {
        let message = format!(r#"{{"action":"{action}","payload":{payload}}}"#);
        core.dispatch(Some(7), json::parse(&message));
    };
    let last = format_id(4);
    act("updateSpace", &format!(r#"{{"id":"{last}","name":"Den"}}"#));
    act("moveSpace", &format!(r#"{{"id":"{last}","toIndex":0}}"#));
    let payload = json::parse(br#"{"name":"New"}"#)?;
    assert!(core.change_space(7, "createSpace", &payload, None)?);
    let new = core.with_tabs(|t| t.shown_space(7)).unwrap();
    core.delete_space(7, 2, false)?;
    let after = index(&root);
    let of = |profile| {
        let own = after.iter().filter(move |s| s.1 == profile);
        own.map(|s| (s.0, s.2.as_str())).collect::<Vec<_>>()
    };
    assert_eq!(of(WORK), [(1, "1"), (3, "3")]);
    assert_eq!(of(HOME), [(4, "Den"), (5, "5"), (new, "New")]);
    drop(core);
    lilo_store::drain();
    let core = Core::open_home(&root, |_| {})?;
    core.restore_window(7)?;
    assert_eq!(core.with_tabs(|t| t.shown_space(7)), Some(new));
    drop(core);
    lilo_store::drain();
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn an_empty_folder_gets_a_profile_the_app_can_list() -> Result<(), Box<dyn Error>> {
    let root = std::env::temp_dir().join(format!("lilo-home-new-{}", std::process::id()));
    std::fs::create_dir(&root)?;
    let core = Core::open_home(&root, |_| {})?;
    core.restore_window(1)?;
    drop(core);
    lilo_store::drain();
    let mut profiles = Vec::new();
    Settings::open(&root, "state")?.0.each(|key, _| {
        profiles.extend(key.strip_prefix("profile ").and_then(parse_id));
    });
    assert_eq!(profiles, [1]);
    assert_eq!(index(&root), [(1, 1, "Lilo".into())]);
    std::fs::remove_dir_all(root)?;
    Ok(())
}
