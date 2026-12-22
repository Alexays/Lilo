use super::{Browser, Result, Value, WAIT, WindowApp, json};
use lilo_core::handler::tabs::format_id;
use std::time::Duration;
use stitch_sdk::window::{MenuAction, MenuItem};

/// The titles, commands and check marks of a menu filled as it opens.
pub fn filled(b: &Browser, menu: &str) -> Vec<(String, String, bool)> {
    listed(b.menu(menu))
}

pub fn listed(items: Vec<MenuItem>) -> Vec<(String, String, bool)> {
    let mut out = Vec::new();
    for item in items {
        match item {
            MenuItem::Item {
                title,
                action: MenuAction::Command(command),
                checked,
                ..
            } => out.push((title, command, checked)),
            MenuItem::Submenu { items, .. } => out.extend(listed(items)),
            _ => {}
        }
    }
    out
}

/// The items of the context menu a message of the interface opens.
pub fn context(b: &Browser, action: &str, payload: &str) -> Result<Vec<(String, String, bool)>> {
    Ok(listed(b.context_menu(action, &json::parse(payload)?)))
}

/// The command of the item titled `title`.
pub fn command(items: &[(String, String, bool)], title: &str) -> String {
    let found = items.iter().find(|item| item.0 == title);
    found
        .unwrap_or_else(|| panic!("{title}: {items:?}"))
        .1
        .clone()
}

/// Deletes the folder a message names from its menu. The interface confirms first, on Cancel: Delete is one Tab further.
pub fn delete_folder(b: &Browser, app: &WindowApp, on_folder: &str) -> Result<()> {
    let menu = || context(b, "showFolderContextMenu", on_folder);
    b.choose(&command(&menu()?, "Delete Folder"));
    app.run_until(Duration::from_millis(400), || false);
    assert!(!menu()?.is_empty());
    for (code, text) in [(48, "\t"), (36, "\r")] {
        b.window().dispatch_ui_key_text(b.child(), code, text)?;
    }
    assert!(
        app.run_until(WAIT, || menu().is_ok_and(|menu| menu.is_empty())),
        "the folder is still there"
    );
    app.run_until(Duration::from_millis(400), || false);
    Ok(())
}

