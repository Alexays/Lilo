//! What the menus and shortcuts do to the window's tabs and spaces, and what the menus show of them.
use super::{Host, Id, Result, Value, json, parse_id, shortcuts::Held, spelling, words::say};
use lilo_core::{
    chrome,
    handler::{
        tabs::{format_id, ids},
        ui,
    },
    outside::outside,
    page,
};
use lilo_store::{
    app::IndexedSpace,
    tabs::{Field, MAX_PANES, Node, Section, Tabs},
};
use std::{cell::RefCell, io::Write as _, time::SystemTime};
use stitch_sdk::window::{ItemState, MenuAction, MenuItem};

/// Rows the switcher lists: its panel shows about ten and scrolls through the rest.
const SWITCHER_ROWS: usize = 20;
const RECENT: usize = 100;
/// Pages the History menu lists.
const VISITED: usize = 12;
/// Characters of a title in a menu.
const TITLE: usize = 60;

/// The tabs the window showed, the last first, with when it left each.
#[derive(Default)]
pub(super) struct Recent(RefCell<Vec<(Id, i64)>>);

pub(super) fn now() -> i64 {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    since.map_or(0, |since| {
        i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
    })
}

impl Recent {
    pub fn note(&self, id: Id) {
        let mut tabs = self.0.borrow_mut();
        if tabs.first().is_some_and(|&(first, _)| first == id) {
            return;
        }
        let now = now();
        if let Some(left) = tabs.first_mut() {
            left.1 = now;
        }
        tabs.retain(|&(known, _)| known != id);
        tabs.insert(0, (id, now));
        tabs.truncate(RECENT);
    }

    /// A tab opened in the background is the next one the switcher goes to.
    pub fn note_background(&self, id: Id) {
        let mut tabs = self.0.borrow_mut();
        let at = tabs.len().min(1);
        tabs.insert(at, (id, 0));
        tabs.truncate(RECENT);
    }
}

/// The open tabs of `space` one can go to, in the sidebar's order.
pub(super) fn open_tabs(tabs: &Tabs, space: Id) -> Vec<Id> {
    let mut open = Vec::new();
    tabs.walk(space, |id, node, _| {
        if node.open_tab() && !tabs.locked(id) {
            open.push(id);
        }
    });
    open
}

fn neighbor<T: Copy + PartialEq>(list: &[T], current: T, forward: bool) -> Option<T> {
    let at = list.iter().position(|&known| known == current)?;
    let step = if forward { 1 } else { list.len() - 1 };
    Some(list[(at + step) % list.len()]).filter(|&next| next != current)
}

