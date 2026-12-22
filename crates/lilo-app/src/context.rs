//! The context menus of the sidebar and its lists. Each item's command is what the menu bar's are: messages or an event.
use super::{
    Host, Id, Result, Value, downloads,
    history::host_of,
    json, parse_id,
    tabs::{item, message},
    words::{say, say_count},
};
use lilo_core::handler::{
    tabs::{format_id, ids},
    ui,
};
use lilo_store::tabs::{Field, Layout, MAX_PANES, Node, Section, Tabs};
use stitch_sdk::window::{MenuItem, SubmenuRole};

/// `{"event":event,key:value}`.
fn event(event: &str, fields: &[(&str, &str)]) -> String {
    let mut out = Vec::from(*br#"{"event":"#);
    json::string(&mut out, event);
    for (key, value) in fields {
        out.push(b',');
        json::string(&mut out, key);
        out.push(b':');
        json::string(&mut out, value);
    }
    out.push(b'}');
    String::from_utf8(out).unwrap_or_default()
}

/// One message for each of `ids`.
fn each(ids: &[Id], action: &str, key: &str) -> String {
    let lines = ids
        .iter()
        .map(|&id| message(action, &[(key, &format_id(id))]));
    lines.collect::<Vec<_>>().join("\n")
}

fn with_ids(action: &str, ids: &[Id], fields: &str) -> String {
    let ids: Vec<_> = ids
        .iter()
        .map(|&id| format!(r#""{}""#, format_id(id)))
        .collect();
    let ids = ids.join(",");
    format!(r#"{{"action":"{action}","payload":{{"ids":[{ids}]{fields}}}}}"#)
}

#[derive(Default)]
pub(super) struct Menu(pub Vec<MenuItem>);

impl Menu {
    pub fn add(&mut self, title: &str, command: String) -> &mut Self {
        self.0.push(item(&say(title), command));
        self
    }

    fn enabled(&mut self, on: bool) -> &mut Self {
        if let Some(MenuItem::Item { enabled, .. }) = self.0.last_mut() {
            *enabled = on;
        }
        self
    }

    fn checked(&mut self, on: bool) -> &mut Self {
        if let Some(MenuItem::Item { checked, .. }) = self.0.last_mut() {
            *checked = on;
        }
        self
    }

    pub fn line(&mut self) {
        if !matches!(self.0.last(), None | Some(MenuItem::Separator)) {
            self.0.push(MenuItem::Separator);
        }
    }

    fn submenu(&mut self, title: &str, items: Vec<MenuItem>) {
        if !items.is_empty() {
            self.0.push(MenuItem::Submenu {
                title: say(title),
                role: SubmenuRole::Plain,
                icon: None,
                items,
            });
        }
    }
}

/// The open tabs of a folder, without those a lock hides.
fn folder_tabs(tabs: &Tabs, folder: Id) -> Vec<Id> {
    let mut found = Vec::new();
    tabs.walk_folder(folder, |id, node, _| {
        if node.tab().is_some() && !tabs.locked(id) {
            found.push(id);
        }
    });
    found
}

impl Host {
    /// The items of a context menu the interface asks for; none for one this file does not have.
    pub(super) fn context_menu(&self, action: &str, payload: &Value<'_>) -> Vec<MenuItem> {
        let text = |key| payload.get(key).and_then(Value::as_str);
        let id = || text("id").and_then(parse_id);
        let space = || text("spaceId").and_then(parse_id).or_else(|| self.space());
        let mut menu = Menu::default();
        match action {
            "showTabContextMenu" => {
                if let Some(id) = id() {
                    let selected = ids(payload, "selectedIds");
                    if selected.len() > 1 && selected.contains(&id) {
                        self.selection_menu(&mut menu, &selected);
                    } else {
                        self.tab_menu(&mut menu, id);
                    }
                }
            }
            "showFolderContextMenu" => {
                if let Some(id) = id() {
                    self.folder_menu(&mut menu, id);
                }
            }
            "showTabStackContextMenu" => {
                let (host, name) = (text("host"), text("name"));
                self.stack_menu(
                    &mut menu,
                    &ids(payload, "ids"),
                    host.unwrap_or_default(),
                    name.unwrap_or_default(),
                );
            }
            "showTabListMenu" => {
                if let Some(space) = space() {
                    self.list_menu(&mut menu, space);
                }
            }
            "showSidebarContextMenu" => {
                if let Some(space) = space() {
                    self.sidebar_menu(&mut menu, space);
                }
            }
            "showExtensionContextMenu" => {
                let id = text("id").unwrap_or_default();
                let pick = |action| event("extensionMenuAction", &[("id", id), ("action", action)]);
                if let Some(pinned) = payload.get("pinned") {
                    menu.0.extend(self.button_items(id));
                    menu.line();
                    let title = if pinned.truthy() {
                        "Unpin from Address Bar"
                    } else {
                        "Pin to Address Bar"
                    };
                    menu.add(title, pick("togglePin"));
                }
                menu.add("Details", pick("details"));
                if text("profileId").is_none() && self.has_options(id) {
                    menu.add("Options", message("openExtensionOptions", &[("id", id)]));
                }
                menu.line();
                menu.add("Remove…", pick("remove"));
            }
            "showHistoryRowMenu" => {
                let key = text("key").unwrap_or_default();
                let row =
                    |action| event("historyRowMenuAction", &[("key", key), ("action", action)]);
                menu.add("Open", row("open"));
                menu.add("Open in New Tab", row("openInNewTab"));
                let url = text("url").unwrap_or_default();
                menu.add("Copy URL", message("copyText", &[("text", url)]));
                menu.line();
                menu.add("Delete", row("delete"));
                if let Some(host) = text("host").filter(|host| !host.is_empty()) {
                    let title = say("Delete All from %@…").replace("%@", host);
                    menu.0.push(item(&title, row("deleteSite")));
                }
            }
            "showDownloadContextMenu" => {
                let id = payload.get("id").and_then(Value::as_i64);
                let row = id.and_then(|id| self.core().download(self.private_space(), id));
                if let Some(row) = row {
                    downloads::menu(&mut menu, &row);
                }
            }
            _ => {}
        }
        menu.0
    }

    /// Opens a context menu under the place the interface gives, and does what is chosen.
    pub(super) fn show_context_menu(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let items = self.context_menu(action, payload);
        if items.is_empty() {
            return Ok(());
        }
        let at = |key| payload.get(key).and_then(Value::as_f64).unwrap_or_default();
        let chosen = self
            .window
            .popup_menu(&items, at("x"), at("y") + at("height"))?;
        if let Some(command) = chosen {
            self.menu_command(&command);
        }
        Ok(())
    }

    fn tab_menu(&self, menu: &mut Menu, id: Id) {
        let core = self.core();
        if core.tab_space(self.id, id).is_none() {
            return;
        }
        let Some((section, tab, parent_split)) = core.with_tabs(|tabs| {
            let node = tabs.node(id).filter(|_| !tabs.locked(id))?;
            let split = tabs.split_of(id).map(|(folder, ..)| folder);
            Some((node.section, node.tab()?.clone(), split))
        }) else {
            return;
        };
        let key = format_id(id);
        let on = |action| message(action, &[("id", &key)]);
        let (url, home) = (tab.get(Field::Url), tab.get(Field::HomeUrl));
        let url = url.filter(|url| !url.is_empty());
        let web = tab.get(Field::Kind).is_none_or(|kind| kind == "web");
        let (pinned, marked) = (section == Section::Pinned, section == Section::Bookmarked);
        if section.saved() {
            let home_url = home.or(url).unwrap_or_default();
            menu.add(
                "Edit...",
                event("beginTabEdit", &[("id", &key), ("homeURL", home_url)]),
            );
            if home.is_some() && url.is_some() && home != url {
                menu.add("Back to Home Page", on("returnTabHome"));
            }
        }
        if !marked {
            let name = say("New Folder");
            let fields = format!(r#","name":{}"#, quoted(&name));
            menu.add(
                "Create Folder from Tab",
                with_ids("createFolder", &[id], &fields),
            );
            menu.submenu("Move to Folder", self.folders_menu(id));
        }
        if !tab.closed() {
            menu.submenu("Move to Space", self.move_to_space_menu(&[id]));
        }
        menu.line();
        if marked {
            menu.add("Unbookmark Tab", on("unbookmarkTab"));
        } else {
            menu.add("Bookmark Tab", on("bookmarkTab"));
        }
        if pinned {
            menu.add("Unpin Tab", on("unpinTab"));
        } else {
            menu.add("Pin Tab", on("pinTab"));
        }
        let active = self.active();
        if let Some(split) = parent_split {
            menu.add(
                "Separate Split View",
                message("separateSplit", &[("id", &format_id(split))]),
            );
        } else if !tab.closed() && !marked && active.is_some_and(|active| active != id) {
            let panes = core.with_tabs(|tabs| Some(tabs.split_of(active?)?.2.len()));
            menu.add(
                "Open in Split View",
                message("splitTab", &[("tabId", &key), ("side", "right")]),
            )
            .enabled(panes.unwrap_or_default() < MAX_PANES);
        }
        if web {
            let (title, action) = if core.sound(id).1 {
                ("Unmute Tab", "unmuteTab")
            } else {
                ("Mute Tab", "muteTab")
            };
            menu.add(title, on(action));
            menu.add("Never Sleep", on("toggleNeverSleep"))
                .checked(tab.flag(Field::NeverSleep));
        }
        if let Some(known) = self.until_done(Some(id)) {
            let command = message("keepAwakeUntilDone", &[("tabId", &key)]);
            menu.add("Keep Awake Until Done", command).checked(known);
        }
        menu.add("Copy URL", with_ids("copyLinks", &[id], ""))
            .enabled(url.is_some());
        menu.add("Duplicate Tab", on("duplicateTab"))
            .enabled(url.is_some());
        if !tab.closed() && !self.single_window() {
            menu.add("Move to New Window", on("moveTabToNewWindow"));
        }
        if let Some(host) = url.filter(|_| web).and_then(host_of) {
            let title = say("Show History for %@").replace("%@", &host);
            menu.0
                .push(item(&title, event("openHistory", &[("host", &host)])));
        }
        menu.line();
        match section {
            Section::Bookmarked if tab.closed() => menu.add("Remove Bookmark", on("unbookmarkTab")),
            Section::Pinned if tab.closed() => menu.add("Remove Pinned Tab", on("unpinTab")),
            _ => menu.add("Close Tab", on("closeTab")),
        };
        menu.add("Close Other Tabs", on("closeOtherTabs"))
            .enabled(!self.others(id).is_empty());
    }

    /// The same actions as one tab's, on every open tab selected.
    fn selection_menu(&self, menu: &mut Menu, selected: &[Id]) {
        let core = self.core();
        let space = self.space();
        let (open, loose, unmarked) = core.with_tabs(|tabs| {
            let of = |keep: &dyn Fn(&Node) -> bool| -> Vec<Id> {
                let ids = selected.iter().copied();
                let mine = |node: &Node| Some(node.space) == space && node.open_tab() && keep(node);
                ids.filter(|&id| !tabs.locked(id) && tabs.node(id).is_some_and(mine))
                    .collect()
            };
            (
                of(&|_| true),
                of(&|node| node.section != Section::Pinned),
                of(&|node| node.section != Section::Bookmarked),
            )
        });
        if open.len() < 2 {
            return;
        }
        for (title, action, ids) in [
            ("Pin %d Tabs", "pinTab", &loose),
            ("Bookmark %d Tabs", "bookmarkTab", &unmarked),
        ] {
            if !ids.is_empty() {
                let title = say_count(title, ids.len());
                menu.0.push(item(&title, each(ids, action, "id")));
            }
        }
        menu.add("Copy All URLs", with_ids("copyLinks", &open, ""));
        menu.submenu("Move Tabs to Space", self.move_to_space_menu(&open));
        menu.line();
        let title = say_count("Close %d Tabs", open.len());
        menu.0.push(item(&title, with_ids("closeTabs", &open, "")));
    }

    fn folder_menu(&self, menu: &mut Menu, id: Id) {
        if self.conversation_menu(menu, id) {
            return;
        }
        let core = self.core();
        let space = self.space();
        let Some((folder, nests, held)) = core.with_tabs(|tabs| {
            let node = tabs.node(id).filter(|node| Some(node.space) == space)?;
            let folder = node.folder()?.clone();
            Some((folder, tabs.nests(id), folder_tabs(tabs, id)))
        }) else {
            return;
        };
        let key = format_id(id);
        let on = |action| message(action, &[("id", &key)]);
        let copy = with_ids("copyLinks", &held, "");
        if let Some(layout) = &folder.split {
            let stacked = matches!(layout, Layout::Split { vertical: true, .. });
            let title = if stacked {
                "Arrange Side by Side"
            } else {
                "Arrange Top and Bottom"
            };
            menu.add(title, on("turnSplit"));
            menu.add("Separate Split View", on("separateSplit"));
            menu.add("Copy All URLs", copy);
            return;
        }
        // Every other item would reveal or release its tabs.
        if folder.lock.is_some() && !folder.unlocked {
            menu.add(
                "Unlock Folder…",
                event("beginFolderUnlock", &[("id", &key)]),
            );
            return;
        }
        let collapsed = folder.collapsed;
        let title = if collapsed {
            "Open Folder"
        } else {
            "Close Folder"
        };
        let toggle = format!(
            r#"{{"action":"setTabFolderCollapsed","payload":{{"id":"{key}","collapsed":{}}}}}"#,
            !collapsed
        );
        menu.add(title, toggle);
        menu.add("Edit Folder", event("editTabFolder", &[("id", &key)]));
        if nests {
            let name = say("New Folder");
            menu.add(
                "New Folder",
                message("createFolder", &[("parentId", &key), ("name", &name)]),
            );
        }
        menu.add("Copy All URLs", copy).enabled(!held.is_empty());
        menu.line();
        if folder.lock.is_some() {
            menu.add("Change Password…", on("changeTabFolderPassword"));
            menu.add("Remove Lock", on("removeTabFolderLock"));
        } else {
            menu.add("Lock Folder…", on("beginTabFolderLockSetup"));
        }
        menu.line();
        menu.add("Delete Folder", on("deleteTabFolder"));
    }

    fn stack_menu(&self, menu: &mut Menu, ids: &[Id], host: &str, name: &str) {
        let fields = format!(r#","name":{}"#, quoted(name));
        menu.add(
            "Move Stack to New Folder",
            with_ids("createFolder", ids, &fields),
        );
        menu.submenu("Move Stack to Space", self.move_to_space_menu(ids));
        menu.add("Copy All URLs", with_ids("copyLinks", ids, ""));
        menu.line();
        let title = say("Don't Stack %@").replace("%@", host);
        menu.0.push(item(&title, list_event("neverStack", host)));
        menu.line();
        menu.add("Close Stack", with_ids("closeTabs", ids, ""));
    }

    /// How the open tabs are laid out, and a sort that runs once.
    fn list_menu(&self, menu: &mut Menu, space: Id) {
        let settings = &self.core().settings;
        let is = |key: &str, value: &str| settings.get(key, |known| known == Some(value));
        menu.add("Stack Tabs by Site", list_event("toggleStackTabs", ""))
            .checked(!is("sidebarStackTabs", "false"));
        menu.add("Group by Type", list_event("toggleGroupByType", ""))
            .checked(is("sidebarGroupByType", "true"));
        menu.add("Group by Project", list_event("toggleGroupByProject", ""))
            .checked(is("sidebarGroupByProject", "true"));
        let mut never = Menu::default();
        settings.get("sidebarNeverStack", |hosts| {
            for host in hosts
                .unwrap_or_default()
                .split(',')
                .filter(|host| !host.is_empty())
            {
                never.0.push(item(host, list_event("stackAgain", host)));
                never.checked(true);
            }
        });
        if !never.0.is_empty() {
            never.line();
            never.add("Stack Every Site Again", list_event("stackEverySite", ""));
        }
        menu.submenu("Never Stack", never.0);
        menu.line();
        let space = format_id(space);
        for (title, by) in [("Sort by Site", "site"), ("Sort by Title", "title")] {
            menu.add(
                title,
                message("sortTabs", &[("spaceId", &space), ("by", by)]),
            );
        }
    }

    fn sidebar_menu(&self, menu: &mut Menu, space: Id) {
        let key = format_id(space);
        // A menu on another space's sidebar goes there first.
        let there = |command: String| {
            if self.space() == Some(space) {
                command
            } else {
                format!("{}\n{command}", message("switchSpace", &[("id", &key)]))
            }
        };
        menu.add("New Tab", there(message("newTab", &[])));
        let name = say("New Folder");
        menu.add(
            "Create Folder",
            there(message("createFolder", &[("name", &name)])),
        );
        let position = ui::layout(&self.core().settings).0;
        let mut positions = Menu::default();
        for (title, edge) in [
            ("Left", "left"),
            ("Right", "right"),
            ("Top", "top"),
            ("Bottom", "bottom"),
        ] {
            let set = message("setSetting", &[("key", "tabPosition"), ("value", edge)]);
            positions.add(title, set).checked(position == edge);
        }
        menu.submenu("Tab Position", positions.0);
        self.list_menu(menu, space);
        menu.line();
        menu.add("Edit Space", event("openSpaceEditor", &[("id", &key)]));
        menu.add("New Space", event("openAddSpaceEditor", &[]));
        if self.app.profiles.home.other_space(space).is_some() {
            menu.add("Delete Space…", message("askDeleteSpace", &[("id", &key)]));
        }
        menu.line();
        let loose = self.core().with_tabs(|tabs| {
            let space = tabs.space(space);
            space.is_some_and(|space| !space.roots(Section::Unpinned).is_empty())
        });
        menu.add(
            "Clear Unpinned Tabs",
            there(message("clearUnpinnedTabs", &[])),
        )
        .enabled(loose);
        menu.add("Restore Closed Tab", message("restoreClosedTab", &[]))
            .enabled(!self.core().closed_entries(self.id).is_empty());
    }
}

fn list_event(action: &str, host: &str) -> String {
    event("tabListMenuAction", &[("action", action), ("host", host)])
}

fn quoted(text: &str) -> String {
    let mut out = Vec::new();
    json::string(&mut out, text);
    String::from_utf8(out).unwrap_or_default()
}