/// The context menus of the sidebar, on the active tab and a folder made from it.
fn contexts(b: &Browser, app: &WindowApp) -> Result<()> {
    let tab = b.active().unwrap();
    let on_tab = format!(r#"{{"id":"{}"}}"#, format_id(tab));
    let tab_menu = || context(b, "showTabContextMenu", &on_tab);
    b.choose("bookmarkPage");
    assert!(b.menu_state("bookmarkPage").unwrap().checked);
    let marked = tab_menu()?;
    let edit = command(&marked, "Edit...");
    assert!(edit.contains(r#""event":"beginTabEdit""#) && edit.contains("/menus"));
    assert!(marked.iter().all(|item| item.0 != "Create Folder from Tab"));
    b.choose(&command(&marked, "Unbookmark Tab"));
    b.choose(&command(&tab_menu()?, "Never Sleep"));
    let awake = tab_menu()?;
    assert!(awake.iter().any(|item| item.0 == "Never Sleep" && item.2));
    b.choose(&command(&awake, "Never Sleep"));

    b.choose(&command(&awake, "Create Folder from Tab"));
    let into = tab_menu()?
        .into_iter()
        .find(|item| item.0 == "New Folder" && item.2);
    let into = into.unwrap().1;
    let folder = into.split(r#""parentFolderId":"#).nth(1).unwrap();
    let on_folder = format!(r#"{{"id":{}}}"#, folder.split(',').next().unwrap());
    let folder_menu = || context(b, "showFolderContextMenu", &on_folder);
    b.choose(&command(&folder_menu()?, "Close Folder"));
    let closed = folder_menu()?;
    assert!(command(&closed, "Edit Folder").contains(r#""event":"editTabFolder""#));
    b.choose(&command(&closed, "Open Folder"));
    b.choose(&command(&tab_menu()?, "Remove from Folder"));
    delete_folder(b, app, &on_folder)?;
    assert_eq!(b.active(), Some(tab));

    let ids = format!(
        r#"{{"ids":["{}"],"host":"a.example","name":"A"}}"#,
        format_id(tab)
    );
    let stack = context(b, "showTabStackContextMenu", &ids)?;
    let never = command(&stack, "Don't Stack a.example");
    assert!(never.contains(r#""event":"tabListMenuAction","action":"neverStack""#));
    let hosts = |hosts| {
        let set = r#"{"action":"setSetting","payload":{"key":"sidebarNeverStack","value":""#;
        b.post("core", &format!(r#"{set}{hosts}"}}}}"#));
    };
    hosts("a.example");
    let list = context(b, "showTabListMenu", "{}")?;
    assert!(command(&list, "a.example").contains("stackAgain"));
    hosts("");

    let list = context(b, "showTabListMenu", "{}")?;
    assert!(list.iter().all(|item| item.0 != "a.example"));
    assert!(
        list.iter()
            .any(|item| item.0 == "Stack Tabs by Site" && item.2)
    );
    b.choose(&command(&list, "Sort by Title"));
    let sidebar = context(b, "showSidebarContextMenu", "{}")?;
    assert!(sidebar.iter().any(|item| item.0 == "Left" && item.2));
    b.choose(&command(&sidebar, "Right"));
    let sidebar = context(b, "showSidebarContextMenu", "{}")?;
    assert!(sidebar.iter().any(|item| item.0 == "Right" && item.2));
    b.choose(&command(&sidebar, "Left"));

    let row = r#"{"key":"k","url":"https://a.example/","host":"a.example"}"#;
    let row = context(b, "showHistoryRowMenu", row)?;
    for (title, action) in [
        ("Open", "open"),
        ("Open in New Tab", "openInNewTab"),
        ("Delete", "delete"),
        ("Delete All from a.example\u{2026}", "deleteSite"),
    ] {
        let event = r#"{"event":"historyRowMenuAction","key":"k","action":""#;
        assert_eq!(command(&row, title), format!(r#"{event}{action}"}}"#));
    }
    Ok(())
}

/// The menu bar and shortcuts, by the commands their items hold.
pub fn exercise(b: &Browser, app: &WindowApp, url: &str) -> Result<()> {
    let first = b.active().unwrap();
    let space = filled(b, "spaces").into_iter().find(|item| item.2).unwrap();
    let open = format!(r#"{{"url":"{url}menus"}}"#);
    b.command("createTab", &json::parse(&open)?)?;
    let second = b.active().unwrap();
    super::loaded(b, app, "/menus", "Loaded");
    b.choose("previousTab");
    assert_ne!(b.active(), Some(second));
    b.choose("nextTab");
    assert_eq!(b.active(), Some(second));
    b.choose("tab.select1");
    assert_ne!(b.active(), Some(second));
    b.choose("tab.select9");
    assert_eq!(b.active(), Some(second));

    let state = |command| b.menu_state(command).unwrap();
    assert!(!state("bookmarkPage").checked);
    b.choose("togglePinActiveTab");
    assert_eq!(
        state("togglePinActiveTab").title.as_deref(),
        Some("Unpin Tab")
    );
    b.command("unpinTab", &crate::payload("id", second))?;
    assert_eq!(
        state("togglePinActiveTab").title.as_deref(),
        Some("Pin Tab")
    );
    b.command("pinTab", &crate::payload("id", second))?;
    b.choose("togglePinActiveTab");
    assert_eq!(
        state("togglePinActiveTab").title.as_deref(),
        Some("Pin Tab")
    );
    b.choose("toggleMute");
    assert_eq!(state("toggleMute").title.as_deref(), Some("Unmute Tab"));
    let on_tab = format!(r#"{{"id":"{}"}}"#, format_id(second));
    b.command("unmuteTab", &json::parse(&on_tab)?)?;
    b.command("muteTab", &json::parse(&on_tab)?)?;
    b.choose(&command(
        &context(b, "showTabContextMenu", &on_tab)?,
        "Unmute Tab",
    ));
    assert_eq!(state("toggleMute").title.as_deref(), Some("Mute Tab"));
    b.choose("reloadWithoutCache");
    super::loaded(b, app, "/menus", "Loaded");
    assert!(!state("goForward").enabled && !state("closeSplitView").enabled);
    b.choose("toggleSidebar");
    assert_eq!(
        state("toggleSidebar").title.as_deref(),
        Some("Show Sidebar")
    );
    b.post(
        "core",
        r#"{"action":"setSidebarCollapseLocked","payload":{"locked":true}}"#,
    );
    b.choose("toggleSidebar");
    assert_eq!(
        state("toggleSidebar").title.as_deref(),
        Some("Show Sidebar")
    );
    b.post(
        "core",
        r#"{"action":"setSidebarCollapseLocked","payload":{"locked":false}}"#,
    );
    b.choose("toggleSidebar");

    // Closed, then reopened from its menu, which is a tab of its own afterwards.
    b.choose("closeTab");
    let closed = filled(b, "recentlyClosed").remove(0);
    assert!(closed.0.ends_with("/menus"), "{closed:?}");
    b.choose(&closed.1);
    super::loaded(b, app, "/menus", "Loaded");
    assert_eq!(b.active(), Some(second));
    let visited = || {
        filled(b, "recentlyVisited")
            .iter()
            .any(|item| item.1.contains("/menus"))
    };
    assert!(
        app.run_until(WAIT, visited),
        "the page is not in the history"
    );

    contexts(b, app)?;

    // A tab of another space, by the switcher: the space comes with it.
    b.post(
        "ui",
        r#"{"action":"createSpace","payload":{"name":"Menus","icon":"star"}}"#,
    );
    let spaces = filled(b, "spaces");
    let other = spaces.iter().find(|item| item.2).unwrap().clone();
    assert!(other.0.ends_with("Menus"), "{spaces:?}");
    let shown = b.active();
    b.choose("recentNext");
    app.run_until(Duration::from_millis(600), || false);
    let (width, height) = b.window().content_size();
    // The tiles are centered beside the sidebar: past the middle, one is there and it is never the first.
    let (x, y) = (f64::midpoint(260.0, width) + 60.0, height * 0.5);
    b.window().dispatch_ui_mouse_click(b.child(), x, y)?;
    assert!(
        app.run_until(WAIT, || b.active() != shown),
        "a click in the switcher shows no tab: {shown:?} at {x}x{y}"
    );
    let recent = format!(r#"{{"id":"{}"}}"#, format_id(second));
    b.command("switchToRecentTab", &json::parse(&recent)?)?;
    assert_eq!(b.active(), Some(second));
    assert_eq!(
        filled(b, "spaces")
            .into_iter()
            .find(|item| item.2)
            .unwrap()
            .0,
        space.0
    );
    let moves = filled(b, "moveToSpace");
    let into = moves.iter().find(|item| item.0 == other.0).unwrap();
    let ids = format!(r#"["{}","{}"]"#, format_id(second), format_id(first));
    let both = format!(r#"{{"id":"{}","selectedIds":{ids}}}"#, format_id(second));
    let stack = format!(r#"{{"ids":{ids},"host":"a.example","name":"A"}}"#);
    for (action, on) in [
        ("showTabContextMenu", both),
        ("showTabStackContextMenu", stack),
    ] {
        let moves = command(&context(b, action, &on)?, &other.0);
        assert_eq!(moves.matches("moveTabToSpace").count(), 2, "{moves}");
    }
    b.choose(&into.1);
    assert_ne!(b.active(), Some(second));
    b.choose(&other.1);
    assert_eq!(b.active(), Some(second));
    // A folder takes its tab along to the other space, and back.
    let id = |command: &str| {
        let id = command.split('"').find(|part| part.len() == 36);
        id.unwrap().to_owned()
    };
    let box_up = format!(r#"{{"name":"Box","ids":["{}"]}}"#, format_id(second));
    b.command("createFolder", &json::parse(&box_up)?)?;
    let folder = command(&filled(b, "moveToFolder"), "Box");
    let folder = folder.split(r#""parentFolderId":"#).nth(1).unwrap();
    for to in [&space, &other] {
        let (folder, to) = (id(folder), id(&to.1));
        let send = format!(r#"{{"folderId":"{folder}","spaceId":"{to}"}}"#);
        b.command("moveFolderToSpace", &json::parse(&send)?)?;
        assert_ne!(b.active(), Some(second));
        b.command("switchToRecentTab", &json::parse(&recent)?)?;
        assert_eq!(b.active(), Some(second));
        let shown = filled(b, "spaces").into_iter().find(|item| item.2);
        assert_eq!(id(&shown.unwrap().1), to);
    }
    b.choose(&command(&filled(b, "moveToFolder"), "Remove from Folder"));
    b.choose("nextSpace");
    assert_ne!(b.active(), Some(second));
    b.choose("previousSpace");
    assert_eq!(b.active(), Some(second));
    b.command("createTab", &json::parse(&open)?)?;
    b.choose("closeOtherTabs");
    assert_ne!(b.active(), Some(second));
    assert!(!state("closeOtherTabs").enabled && !state("nextTab").enabled);
    b.choose("restoreClosedTab");
    assert!(state("closeOtherTabs").enabled);
    // Only an address above the page has a toolbar to hide.
    let address = |place| {
        let set = r#"{"action":"setSetting","payload":{"key":"addressPlacement","value":""#;
        b.post("core", &format!(r#"{set}{place}"}}}}"#));
    };
    assert!(!state("toggleToolbar").enabled);
    address("page");
    for title in ["Hide Toolbar", "Show Toolbar"] {
        assert_eq!(state("toggleToolbar").title.as_deref(), Some(title));
        b.choose("toggleToolbar");
    }
    address("tabs");

    // What Edit substitutes and checks is checked in its menu.
    for command in [
        "checkSpellingWhileTyping",
        "correctSpelling",
        "smartQuotes",
        "smartDashes",
        "textReplacement",
    ] {
        let before = state(command).checked;
        b.choose(command);
        assert_ne!(state(command).checked, before, "{command}");
        b.choose(command);
        assert_eq!(state(command).checked, before, "{command}");
    }

    // Its keys go to another action and come back.
    let set = r#"{"action":"setShortcut","payload":{"id":"tab.duplicate","combo":"⌃1"}}"#;
    b.post("ui", set);
    let digit = |b: &Browser| match b.menu("spaces").into_iter().nth(3) {
        Some(MenuItem::Item { shortcut, .. }) => shortcut.is_some(),
        item => panic!("{item:?}"),
    };
    assert!(!digit(b));
    b.post(
        "ui",
        r#"{"action":"applyShortcutPreset","payload":{"preset":"lilo"}}"#,
    );
    b.post("ui", r#"{"action":"getShortcuts"}"#);
    assert!(digit(b));

    b.choose("closeTab");
    // Straight to a tab: the space's own is blank, and would open the command bar.
    b.command("switchToRecentTab", &crate::payload("id", first))?;
    assert_eq!(b.active(), Some(first));
    let id = other.1.split('"').find(|part| part.len() == 36).unwrap();
    b.command("deleteSpace", &json::parse(&format!(r#"{{"id":"{id}"}}"#))?)?;
    app.run_until(Duration::from_millis(100), || false);
    b.command("focusPage", &Value::Null)
}