/// `{"action":action,"payload":{...}}`, each value a string.
pub(super) fn message(action: &str, payload: &[(&str, &str)]) -> String {
    let mut out = Vec::from(*br#"{"action":"#);
    json::string(&mut out, action);
    out.extend_from_slice(br#","payload":{"#);
    for (at, (key, value)) in payload.iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        json::string(&mut out, key);
        out.push(b':');
        json::string(&mut out, value);
    }
    out.extend_from_slice(b"}}");
    String::from_utf8(out).unwrap_or_default()
}

pub(super) fn item(title: &str, command: String) -> MenuItem {
    let mut shown: String = title.chars().take(TITLE).collect();
    if shown.len() < title.len() {
        shown.pop();
        shown.push('\u{2026}');
    }
    MenuItem::new(&shown, MenuAction::Command(command), None)
}

/// Clipboard items of `text` alone.
pub(super) fn plain(text: &str) -> [(String, Vec<u8>, String); 1] {
    [("text/plain".into(), text.into(), String::new())]
}

/// An item that only tells `title`.
pub(super) fn placeholder(title: &str) -> MenuItem {
    MenuItem::Item {
        title: say(title),
        action: MenuAction::Command(String::new()),
        shortcut: None,
        enabled: false,
        checked: false,
        hidden: false,
        icon: None,
        tooltip: None,
        alternate: false,
    }
}

impl Host {
    /// Runs an action of the menus; false for a command that is not one.
    pub(super) fn tab_action(&self, action: &str, payload: &Value<'_>) -> Result<bool> {
        let digit = action
            .strip_prefix("tab.select")
            .or_else(|| action.strip_prefix("space.select"));
        if let Some(n) = digit.and_then(|n| n.parse::<usize>().ok()) {
            if action.starts_with("tab") {
                let tabs = self.open_tabs();
                let id = if n == 9 { tabs.last() } else { tabs.get(n - 1) };
                id.map_or(Ok(()), |&id| self.select(id))?;
            } else if let Some(&id) = self.spaces().get(n - 1) {
                self.go_to_space(id)?;
            }
            return Ok(true);
        }
        match action {
            "newTab" if self.blank_tab().is_some() => self.ask(br#"{"event":"toggleNewTab"}"#)?,
            // The command bar makes the tab once it has something to open.
            "newTab" => self.ask(br#"{"event":"openCommandBar","createOnSubmit":true}"#)?,
            "showArchivedTabs" => self.ask(br#"{"event":"openCommandBar","prefill":"<"}"#)?,
            "openSettings"
            | "openShortcuts"
            | "openHistory"
            | "openDownloads"
            | "openAddSpaceEditor"
            | "openClearBrowsingData"
            | "openExtensions" => {
                self.ask(format!(r#"{{"event":"{action}"}}"#).as_bytes())?;
            }
            "editSpace" => {
                if let Some(id) = self.space() {
                    let id = format_id(id);
                    self.ask(format!(r#"{{"event":"openSpaceEditor","id":"{id}"}}"#).as_bytes())?;
                }
            }
            "newPrivateSpace" => self.new_private_space()?,
            "nextSpace" | "previousSpace" => {
                let next = self
                    .space()
                    .and_then(|current| neighbor(&self.spaces(), current, action == "nextSpace"));
                next.map_or(Ok(()), |id| self.go_to_space(id))?;
            }
            "nextTab" | "previousTab" => {
                let next = self
                    .active()
                    .and_then(|active| neighbor(&self.open_tabs(), active, action == "nextTab"));
                next.map_or(Ok(()), |id| self.select(id))?;
            }
            "recentNext" | "recentPrevious" => self.open_switcher(action == "recentPrevious"),
            "closeOtherTabs" => {
                let id = payload.get("id").and_then(Value::as_str).and_then(parse_id);
                if let Some(kept) = id.or_else(|| self.active()) {
                    // Closing the active tab first would show, and load, one of those that close next.
                    let others = self.others(kept);
                    if self.active().is_some_and(|active| others.contains(&active)) {
                        self.select(kept)?;
                    }
                    self.close_tabs(others)?;
                }
            }
            "bookmarkPage" => {
                let marked = self.section() == Some(Section::Bookmarked);
                let action = if marked {
                    "unbookmarkTab"
                } else {
                    "bookmarkTab"
                };
                self.saved_tab(action, self.active(), "")?;
            }
            "moveToNewWindow" => {
                if let Some(id) = self.active() {
                    self.move_to_new_window(id, payload)?;
                }
            }
            "closeSplitPane" => {
                if let Some(id) = self.active() {
                    let id = Value::String(format_id(id).into());
                    self.command("unsplitTab", &Value::Object(vec![("tabId".into(), id)]))?;
                }
            }
            "copyPageLink" => self.copy_page_link(),
            "copyText" => {
                let text = payload.get("text").and_then(Value::as_str);
                outside().copy(&plain(text.unwrap_or_default()))?;
            }
            "copyLinks" => self.copy_links(&ids(payload, "ids")),
            "createFolder" => self.create_folder(payload)?,
            "separateSplit" | "turnSplit" | "toggleNeverSleep" => {
                let id = payload.get("id").and_then(Value::as_str).and_then(parse_id);
                if let Some(id) = id.filter(|&id| self.owns(id)) {
                    self.core().edit_tabs(|tabs, now| match action {
                        "separateSplit"
                            if tabs
                                .node(id)
                                .and_then(Node::folder)
                                .is_some_and(|f| f.split.is_some()) =>
                        {
                            tabs.delete_folder(id, false, now)
                        }
                        "turnSplit" => tabs.turn_split(id),
                        "toggleNeverSleep" => {
                            let tab = tabs.node(id).and_then(Node::tab);
                            let on = tab.is_some_and(|tab| tab.flag(Field::NeverSleep));
                            tabs.set_never_sleep(id, !on)
                        }
                        _ => Ok(()),
                    })?;
                }
            }
            "sortTabs" => {
                let text = |key| payload.get(key).and_then(Value::as_str);
                let space = text("spaceId").and_then(parse_id);
                if let Some(space) = space.filter(|&space| self.space() == Some(space)) {
                    self.core().sort_tabs(space, text("by") == Some("site"))?;
                }
            }
            "askDeleteSpace" => self.ask_delete_space(payload)?,
            "reopenClosed" => {
                let entry = payload.get("entry").and_then(Value::as_str);
                self.reopen(entry.and_then(|entry| entry.parse().ok()))?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Sends the interface an event that opens something to type in.
    pub(super) fn ask(&self, event: &[u8]) -> Result<()> {
        self.window.focus();
        self.window.focus_embedded(self.child, "")?;
        chrome::send(self.id, event);
        Ok(())
    }

    /// Whether a tab or folder of the window's space can change.
    fn owns(&self, id: Id) -> bool {
        let space = self.space();
        self.core().with_tabs(|tabs| {
            let node = tabs.node(id).filter(|_| !tabs.locked(id));
            node.is_some_and(|node| Some(node.space) == space)
        })
    }

    /// The addresses of the tabs, one a line.
    fn copy_links(&self, ids: &[Id]) {
        let links = self.core().with_tabs(|tabs| {
            let url = |id: &Id| Some(tabs.node(*id)?.tab()?.get(Field::Url)?.to_owned());
            let links = ids.iter().filter_map(url).filter(|url| !url.is_empty());
            links.collect::<Vec<_>>().join("\n")
        });
        if links.is_empty() {
            return;
        }
        let copied = outside().copy(&plain(&links)).is_ok();
        let event = if copied { "urlCopied" } else { "urlCopyFailed" };
        chrome::send(self.id, format!(r#"{{"event":"{event}"}}"#).as_bytes());
    }

    /// A folder inside `parentId`, whose name the interface then edits, or around `ids`, in the first one's place.
    fn create_folder(&self, payload: &Value<'_>) -> Result<()> {
        let text = |key| payload.get(key).and_then(Value::as_str);
        let parent = text("parentId").and_then(parse_id);
        let name = text("name").unwrap_or_default();
        let ids = ids(payload, "ids");
        let made = self.core().new_folder(self.id, name, parent, &ids)?;
        if let Some(id) = made.filter(|_| parent.is_some()) {
            let id = format_id(id);
            self.ask(format!(r#"{{"event":"editTabFolder","id":"{id}"}}"#).as_bytes())?;
        }
        Ok(())
    }

    fn ask_delete_space(&self, payload: &Value<'_>) -> Result<()> {
        let id = payload.get("id").and_then(Value::as_str).and_then(parse_id);
        let index = self.app.profiles.home.index();
        let Some(space) = id.and_then(|id| index.space(id)) else {
            return Ok(());
        };
        let title = say("Delete %@?").replace("%@", &space.props.name);
        drop(index);
        let text = say("The space and all its tabs are deleted permanently.");
        if outside().confirm(&title, &text, &say("Delete"), &say("Cancel"))? {
            self.change_space("deleteSpace", payload)?;
        }
        Ok(())
    }

    pub(super) fn select(&self, id: Id) -> Result<()> {
        if self.core().switch_tab(self.id, id)? || self.panes.waits_for(id) {
            self.claim()?;
            self.show()?;
        }
        Ok(())
    }

    pub(super) fn reopen(&self, entry: Option<u64>) -> Result<()> {
        use super::Reopened;
        match self.core().restore_closed(self.id, entry)? {
            Some(Reopened::Tab) => self.show(),
            Some(Reopened::Window(opening)) => self.app.open_window(opening, None),
            None => Ok(()),
        }
    }

    fn open_tabs(&self) -> Vec<Id> {
        let space = self.space();
        self.core()
            .with_tabs(|tabs| space.map_or_else(Vec::new, |space| open_tabs(tabs, space)))
    }

    /// The tabs closing all but `id` closes.
    pub(super) fn others(&self, id: Id) -> Vec<Id> {
        let mut open = self.open_tabs();
        self.core().with_tabs(|tabs| {
            let loose = |tab: Id| {
                tabs.node(tab)
                    .is_some_and(|n| n.section == Section::Unpinned)
            };
            open.retain(|&tab| tab != id && loose(tab));
        });
        open
    }

    fn section(&self) -> Option<Section> {
        let active = self.active()?;
        self.core()
            .with_tabs(|tabs| tabs.node(active).map(|node| node.section))
    }

    /// Every profile's spaces in their order: id, title in a menu, whether private.
    fn listed_spaces(&self) -> Vec<(Id, String, bool)> {
        let index = self.app.profiles.home.index();
        let title = |space: &IndexedSpace| format!("{}  {}", space.props.icon, space.props.name);
        let listed = index.spaces().iter();
        let listed = listed.map(|space| (space.id, title(space), space.props.private));
        let listed = listed.collect();
        drop(index);
        listed
    }

    fn spaces(&self) -> Vec<Id> {
        let spaces = self.listed_spaces().into_iter();
        spaces.map(|(id, ..)| id).collect()
    }

    pub(super) fn go_to_space(&self, id: Id) -> Result<()> {
        let id = Value::String(format_id(id).into());
        self.change_space("switchSpace", &Value::Object(vec![("id".into(), id)]))
    }

    /// A blank tab in the private space there is, or in a new one.
    pub(super) fn new_private_space(&self) -> Result<()> {
        self.window.focus();
        let known = self
            .spaces()
            .into_iter()
            .find(|&id| self.app.profiles.owns(id));
        if let Some(id) = known {
            self.go_to_space(id)?;
        } else {
            let name = say("Private");
            let payload = [("name", &*name), ("icon", "🔒"), ("color", "#3f4656")];
            let mut payload: Vec<_> = payload
                .map(|(key, value)| (key.into(), Value::String(value.into())))
                .into();
            payload.push(("isPrivate".into(), Value::Bool(true)));
            self.change_space("createSpace", &Value::Object(payload))?;
        }
        if self.private_space().is_some() {
            self.new_tab("", false)?;
        }
        Ok(())
    }

    /// The switcher's rows: the window's tab, those it showed before, then its space's others by last use and place.
    fn recent_rows(&self) -> (Vec<u8>, usize) {
        let (mut out, mut count) = (Vec::from(*b"["), 0);
        let Some(space) = self.space() else {
            return (out, count);
        };
        let active = self.active();
        let mut ids: Vec<(Id, i64)> = active.map(|id| (id, 0)).into_iter().collect();
        ids.extend(self.recent.0.borrow().iter());
        self.core().with_tabs(|tabs| {
            if let Some(space) = tabs.space(space) {
                ids.extend(space.history().map(|&id| (id, 0)));
            }
            ids.extend(open_tabs(tabs, space).into_iter().map(|id| (id, 0)));
        });
        let from = (space, self.private_space().is_some());
        let profiles = self.app.profiles.opened();
        let mut seen = std::collections::HashSet::new();
        for (id, left_at) in ids {
            if count == SWITCHER_ROWS || !seen.insert(id) {
                continue;
            }
            let start = out.len();
            if count > 0 {
                out.push(b',');
            }
            let listed = |p: &std::rc::Rc<super::profiles::Profile>| {
                p.core.recent_tab(&mut out, from, active, id, left_at)
            };
            if profiles.iter().any(listed) {
                count += 1;
            } else {
                out.truncate(start);
            }
        }
        out.push(b']');
        (out, count)
    }

    /// Opens the switcher on the previous tab, or on the oldest going backwards, for as long as the keys are held.
    fn open_switcher(&self, backwards: bool) {
        let (rows, count) = self.recent_rows();
        if count < 2 {
            return;
        }
        let mut out = Vec::from(*br#"{"event":"tabSwitcherOpened","tabs":"#);
        out.extend_from_slice(&rows);
        let selected = if backwards { count - 1 } else { 1 };
        let _ = write!(out, r#","selected":{selected}}}"#);
        chrome::send(self.id, &out);
        let window = self.id;
        self.app.hold_switcher(move |held| {
            let event = match held {
                Held::Move(by) => format!(r#"{{"event":"tabSwitcherMoved","by":{by}}}"#),
                Held::End(commit) => {
                    format!(r#"{{"event":"tabSwitcherClosed","commit":{commit}}}"#)
                }
            };
            chrome::send(window, event.as_bytes());
        });
    }

    /// Shows a tab of any space, of any open profile, as the switcher and links to a tab do.
    pub(super) fn go_to_tab(&self, id: Id) -> Result<()> {
        if self.core().tab_space(self.id, id).is_some() {
            return self.select(id);
        }
        if self.private_space().is_some() {
            return Ok(());
        }
        for profile in self.app.profiles.opened() {
            let space = profile
                .core
                .with_tabs(|tabs| Some(tabs.node(id).filter(|n| n.open_tab())?.space));
            let Some(space) = space.filter(|&space| !self.app.profiles.owns(space)) else {
                continue;
            };
            // Selected before the space shows, so that the space's own tab never loads.
            if profile.core.select_tab(self.id, id)?.is_some() {
                self.go_to_space(space)?;
                self.claim()?;
                self.show()?;
            }
            break;
        }
        Ok(())
    }

    /// A menu item's state as its menu opens; the others can always be chosen.
    pub(super) fn item_state(&self, command: &str) -> Option<ItemState> {
        let settings = &self.app.profiles.home.settings;
        let view = || self.navigation_target().and_then(|view| view.state().ok());
        let active = self.active();
        let core = self.core();
        let panes = || {
            let split = |tabs: &Tabs| tabs.split_of(active?).map(|(_, _, panes)| panes.len());
            core.with_tabs(split).unwrap_or_default()
        };
        let mut checked = false;
        let mut title = None;
        let mut toggle = |on: bool, hide, show| title = Some(say(if on { hide } else { show }));
        let enabled = match command {
            "closeTab" => active.is_some() || self.shell_open.get() || self.peek.view().is_some(),
            "openPeek" => self.peek.view().is_some(),
            "askAgent" => self.agents_enabled(),
            "goBack" => view().is_some_and(|state| state.history_index() > 0),
            "goForward" => view().is_some_and(|state| {
                (state.history_index() as usize) + 1 < state.history_entries().len()
            }),
            "stopLoading" => view().is_some_and(|state| state.loading()),
            "reload" | "reloadWithoutCache" => self.navigation_target().is_some(),
            "zoomIn" | "zoomOut" | "zoomReset" | "showFindBar" | "findNext" | "findPrevious" => {
                self.navigation_target().is_some() || self.own_page()
            }
            "checkForUpdates" => self.app.package.installed.is_some(),
            "showChanges" => self.in_repository(),
            "showNextWaitingTerminal" => self.terminals_wait(),
            "keepAwakeUntilDone" => {
                let known = self.until_done(None);
                checked = known == Some(true);
                known.is_some()
            }
            "copyPageURL" | "copyPageLink" | "duplicateActiveTab" => {
                active.and_then(page::view).is_some()
            }
            "nextTab" | "previousTab" => self.open_tabs().len() > 1,
            "nextSpace" | "previousSpace" => self.spaces().len() > 1,
            "closeOtherTabs" => active.is_some_and(|id| !self.others(id).is_empty()),
            "restoreClosedTab" => !core.closed_entries(self.id).is_empty(),
            "toggleSidebar" => {
                toggle(
                    ui::sidebar_visible(settings),
                    "Hide Sidebar",
                    "Show Sidebar",
                );
                !self.controls.locked.get()
            }
            "toggleToolbar" => {
                toggle(
                    ui::toolbar_visible(settings),
                    "Hide Toolbar",
                    "Show Toolbar",
                );
                ui::toolbar_hides(settings)
            }
            "togglePinActiveTab" => {
                let pinned = self.section() == Some(Section::Pinned);
                toggle(pinned, "Unpin Tab", "Pin Tab");
                active.is_some()
            }
            "bookmarkPage" => {
                checked = self.section() == Some(Section::Bookmarked);
                active.is_some()
            }
            "togglePerfRecording" => {
                let recording = self.app.usage.recording().is_some();
                toggle(
                    recording,
                    "Stop Performance Recording",
                    "Record Performance Session",
                );
                true
            }
            "toggleMute" => {
                let muted = active.is_some_and(|id| core.sound(id).1);
                toggle(muted, "Unmute Tab", "Mute Tab");
                active.is_some()
            }
            "moveToNewWindow" => active.is_some() && !self.single_window(),
            "newSplitView" | "newTerminalBeside" | "newTerminalBelow" => {
                active.is_some() && panes() < MAX_PANES
            }
            "closeSplitView" | r#"{"action":"closeSplitView"}"# | "closeSplitPane" => panes() > 0,
            "movePaneLeft" | "movePaneRight" | "movePaneUp" | "movePaneDown" => {
                title = Some(say(match command {
                    "movePaneLeft" => "Left",
                    "movePaneRight" => "Right",
                    "movePaneUp" => "Top",
                    _ => "Bottom",
                }));
                core.pane_beside(self.id, command).is_some()
            }
            "reportBrokenPage" => self.reportable().is_some(),
            "editSpace" => self.private_space().is_none(),
            _ => {
                let Some(on) = spelling::on(command) else {
                    return self.tool_state(command);
                };
                checked = on;
                true
            }
        };
        Some(ItemState {
            enabled,
            checked,
            title,
        })
    }

    /// The items of a menu filled as it opens.
    pub(super) fn fill(&self, menu: &str) -> Vec<MenuItem> {
        match menu {
            "spaces" => self.spaces_menu(),
            "extensions" => self.extensions_menu(),
            "terminals" => or_placeholder(self.terminals_menu(), "No Terminals"),
            "recentlyClosed" => {
                let entries = self.core().closed_entries(self.id);
                let entries = entries.iter().map(|(entry, title)| {
                    item(
                        title,
                        message("reopenClosed", &[("entry", &entry.to_string())]),
                    )
                });
                or_placeholder(entries.collect(), "No Closed Tabs")
            }
            "recentlyVisited" => {
                let pages = self.core().recent_pages(VISITED);
                let pages = pages.iter().map(|(title, url)| {
                    let title = if title.trim().is_empty() { url } else { title };
                    item(title, message("navigate", &[("url", url)]))
                });
                or_placeholder(pages.collect(), "No History")
            }
            "moveToFolder" => {
                let folders = self.active().map(|id| self.folders_menu(id));
                or_placeholder(folders.unwrap_or_default(), "No Folders")
            }
            "moveToSpace" => {
                let spaces = self.active().map(|id| self.move_to_space_menu(&[id]));
                or_placeholder(spaces.unwrap_or_default(), "No Other Spaces")
            }
            _ => Vec::new(),
        }
    }

    fn spaces_menu(&self) -> Vec<MenuItem> {
        use super::menus::{SPACES, items};
        let shortcuts = self.app.shortcuts.borrow();
        let mut menu = items(SPACES[0], &shortcuts, &mut Vec::new());
        menu.push(MenuItem::Separator);
        let current = self.space();
        for (at, (space, title, _)) in self.listed_spaces().into_iter().enumerate() {
            let id = format_id(space);
            let mut entry = item(&title, message("switchSpace", &[("id", &id)]));
            if let MenuItem::Item {
                checked, shortcut, ..
            } = &mut entry
            {
                *checked = Some(space) == current;
                *shortcut = shortcuts.first(&format!("space.select{}", at + 1));
            }
            menu.push(entry);
        }
        menu.push(MenuItem::Separator);
        menu.extend(items(SPACES[1], &shortcuts, &mut Vec::new()));
        menu
    }

    /// Moving into a pinned folder pins the tab, as a drop there does.
    pub(super) fn folders_menu(&self, tab: Id) -> Vec<MenuItem> {
        let Some(space) = self.space() else {
            return Vec::new();
        };
        let id = format_id(tab);
        let into = |section: Section, folder: Option<Id>, after: Option<Id>| {
            let field = |id: Option<Id>| {
                id.map_or_else(|| "null".into(), |id| format!(r#""{}""#, format_id(id)))
            };
            format!(
                r#"{{"action":"commitSidebarDrop","payload":{{"type":"insert","kind":"tab","id":"{id}","section":"{}","parentFolderId":{},"fallbackIndex":{},"insertAfterId":{}}}}}"#,
                section.name(),
                field(folder),
                u32::MAX,
                field(after),
            )
        };
        self.core().with_tabs(|tabs| {
            let mut menu = Vec::new();
            let Some(node) = tabs.node(tab).filter(|n| n.section != Section::Bookmarked) else {
                return menu;
            };
            let parent = node.parent;
            let folder = |id: Id| tabs.node(id).and_then(Node::folder);
            if parent.and_then(folder).is_some_and(|f| f.split.is_some()) {
                return menu;
            }
            tabs.walk(space, |id, node, _| {
                let Some(folder) = node.folder() else { return };
                let closed = folder.lock.is_some() && !folder.unlocked;
                if folder.split.is_some() || folder.agent_owned || closed {
                    return;
                }
                let above = |id: &Id| tabs.node(*id).and_then(|node| node.parent);
                let depth = std::iter::successors(node.parent, above).count();
                let title = format!("{}{}", "   ".repeat(depth), folder.name);
                let mut entry = item(&title, into(node.section, Some(id), None));
                if let MenuItem::Item {
                    enabled, checked, ..
                } = &mut entry
                    && parent == Some(id)
                {
                    (*enabled, *checked) = (false, true);
                }
                menu.push(entry);
            });
            if let Some((parent, node)) = parent.and_then(|id| Some((id, tabs.node(id)?))) {
                menu.push(MenuItem::Separator);
                let out = into(node.section, node.parent, Some(parent));
                menu.push(item(&say("Remove from Folder"), out));
            }
            menu
        })
    }

    pub(super) fn move_to_space_menu(&self, tabs: &[Id]) -> Vec<MenuItem> {
        let Some(current) = self.space() else {
            return Vec::new();
        };
        // A bookmark would close with a private space, whose tabs never leave it either.
        if self.private_space().is_some() {
            return Vec::new();
        }
        let others = self.listed_spaces().into_iter();
        others
            .filter(|&(space, _, private)| space != current && !private)
            .map(|(space, title, _)| {
                let space = format_id(space);
                let moves = tabs.iter().map(|&tab| {
                    let payload = [("tabId", &*format_id(tab)), ("spaceId", &*space)];
                    message("moveTabToSpace", &payload)
                });
                item(&title, moves.collect::<Vec<_>>().join("\n"))
            })
            .collect()
    }

    /// The page as a Markdown link, its title as the text.
    fn copy_page_link(&self) {
        let state = self.selected_state().unwrap_or_default();
        let link = state.as_ref().map(|state| {
            let title = state.title().trim();
            let title = if title.is_empty() { state.url() } else { title };
            let title = title.replace('[', "\\[").replace(']', "\\]");
            format!("[{title}]({})", state.url())
        });
        self.copy(
            state.as_ref().map(stitch_sdk::PageState::url),
            link.as_deref(),
        );
    }
}

fn or_placeholder(items: Vec<MenuItem>, empty: &str) -> Vec<MenuItem> {
    if items.is_empty() {
        vec![placeholder(empty)]
    } else {
        items
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbors_wrap_and_a_lone_one_has_none() {
        assert_eq!(neighbor(&[1, 2, 3], 3, true), Some(1));
        assert_eq!(neighbor(&[1, 2, 3], 1, false), Some(3));
        assert_eq!(neighbor(&[1], 1, true), None);
        assert_eq!(neighbor(&[1, 2], 5, true), None);
    }

    #[test]
    fn an_empty_menu_says_so_in_one_item_that_does_nothing() {
        let shown = or_placeholder(Vec::new(), "No History");
        let [MenuItem::Item { title, enabled, .. }] = shown.as_slice() else {
            panic!("{shown:?}");
        };
        assert_eq!((title.as_str(), *enabled), ("No History", false));
        let page = item("Example", "navigate".into());
        assert_eq!(or_placeholder(vec![page.clone()], "No History"), [page]);
    }

    #[test]
    fn the_last_shown_tab_comes_first_and_a_background_one_next() {
        let recent = Recent::default();
        for id in [1, 2, 3, 1] {
            recent.note(id);
        }
        recent.note_background(9);
        let ids: Vec<Id> = recent.0.borrow().iter().map(|&(id, _)| id).collect();
        assert_eq!(ids, [1, 9, 3, 2]);
    }

    #[test]
    fn a_menu_message_quotes_what_it_carries() {
        let url = r#"https://example.com/?q="a""#;
        let text = message("navigate", &[("url", url)]);
        let parsed = json::parse(&text).unwrap();
        let payload = parsed.get("payload").unwrap();
        assert_eq!(payload.get("url").and_then(Value::as_str), Some(url));
        let long = "é".repeat(80);
        let MenuItem::Item { title, .. } = item(&long, String::new()) else {
            panic!("an item");
        };
        assert_eq!(title.chars().count(), TITLE);
    }
}
