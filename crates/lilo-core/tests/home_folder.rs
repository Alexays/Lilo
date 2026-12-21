use lilo_core::handler::{
    Core, Opening,
    app::AppCore,
    tabs::{format_id, parse_id},
};
use lilo_store::{
    app::App,
    settings::Settings,
    tabs::{Field, Id, Section},
};
use std::{error::Error, path::Path, sync::Arc};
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

fn open(root: &Path) -> std::io::Result<Core> {
    let home = Arc::new(AppCore::open(root)?);
    Core::open_profile(&home, home.first_profile(), |_| {})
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
    let core = open(&root)?;
    let boot = core.open_window(7, Opening::Last)?;
    let state = json::parse(&boot)?;
    assert_eq!(core.profile_id(), HOME);
    assert_eq!(core.with_tabs(|t| t.shown_space(7)), Some(4));
    let rows = |key| state.get(key).unwrap().as_array().unwrap();
    let named = |key, name| {
        let text = |row: &json::Value<'_>, key| {
            row.get(key)
                .and_then(json::Value::as_str)
                .map(str::to_owned)
        };
        let row = rows(key)
            .iter()
            .find(|r| text(r, "name").as_deref() == Some(name));
        row.and_then(|r| {
            text(
                r,
                if key == "spaces" {
                    "profileId"
                } else {
                    "color"
                },
            )
        })
    };
    for name in ["Work", "Home"] {
        assert_eq!(named("profiles", name).as_deref(), Some("#112233"));
    }
    assert_eq!(rows("spaces").len(), 5, "every profile's spaces");
    assert_eq!(named("spaces", "3"), Some(format_id(WORK)));
    assert_eq!(named("spaces", "5"), Some(format_id(HOME)));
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
    core.delete_space(2)?.expect("a hidden space goes");
    let after = index(&root);
    let of = |profile| {
        let own = after.iter().filter(move |s| s.1 == profile);
        own.map(|s| (s.0, s.2.as_str())).collect::<Vec<_>>()
    };
    assert_eq!(of(WORK), [(1, "1"), (3, "3")]);
    assert_eq!(of(HOME), [(4, "Den"), (5, "5"), (new, "New")]);
    drop(core);
    lilo_store::drain();
    let core = open(&root)?;
    core.open_window(7, Opening::Last)?;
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
    let core = open(&root)?;
    core.open_window(1, Opening::Last)?;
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

#[test]
fn a_profile_leaves_its_spaces_to_another_and_goes() -> Result<(), Box<dyn Error>> {
    let root = std::env::temp_dir().join(format!("lilo-home-heir-{}", std::process::id()));
    std::fs::create_dir(&root)?;
    folder(&root)?;
    let app = Arc::new(AppCore::open(&root)?);
    let home = Core::open_profile(&app, HOME, |_| {})?;
    let work = Core::open_profile(&app, WORK, |_| {})?;
    home.open_window(7, Opening::Last)?;
    let first = home.new_tab(7, "https://example.com/first", false)?;
    let shown = home.new_tab(7, "https://example.com/shown", false)?;
    let idle = home.new_tab(7, "https://example.com/idle", true)?;
    home.edit_tabs(|tabs, now| {
        tabs.set_pinned(first, true, now)?;
        tabs.archive_tabs(4, &[idle], false, now);
        Ok(())
    })?;
    let states = |profile| {
        let dir = root.join("Profiles").join(format_id(profile));
        dir.join("states").join(format_id(4))
    };
    std::fs::create_dir_all(states(HOME))?;
    for id in [shown, idle] {
        std::fs::write(states(HOME).join(format_id(id)), id.to_le_bytes())?;
    }
    // What a move cut short left at the target gives way to the space as it is.
    work.edit_tabs(|other, now| home.with_tabs(|tabs| other.adopt_space(tabs, 4, now)))?;
    home.edit_tabs(|tabs, _| tabs.rename(first, Some("Kept")))?;
    let order = |root: &Path| index(root).into_iter().map(|s| s.0).collect::<Vec<_>>();
    let before = order(&root);

    assert!(!work.send_space(&home, 4)?, "work does not own it");
    assert!(home.send_space(&work, 4)?);
    assert!(home.with_tabs(|t| t.space(4).is_none() && t.node(shown).is_none()));
    assert!(!states(HOME).exists());
    work.with_tabs(|t| {
        assert_eq!(t.active(7, 4), Some(shown), "the active tab stays");
        assert_eq!(
            t.node(first)
                .unwrap()
                .tab()
                .unwrap()
                .get(Field::CustomTitle),
            Some("Kept")
        );
        assert_eq!(t.node(first).unwrap().section, Section::Pinned);
        assert_eq!(
            t.archived().iter().map(|a| a.id).collect::<Vec<_>>(),
            [idle]
        );
    });
    for id in [shown, idle] {
        assert_eq!(
            std::fs::read(states(WORK).join(format_id(id)))?,
            id.to_le_bytes()
        );
    }
    assert_eq!(order(&root), before);
    assert_eq!(app.space_profile(4), Some(WORK));

    assert!(!app.removable(HOME, None), "it still has spaces");
    assert!(!app.removable(HOME, Some(HOME)));
    assert!(app.delete_profile(HOME, Some(WORK)).is_err());
    for id in app.profile_spaces(HOME) {
        assert!(home.send_space(&work, id)?);
    }
    drop(home);
    assert!(app.removable(HOME, None));
    let events = app.delete_profile(HOME, Some(WORK))?;
    assert_eq!(events.len(), 1, "it was not the default");
    assert!(String::from_utf8_lossy(&events[0]).contains("profileDeleted"));
    assert!(!app.has_profile(HOME) && !app.removable(WORK, None));
    drop((work, app));
    lilo_store::drain();
    assert!(!root.join("Profiles").join(format_id(HOME)).exists());
    let mut keys = Vec::new();
    Settings::open(&root, "state")?
        .0
        .each(|key, _| keys.push(key.to_owned()));
    assert!(
        !keys.iter().any(|k| k.contains(&format_id(HOME))),
        "{keys:?}"
    );
    let core = open(&root)?;
    core.open_window(7, Opening::Last)?;
    assert_eq!(core.with_tabs(|t| t.spaces().count()), 5);
    drop(core);
    lilo_store::drain();
    let _ = std::fs::remove_dir_all(root);
    Ok(())
}

