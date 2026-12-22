use super::*;
use crate::shortcuts::tests::open;
use stitch_sdk::window::{ALT, CONTROL, META, SHIFT};

fn walk(items: &[MenuItem], visit: &mut dyn FnMut(&MenuItem)) {
    for item in items {
        visit(item);
        if let MenuItem::Submenu { items, .. } = item {
            walk(items, visit);
        }
    }
}

#[test]
fn every_shortcut_of_the_menu_bar_runs_one_action() {
    let (dir, shortcuts) = open("menu-bar");
    let mut keys = Vec::new();
    walk(&bar(&shortcuts), &mut |item| {
        if let MenuItem::Item {
            action,
            shortcut: Some(shortcut),
            ..
        } = item
        {
            keys.push((
                shortcut.key.clone(),
                shortcut.modifiers,
                action.clone(),
                shortcut.page_first,
            ));
        }
    });
    for (at, (key, modifiers, ..)) in keys.iter().enumerate() {
        let twin = keys[..at]
            .iter()
            .any(|(k, m, ..)| (k, m) == (key, modifiers));
        assert!(!twin, "{key} {modifiers}");
    }
    for (key, modifiers, action, page_first) in [
        ("f", META, "showFindBar", true),
        ("w", META, "closeTab", false),
        ("w", META | SHIFT, "closeWindow", false),
        ("3", META, "tab.select3", false),
        ("Tab", CONTROL, "recentNext", false),
        ("=", META | SHIFT, "zoomIn", true),
        ("Backspace", META | SHIFT, "openClearBrowsingData", true),
        ("2", CONTROL, "space.select2", false),
    ] {
        let action = MenuAction::Command(action.into());
        let expected = (key.to_owned(), modifiers, action, page_first);
        assert!(keys.contains(&expected), "{expected:?}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_action_has_one_id_and_a_command_of_its_own() {
    let mut ids = std::collections::HashSet::new();
    let mut done = Vec::new();
    for action in actions() {
        assert!(ids.insert(action.id.clone()), "{action:?}");
        assert!(!done.contains(&action.does), "{action:?}");
        done.push(action.does);
    }
    assert!(ids.len() > 50);
}

#[test]
fn unlocked_developer_tools_add_their_items() {
    let (dir, shortcuts) = open("developer");
    let sends = |event: &str| {
        let mut found = false;
        let event = MenuAction::Command(format!(r#"{{"event":"{event}"}}"#));
        walk(&bar(&shortcuts), &mut |item| {
            found |= matches!(item, MenuItem::Item { action, .. } if *action == event);
        });
        found
    };
    assert!(sends("startOnboarding") && sends("openDiagnostics"));
    assert!(!sends("openDesignSystem") && !sends("openProcessManager"));
    let settings = &shortcuts.settings;
    settings.set("developerToolsUnlocked", Some("true"));
    assert!(sends("openDesignSystem") && sends("openProcessManager"));
    let listed = actions();
    for (id, keys) in [
        ("app.processManager", None),
        ("littleWindow.new", Some("⌥⌘n")),
    ] {
        let action = listed.iter().find(|action| action.id == id).unwrap();
        assert_eq!(action.defaults.first().map(String::as_str), keys);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_system_s_own_actions_have_their_keys() {
    let (dir, shortcuts) = open("stock");
    let mut items = Vec::new();
    walk(&bar(&shortcuts), &mut |item| {
        if let MenuItem::Item {
            action, shortcut, ..
        } = item
        {
            let keys = shortcut.as_ref().map(|s| (s.key.clone(), s.modifiers));
            items.push((action.clone(), keys));
        }
    });
    for (action, keys) in [
        (MenuAction::About, None),
        (MenuAction::Hide, Some(("h", META))),
        (MenuAction::HideOthers, Some(("h", META | ALT))),
        (MenuAction::ShowAll, None),
        (MenuAction::Quit, Some(("q", META))),
        (MenuAction::Undo, Some(("z", META))),
        (MenuAction::Redo, Some(("z", META | SHIFT))),
        (MenuAction::Cut, Some(("x", META))),
        (MenuAction::Copy, Some(("c", META))),
        (MenuAction::Paste, Some(("v", META))),
        (
            MenuAction::PasteAsPlainText,
            Some(("v", META | ALT | SHIFT)),
        ),
        (MenuAction::Delete, None),
        (MenuAction::SelectAll, Some(("a", META))),
        (MenuAction::ShowSpelling, Some((":", META))),
        (MenuAction::CheckSpelling, Some((";", META))),
        (MenuAction::ShowSubstitutions, None),
        (MenuAction::UpperCase, None),
        (MenuAction::LowerCase, None),
        (MenuAction::Capitalize, None),
        (MenuAction::StartSpeaking, None),
        (MenuAction::StopSpeaking, None),
        (MenuAction::ToggleFullscreen, Some(("f", META | CONTROL))),
        (MenuAction::Minimize, Some(("m", META))),
        (MenuAction::Zoom, None),
        (MenuAction::BringAllToFront, None),
    ] {
        let item = (action, keys.map(|(key, held)| (key.to_owned(), held)));
        assert!(items.contains(&item), "{item:?}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn moving_the_tabs_runs_from_the_keys_the_user_gives_it() {
    let (dir, mut shortcuts) = open("tab-position");
    for edge in ["Left", "Right", "Top", "Bottom"] {
        shortcuts.set(&format!("tabs.position{edge}"), Some(vec!["⌃⌥1".into()]));
        let edge = edge.to_lowercase();
        let mut runs = Vec::new();
        walk(&bar(&shortcuts), &mut |item| {
            if let MenuItem::Item {
                action: MenuAction::Command(command),
                shortcut: Some(shortcut),
                hidden: true,
                ..
            } = item
                && (&*shortcut.key, shortcut.modifiers) == ("1", CONTROL | ALT)
            {
                runs.push(command.clone());
            }
        });
        let set = r#"{"action":"setSetting","payload":{"key":"tabPosition","value":""#;
        assert_eq!(runs, [format!(r#"{set}{edge}"}}}}"#)]);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_help_menu_records_a_performance_session() {
    let (dir, shortcuts) = open("help-menu");
    let mut title = None;
    walk(&bar(&shortcuts), &mut |item| {
        if let MenuItem::Item {
            action,
            title: named,
            ..
        } = item
            && *action == MenuAction::Command("togglePerfRecording".into())
        {
            title = Some(named.clone());
        }
    });
    assert_eq!(title.as_deref(), Some("Record Performance Session"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_hidden_develop_menu_keeps_its_shortcuts() {
    let (dir, shortcuts) = open("develop");
    let shown = |on: &str| {
        shortcuts.settings.set("showDevelopMenu", Some(on));
        let bar = bar(&shortcuts);
        let title = say("Develop");
        let listed = bar
            .iter()
            .any(|item| matches!(item, MenuItem::Submenu { title: named, .. } if *named == title));
        let mut keys = Vec::new();
        walk(&bar, &mut |item| {
            if let MenuItem::Item {
                action: MenuAction::Command(command),
                shortcut: Some(_),
                hidden,
                ..
            } = item
                && ["showInspector", "viewPageSource"].contains(&command.as_str())
            {
                keys.push((command.clone(), *hidden));
            }
        });
        keys.sort_unstable();
        (listed, keys)
    };
    let keys =
        |hidden| ["showInspector", "viewPageSource"].map(|command| (command.to_owned(), hidden));
    assert_eq!(shown("true"), (true, keys(false).to_vec()));
    assert_eq!(shown("false"), (false, keys(true).to_vec()));
    assert_eq!(shown("true"), (true, keys(false).to_vec()));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_terminals_have_their_items_and_keys() {
    crate::words::speak(Some("en"));
    let (dir, shortcuts) = open("terminals");
    let mut items = Vec::new();
    walk(&bar(&shortcuts), &mut |item| {
        if let MenuItem::Item {
            title,
            action: MenuAction::Command(command),
            shortcut,
            ..
        } = item
        {
            let keys = shortcut.as_ref().map(|s| (s.key.clone(), s.modifiers));
            items.push((title.clone(), command.clone(), keys));
        }
    });
    let listed = actions();
    for (id, title, command, key, modifiers) in [
        (
            "terminal.newTab",
            "New Terminal Tab",
            "newTerminal",
            "`",
            CONTROL,
        ),
        (
            "terminal.newBeside",
            "New Terminal Beside",
            "newTerminalBeside",
            "d",
            META,
        ),
        (
            "terminal.newBelow",
            "New Terminal Below",
            "newTerminalBelow",
            "d",
            META | SHIFT,
        ),
        (
            "terminal.nextWaiting",
            "Show Next Waiting Terminal",
            "showNextWaitingTerminal",
            "j",
            META | CONTROL,
        ),
    ] {
        assert!(listed.iter().any(|action| action.id == id), "{id}");
        let keys = Some((key.to_owned(), modifiers));
        let expected = (title.to_owned(), command.to_owned(), keys);
        assert!(items.contains(&expected), "{expected:?}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}
