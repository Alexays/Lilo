use super::*;
use crate::shortcuts::tests::open;
use stitch_sdk::window::{CONTROL, META, SHIFT};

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
fn an_action_has_one_id() {
    let mut ids = std::collections::HashSet::new();
    for action in actions() {
        assert!(ids.insert(action.id.clone()), "{action:?}");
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