#[test]
fn spaces_of_two_open_profiles_share_one_list() -> Result<(), Box<dyn Error>> {
    let root = std::env::temp_dir().join(format!("lilo-home-two-{}", std::process::id()));
    std::fs::create_dir(&root)?;
    folder(&root)?;
    let app = Arc::new(AppCore::open(&root)?);
    let home = Core::open_profile(&app, HOME, |_| {})?;
    let work = Core::open_profile(&app, WORK, |_| {})?;
    home.open_window(7, Opening::Last)?;
    let act = |action: &str, payload: &str| {
        let message = format!(r#"{{"action":"{action}","payload":{payload}}}"#);
        home.dispatch(Some(7), json::parse(&message));
    };
    let one = format_id(1);
    act("updateSpace", &format!(r#"{{"id":"{one}","name":"Den"}}"#));
    act("moveSpace", &format!(r#"{{"id":"{one}","toIndex":4}}"#));
    let names = |root| index(root).into_iter().map(|s| s.2).collect::<Vec<_>>();
    assert_eq!(names(&root), ["2", "3", "4", "5", "Den"]);

    // A tab signed in at home moves to work with its history, and leaves nothing behind.
    let tab = home.new_tab(7, "https://example.com/", false)?;
    let states = |profile, space| {
        let dir = root.join("Profiles").join(format_id(profile));
        dir.join("states")
            .join(format_id(space))
            .join(format_id(tab))
    };
    std::fs::create_dir_all(states(HOME, 4).parent().unwrap())?;
    std::fs::write(states(HOME, 4), b"history")?;
    assert!(home.send(7, &work, tab, 99, false).is_err());
    assert!(home.with_tabs(|t| t.node(tab).is_some()));
    assert_eq!(home.send(7, &work, tab, 1, false)?, [tab]);
    assert!(home.with_tabs(|t| t.node(tab).is_none()));
    assert_eq!(work.with_tabs(|t| t.node(tab).unwrap().space), 1);
    assert_eq!(std::fs::read(states(WORK, 1))?, b"history");
    assert!(!states(HOME, 4).exists());

    let switch = format!(r#"{{"id":"{one}"}}"#);
    let switch = json::parse(&switch)?;
    assert!(!home.change_space(7, "switchSpace", &switch, None)?);
    assert!(work.change_space(7, "switchSpace", &switch, None)?);
    home.leave_window(7)?;
    work.with_tabs(|t| assert_eq!(t.space(1).unwrap().props.name.as_ref(), "Den"));
    drop((home, work, app));
    lilo_store::drain();
    let app = AppCore::open(&root)?;
    assert_eq!(app.first_profile(), WORK);
    let (id, _) = app.create_profile("Trip", None);
    let rename = format!(r#"{{"id":"{}","name":"Away"}}"#, format_id(id));
    let event = app
        .update_profile(&json::parse(rename.as_bytes())?)
        .unwrap();
    assert!(String::from_utf8(event)?.contains(r##""name":"Away","color":"#92a8ff""##));
    assert_eq!(
        app.first_profile(),
        WORK,
        "a profile without a space opens last"
    );
    drop(app);
    lilo_store::drain();
    std::fs::remove_dir_all(root)?;
    Ok(())
}
