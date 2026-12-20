use stitch_sdk::window::{META, MenuAction, MenuItem, SHIFT, Shortcut, standard_menu_bar};

pub(super) fn bar() -> Vec<MenuItem> {
    let mut bar = standard_menu_bar("Lilo", true);
    if let Some(MenuItem::Submenu { items, .. }) = bar.get_mut(1) {
        for item in &mut *items {
            if let MenuItem::Item {
                action: MenuAction::CloseWindow,
                shortcut: Some(key),
                ..
            } = item
            {
                key.modifiers |= SHIFT;
            }
        }
        let commands = [
            ("New Tab", "createTab", "t", META),
            ("Close Tab", "closeTab", "w", META),
            ("Reopen Closed Tab", "restoreClosedTab", "t", META | SHIFT),
            ("Open Location", "address", "l", META),
            ("Copy Page URL", "copyPageURL", "c", META | SHIFT),
            ("Zoom In", "zoomIn", "=", META),
            ("Zoom Out", "zoomOut", "-", META),
            ("Actual Size", "zoomReset", "0", META),
            ("Reload", "reload", "r", META),
            ("Back", "goBack", "[", META),
            ("Forward", "goForward", "]", META),
        ];
        items.splice(
            0..0,
            commands.map(|(title, id, key, modifiers)| {
                MenuItem::new(
                    title,
                    MenuAction::Command(id.into()),
                    Some(Shortcut {
                        key: key.into(),
                        modifiers,
                    }),
                )
            }),
        );
    }
    bar
}

#[test]
fn settings_and_close_commands_have_distinct_shortcuts() {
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
    assert_eq!(actions(",", META), [MenuAction::Settings]);
    assert_eq!(actions("w", META), [MenuAction::Command("closeTab".into())]);
    assert_eq!(actions("w", META | SHIFT), [MenuAction::CloseWindow]);
}
