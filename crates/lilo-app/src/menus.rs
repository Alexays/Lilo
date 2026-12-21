use stitch_sdk::window::{META, MenuAction, MenuItem, SHIFT, Shortcut, standard_menu_bar};

#[cfg(test)]
mod tests;

fn command(title: &str, id: &str, key: &str, modifiers: u8) -> MenuItem {
    let shortcut = Shortcut {
        key: key.into(),
        modifiers,
    };
    MenuItem::new(title, MenuAction::Command(id.into()), Some(shortcut))
}

pub(super) fn bar() -> Vec<MenuItem> {
    let mut bar = standard_menu_bar("Lilo", true);
    if let Some(MenuItem::Submenu { items, .. }) = bar.get_mut(1) {
        for item in &mut *items {
            if let MenuItem::Item {
                action: action @ MenuAction::CloseWindow,
                shortcut: Some(key),
                ..
            } = item
            {
                *action = MenuAction::Command("closeWindow".into());
                key.modifiers |= SHIFT;
            }
        }
        items.splice(
            0..0,
            [
                command("New Tab", "createTab", "t", META),
                command("New Window", "newWindow", "n", META),
                command("Close Tab", "closeTab", "w", META),
                command("Reopen Closed Tab", "restoreClosedTab", "t", META | SHIFT),
                command("Open Location", "address", "l", META),
                command("Copy Page URL", "copyPageURL", "c", META | SHIFT),
                command("Zoom In", "zoomIn", "=", META),
                command("Zoom Out", "zoomOut", "-", META),
                command("Actual Size", "zoomReset", "0", META),
                command("Reload", "reload", "r", META),
                command("Back", "goBack", "[", META),
                command("Forward", "goForward", "]", META),
            ],
        );
    }
    if let Some(MenuItem::Submenu { items, .. }) = bar.get_mut(2) {
        items.extend([
            MenuItem::Separator,
            command("Find…", "showFindBar", "f", META),
            command("Find Next", "findNext", "g", META),
            command("Find Previous", "findPrevious", "g", META | SHIFT),
        ]);
    }
    bar
}
