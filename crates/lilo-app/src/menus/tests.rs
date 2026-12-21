use super::*;

#[test]

fn menu_shortcuts_are_unambiguous() {
    let bar = bar();
    let actions = |key: &str, modifiers| {
        bar.iter()
            .filter_map(|menu| match menu {
                MenuItem::Submenu { items, .. } => Some(items),
                _ => None,
            })
            .flatten()
            .filter_map(|item| match item {
                MenuItem::Item {
                    action,
                    shortcut: Some(s),
                    ..
                } if s.key == key && s.modifiers == modifiers => Some(action.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    for (key, modifiers, action) in [
        ("f", META, "showFindBar"),
        ("g", META, "findNext"),
        ("g", META | SHIFT, "findPrevious"),
    ] {
        assert_eq!(
            actions(key, modifiers),
            [MenuAction::Command(action.into())]
        );
    }
    assert_eq!(actions(",", META), [MenuAction::Settings]);
    assert_eq!(actions("w", META), [MenuAction::Command("closeTab".into())]);
    assert_eq!(
        actions("w", META | SHIFT),
        [MenuAction::Command("closeWindow".into())]
    );
}
