//! The menu bar and the app's actions, from one table: Settings lists what the menus hold.
use super::{
    shortcuts::{Action, Shortcuts, spelled},
    words::say,
};
use stitch_sdk::window::{MenuAction, MenuItem, SubmenuRole};

#[cfg(test)]
mod tests;

/// What choosing an item does.
pub(super) enum Does {
    /// A command of the front window: its name, or its message as the interface would send it.
    Run(&'static str),
    Stock(MenuAction),
}

impl Does {
    fn action(&self) -> MenuAction {
        match self {
            Run(command) => MenuAction::Command((*command).to_owned()),
            Stock(action) => action.clone(),
        }
    }
}

pub(super) enum Entry {
    /// An action by its id, empty when it takes no shortcut, with its title and default keys.
    Item(&'static str, &'static str, &'static [&'static str], Does),
    /// An action with keys and no item.
    Keys(
        &'static str,
        &'static str,
        &'static [&'static str],
        &'static str,
    ),
    /// The nine actions of the digits: their ids' and commands' start, their title, the last one's, their modifier.
    Digits(&'static str, &'static str, &'static str, &'static str),
    Line,
    Menu(&'static str, SubmenuRole, &'static [Entry]),
    /// A menu whose items come as it opens (`Host::fill`).
    Filled(&'static str, &'static str),
    /// Entries only for who unlocked the developer tools.
    Developer(&'static [Entry]),
}
use Does::{Run, Stock};
use Entry::{Developer, Digits, Filled, Item, Keys, Line, Menu};
use SubmenuRole::{Help, Plain, Services, Window};

macro_rules! position {
    ($edge:literal) => {
        concat!(
            r#"{"action":"setSetting","payload":{"key":"tabPosition","value":""#,
            $edge,
            r#""}}"#
        )
    };
}

/// The Spaces menu's own items: the spaces come between the two parts.
pub(super) static SPACES: [&[Entry]; 2] = [
    &[
        Item("space.next", "Next Space", &["⌃⌘right"], Run("nextSpace")),
        Item(
            "space.previous",
            "Previous Space",
            &["⌃⌘left"],
            Run("previousSpace"),
        ),
    ],
    &[
        Item("space.new", "New Space…", &[], Run("openAddSpaceEditor")),
        Item("space.edit", "Edit Space…", &[], Run("editSpace")),
    ],
];

pub(super) static BAR: &[Entry] = &[
    Menu(
        "Lilo",
        Plain,
        &[
            Item("", "About Lilo", &[], Stock(MenuAction::About)),
            Item("", "Check for Updates…", &[], Run("checkForUpdates")),
            Line,
            Item("app.settings", "Settings…", &["⌘,"], Run("openSettings")),
            Line,
            Filled("Extensions", "extensions"),
            Menu("Services", Services, &[]),
            Line,
            Item("app.hide", "Hide Lilo", &["⌘h"], Stock(MenuAction::Hide)),
            Item(
                "app.hideOthers",
                "Hide Others",
                &["⌥⌘h"],
                Stock(MenuAction::HideOthers),
            ),
            Item("", "Show All", &[], Stock(MenuAction::ShowAll)),
            Line,
            Item("app.quit", "Quit Lilo", &["⌘q"], Stock(MenuAction::Quit)),
        ],
    ),
    Menu(
        "File",
        Plain,
        &[
            Item("tab.new", "New Tab", &["⌘t"], Run("newTab")),
            Item("window.new", "New Window", &["⌘n"], Run("newWindow")),
            Item(
                "littleWindow.new",
                "New Little Window",
                &["⌥⌘n"],
                Run("newLittleWindow"),
            ),
            Item(
                "space.newPrivate",
                "New Private Space",
                &["⇧⌘n"],
                Run("newPrivateSpace"),
            ),
            Line,
            Item(
                "terminal.newTab",
                "New Terminal Tab",
                &["⌃`"],
                Run("newTerminal"),
            ),
            Item(
                "terminal.newBeside",
                "New Terminal Beside",
                &["⌘d"],
                Run("newTerminalBeside"),
            ),
            Item(
                "terminal.newBelow",
                "New Terminal Below",
                &["⇧⌘d"],
                Run("newTerminalBelow"),
            ),
            Item("agents.ask", "Ask an Agent", &["⇧⌘a"], Run("askAgent")),
            Line,
            Item("location.open", "Open Location…", &["⌘l"], Run("address")),
            Item("file.open", "Open File…", &[], Run("openFile")),
            Item("page.openAsTab", "Open as Tab", &["⌘o"], Run("openPeek")),
            Line,
            Item("tab.close", "Close Tab", &["⌘w"], Run("closeTab")),
            Item(
                "tab.closeOthers",
                "Close Other Tabs",
                &["⌥⌘w"],
                Run("closeOtherTabs"),
            ),
            Item("window.close", "Close Window", &["⇧⌘w"], Run("closeWindow")),
            Line,
            Item("page.save", "Save Page As…", &["⌘s"], Run("savePageAs")),
            Item("page.share", "Share…", &[], Run("sharePage")),
            Item("page.qrCode", "Create QR Code…", &[], Run("showQRCode")),
            // Settings lists the full titles; the menu's come from `Host::tool_state`.
            Menu(
                "Take Screenshot",
                Plain,
                &[
                    Item(
                        "capture.area",
                        "Capture Selected Area",
                        &["⇧⌘2"],
                        Run(r#"{"action":"screenshotPage","payload":{"mode":"region"}}"#),
                    ),
                    Item(
                        "capture.visible",
                        "Capture Visible Area",
                        &[],
                        Run(r#"{"action":"screenshotPage","payload":{"mode":"viewport"}}"#),
                    ),
                    Item(
                        "capture.fullPage",
                        "Capture Full Page",
                        &[],
                        Run(r#"{"action":"screenshotPage","payload":{"mode":"full"}}"#),
                    ),
                ],
            ),
            Item("page.print", "Print…", &["⌘p"], Run("printPage")),
        ],
    ),
    Menu(
        "Edit",
        Plain,
        &[
            Item("edit.undo", "Undo", &["⌘z"], Stock(MenuAction::Undo)),
            Item("edit.redo", "Redo", &["⇧⌘z"], Stock(MenuAction::Redo)),
            Line,
            Item("edit.cut", "Cut", &["⌘x"], Stock(MenuAction::Cut)),
            Item("edit.copy", "Copy", &["⌘c"], Stock(MenuAction::Copy)),
            Item(
                "page.copyURL",
                "Copy Page URL",
                &["⇧⌘c"],
                Run("copyPageURL"),
            ),
            Item(
                "page.copyMarkdown",
                "Copy Page Link as Markdown",
                &["⌥⇧⌘c"],
                Run("copyPageLink"),
            ),
            Item("edit.paste", "Paste", &["⌘v"], Stock(MenuAction::Paste)),
            Item(
                "edit.pasteMatchStyle",
                "Paste and Match Style",
                &["⌥⇧⌘v", "⇧⌘v"],
                Stock(MenuAction::PasteAsPlainText),
            ),
            Item("", "Delete", &[], Stock(MenuAction::Delete)),
            Item(
                "edit.selectAll",
                "Select All",
                &["⌘a"],
                Stock(MenuAction::SelectAll),
            ),
            Line,
            Menu(
                "Find",
                Plain,
                &[
                    Item("find.show", "Find…", &["⌘f"], Run("showFindBar")),
                    Item("find.next", "Find Next", &["⌘g"], Run("findNext")),
                    Item(
                        "find.previous",
                        "Find Previous",
                        &["⇧⌘g"],
                        Run("findPrevious"),
                    ),
                    Item(
                        "find.useSelection",
                        "Use Selection for Find",
                        &["⌘e"],
                        Run("findSelection"),
                    ),
                ],
            ),
            Menu(
                "Spelling and Grammar",
                Plain,
                &[
                    Item(
                        "spelling.show",
                        "Show Spelling and Grammar",
                        &["⌘:"],
                        Stock(MenuAction::ShowSpelling),
                    ),
                    Item(
                        "spelling.check",
                        "Check Document Now",
                        &["⌘;"],
                        Stock(MenuAction::CheckSpelling),
                    ),
                    Line,
                    Item(
                        "",
                        "Check Spelling While Typing",
                        &[],
                        Run("checkSpellingWhileTyping"),
                    ),
                    Item("", "Check Grammar With Spelling", &[], Run("checkGrammar")),
                    Item(
                        "",
                        "Correct Spelling Automatically",
                        &[],
                        Run("correctSpelling"),
                    ),
                ],
            ),
            Menu(
                "Substitutions",
                Plain,
                &[
                    Item(
                        "",
                        "Show Substitutions",
                        &[],
                        Stock(MenuAction::ShowSubstitutions),
                    ),
                    Line,
                    Item("", "Smart Quotes", &[], Run("smartQuotes")),
                    Item("", "Smart Dashes", &[], Run("smartDashes")),
                    Item("", "Text Replacement", &[], Run("textReplacement")),
                ],
            ),
            Menu(
                "Transformations",
                Plain,
                &[
                    Item("", "Make Upper Case", &[], Stock(MenuAction::UpperCase)),
                    Item("", "Make Lower Case", &[], Stock(MenuAction::LowerCase)),
                    Item("", "Capitalize", &[], Stock(MenuAction::Capitalize)),
                ],
            ),
            Menu(
                "Speech",
                Plain,
                &[
                    Item("", "Start Speaking", &[], Stock(MenuAction::StartSpeaking)),
                    Item("", "Stop Speaking", &[], Stock(MenuAction::StopSpeaking)),
                ],
            ),
        ],
    ),
    Menu(
        "View",
        Plain,
        &[
            Item(
                "sidebar.toggle",
                "Toggle Sidebar",
                &["⇧⌘s"],
                Run("toggleSidebar"),
            ),
            Item(
                "toolbar.toggle",
                "Toggle Toolbar",
                &["⌥⌘t"],
                Run("toggleToolbar"),
            ),
            Keys(
                "tabs.positionLeft",
                "Move Tabs to the Left",
                &[],
                position!("left"),
            ),
            Keys(
                "tabs.positionRight",
                "Move Tabs to the Right",
                &[],
                position!("right"),
            ),
            Keys(
                "tabs.positionTop",
                "Move Tabs to the Top",
                &[],
                position!("top"),
            ),
            Keys(
                "tabs.positionBottom",
                "Move Tabs to the Bottom",
                &[],
                position!("bottom"),
            ),
            Item(
                "window.fullScreen",
                "Enter Full Screen",
                &["⌃⌘f"],
                Stock(MenuAction::ToggleFullscreen),
            ),
            Line,
            Item("page.reload", "Reload Page", &["⌘r"], Run("reload")),
            Item(
                "page.reloadFromOrigin",
                "Reload Without Cache",
                &["⇧⌘r"],
                Run("reloadWithoutCache"),
            ),
            Item("page.stop", "Stop", &["⌘."], Run("stopLoading")),
            Line,
            // "⌘+" is the plus key of layouts like German; US layouts type plus with Shift.
            Item("zoom.in", "Zoom In", &["⌘+", "⌘=", "⇧⌘="], Run("zoomIn")),
            Item("zoom.out", "Zoom Out", &["⌘-"], Run("zoomOut")),
            Item("zoom.reset", "Actual Size", &["⌘0"], Run("zoomReset")),
            Line,
            Item("page.reader", "Show Reader", &[], Run("toggleReader")),
            Item(
                "page.translate",
                "Translate Page",
                &[],
                Run("translatePage"),
            ),
            Item(
                "terminal.showChanges",
                "Show Changes",
                &["⌃⌘g"],
                Run("showChanges"),
            ),
        ],
    ),
    Menu(
        "History",
        Plain,
        &[
            Item("history.back", "Back", &["⌘["], Run("goBack")),
            Item("history.forward", "Forward", &["⌘]"], Run("goForward")),
            Line,
            Item(
                "tab.reopenClosed",
                "Reopen Last Closed Tab",
                &["⇧⌘t"],
                Run("restoreClosedTab"),
            ),
            Filled("Recently Closed", "recentlyClosed"),
            Item(
                "history.archivedTabs",
                "Archived Tabs…",
                &[],
                Run("showArchivedTabs"),
            ),
            Line,
            Filled("Recently Visited", "recentlyVisited"),
            Item(
                "history.show",
                "Show All History…",
                &["⌘y"],
                Run("openHistory"),
            ),
            Item(
                "history.clearBrowsingData",
                "Clear Browsing Data…",
                &["⇧⌘delete"],
                Run("openClearBrowsingData"),
            ),
        ],
    ),
    Filled("Spaces", "spaces"),
    Menu(
        "Tab",
        Plain,
        &[
            Item(
                "tab.previous",
                "Show Previous Tab",
                &["⇧⌘[", "⌥⌘left"],
                Run("previousTab"),
            ),
            Item(
                "tab.next",
                "Show Next Tab",
                &["⇧⌘]", "⌥⌘right"],
                Run("nextTab"),
            ),
            // After tab.next and tab.previous, so a combo the user gave those keeps the sidebar's order.
            Keys(
                "tab.recentNext",
                "Switch to Recent Tab",
                &["⌃tab"],
                "recentNext",
            ),
            Keys(
                "tab.recentPrevious",
                "Switch to Recent Tab Backwards",
                &["⌃⇧tab"],
                "recentPrevious",
            ),
            Menu(
                "Go to Tab",
                Plain,
                &[Digits("tab.select", "Tab %d", "Last Tab", "⌘")],
            ),
            Line,
            Item(
                "tab.duplicate",
                "Duplicate Tab",
                &[],
                Run("duplicateActiveTab"),
            ),
            Item("tab.mute", "Mute Tab", &["⇧⌘m"], Run("toggleMute")),
            Item("", "Keep Awake Until Done", &[], Run("keepAwakeUntilDone")),
            Item("tab.pin", "Pin Tab", &[], Run("togglePinActiveTab")),
            Item(
                "tab.bookmark",
                "Bookmark This Page",
                &[],
                Run("bookmarkPage"),
            ),
            Filled("Move to Folder", "moveToFolder"),
            Filled("Move to Space", "moveToSpace"),
            Item(
                "tab.moveToNewWindow",
                "Move to New Window",
                &[],
                Run("moveToNewWindow"),
            ),
            Line,
            Item("split.new", "New Split View", &["⌃⇧="], Run("newSplitView")),
            Item(
                "split.close",
                "Separate Split View",
                &["⌃⇧-"],
                Run("closeSplitView"),
            ),
            Item(
                "split.closePane",
                "Close Split Pane",
                &[],
                Run("closeSplitPane"),
            ),
            Item(
                "split.maximizePane",
                "Maximize Split Pane",
                &[],
                // Spelled apart from Separate Split View: a shortcut of System Settings names its item by the command.
                Run(r#"{"action":"closeSplitView"}"#),
            ),
            // Settings lists the full titles; the menu's come from `Host::item_state`.
            Menu(
                "Move Pane",
                Plain,
                &[
                    Item(
                        "split.movePaneLeft",
                        "Move Pane Left",
                        &[],
                        Run("movePaneLeft"),
                    ),
                    Item(
                        "split.movePaneRight",
                        "Move Pane Right",
                        &[],
                        Run("movePaneRight"),
                    ),
                    Item("split.movePaneUp", "Move Pane Up", &[], Run("movePaneUp")),
                    Item(
                        "split.movePaneDown",
                        "Move Pane Down",
                        &[],
                        Run("movePaneDown"),
                    ),
                ],
            ),
            Line,
            Item(
                "tab.clearUnpinned",
                "Clear Unpinned Tabs",
                &["⇧⌘k"],
                Run("clearUnpinnedTabs"),
            ),
        ],
    ),
    Menu(
        "Develop",
        Plain,
        &[
            Item(
                "devtools.inspector",
                "Show Web Inspector",
                &["⌥⌘i"],
                Run("showInspector"),
            ),
            Item(
                "devtools.inspectElement",
                "Inspect Element",
                &["⌥⌘c"],
                Run("inspectElement"),
            ),
            Item(
                "devtools.console",
                "Show Console",
                &["⌥⌘j"],
                Run("showConsole"),
            ),
            Item(
                "page.viewSource",
                "View Page Source",
                &["⌥⌘u"],
                Run("viewPageSource"),
            ),
            Item("devtools.sources", "Show Sources", &[], Run("showSources")),
            Line,
            Item(
                "devtools.responsiveDesign",
                "Enter Responsive Design Mode",
                &["⌥⌘r"],
                Run("toggleResponsiveMode"),
            ),
            Line,
            Item("", "Toggle Page Profiling", &[], Run("profilePage")),
            Line,
            Developer(&[
                Item(
                    "app.processManager",
                    "Process Manager",
                    &[],
                    Run(r#"{"event":"openProcessManager"}"#),
                ),
                Item(
                    "",
                    "Design System",
                    &[],
                    Run(r#"{"event":"openDesignSystem"}"#),
                ),
            ]),
            Item(
                "",
                "Load Unpacked Extension…",
                &[],
                Run("loadUnpackedExtension"),
            ),
        ],
    ),
    Menu(
        "Window",
        Window,
        &[
            Item(
                "window.minimize",
                "Minimize",
                &["⌘m"],
                Stock(MenuAction::Minimize),
            ),
            Item("window.zoom", "Zoom", &[], Stock(MenuAction::Zoom)),
            Line,
            Item(
                "terminal.nextWaiting",
                "Show Next Waiting Terminal",
                &["⌃⌘j"],
                Run("showNextWaitingTerminal"),
            ),
            Filled("Terminals", "terminals"),
            Line,
            Item(
                "downloads.show",
                "Downloads",
                &["⌥⌘l"],
                Run("openDownloads"),
            ),
            Line,
            Item(
                "",
                "Bring All to Front",
                &[],
                Stock(MenuAction::BringAllToFront),
            ),
        ],
    ),
    Menu(
        "Help",
        Help,
        &[
            Item(
                "",
                "Lilo Help",
                &[],
                Run(
                    r#"{"action":"createTab","payload":{"url":"https://github.com/Alexays/Lilo#readme"}}"#,
                ),
            ),
            Item("", "What\u{2019}s New", &[], Run("showWhatsNew")),
            Item(
                "help.shortcuts",
                "Keyboard Shortcuts",
                &["⌘/"],
                Run("openShortcuts"),
            ),
            Item(
                "",
                "Replay Onboarding",
                &[],
                Run(r#"{"event":"startOnboarding"}"#),
            ),
            Line,
            Item(
                "",
                "Diagnostics",
                &[],
                Run(r#"{"event":"openDiagnostics"}"#),
            ),
            Item(
                "",
                "Record Performance Session",
                &[],
                Run("togglePerfRecording"),
            ),
            Item("", "Report an Issue…", &[], Run("reportIssue")),
            Item("", "Report a Broken Page…", &[], Run("reportBrokenPage")),
        ],
    ),
];

/// Keys a page never gets first, as in Chrome: opening, closing, reopening and walking tabs, windows and spaces, the
/// address, and leaving the app.
fn reserved(id: &str) -> bool {
    let id = id.trim_end_matches(|c: char| c.is_ascii_digit());
    matches!(
        id,
        "app.hide"
            | "app.hideOthers"
            | "app.quit"
            | "location.open"
            | "space.newPrivate"
            | "space.next"
            | "space.previous"
            | "space.select"
            | "tab.close"
            | "tab.new"
            | "tab.next"
            | "tab.previous"
            | "tab.recentNext"
            | "tab.recentPrevious"
            | "tab.reopenClosed"
            | "tab.select"
            | "window.close"
            | "window.minimize"
            | "window.new"
    )
}

/// The actions a shortcut can run, in the menus' order.
pub(super) fn actions() -> Vec<Action> {
    fn walk(menu: &str, entries: &[Entry], out: &mut Vec<Action>) {
        let action = |id: String, title, defaults, does| Action {
            id,
            menu: say(menu),
            title,
            defaults,
            does,
        };
        for entry in entries {
            match entry {
                Item(id, title, keys, does) if !id.is_empty() => {
                    let keys = keys.iter().map(|&key| key.to_owned()).collect();
                    out.push(action((*id).to_owned(), say(title), keys, does.action()));
                }
                Keys(id, title, keys, command) => {
                    let keys = keys.iter().map(|&key| key.to_owned()).collect();
                    let does = Run(command).action();
                    out.push(action((*id).to_owned(), say(title), keys, does));
                }
                Digits(id, title, last, modifier) => {
                    for n in 1..=9 {
                        let title = digit_title(title, last, n);
                        let keys = vec![format!("{modifier}{n}")];
                        let id = format!("{id}{n}");
                        out.push(action(id.clone(), title, keys, MenuAction::Command(id)));
                    }
                }
                Menu(_, _, items) => {
                    walk(menu, items, out);
                }
                Developer(items) => walk(menu, items, out),
                Item(..) | Line | Filled(..) => {}
            }
        }
    }
    let mut out = Vec::new();
    for entry in BAR {
        match entry {
            Menu(title, _, items) => walk(title, items, &mut out),
            Filled(title, "spaces") => {
                for entries in [SPACES[0], &[SPACE_DIGITS], SPACES[1]] {
                    walk(title, entries, &mut out);
                }
            }
            _ => {}
        }
    }
    out
}

/// `last` is empty when the ninth is like the others.
const SPACE_DIGITS: Entry = Digits("space.select", "Space %d", "", "⌃");

fn digit_title(title: &str, last: &str, n: u8) -> String {
    if n == 9 && !last.is_empty() {
        say(last)
    } else {
        say(title).replace("%d", &n.to_string())
    }
}

/// `action` as items: shown with its first keys, and hidden with each of the others.
fn push(
    out: &mut Vec<MenuItem>,
    keys: &Shortcuts,
    id: &str,
    title: &str,
    action: &MenuAction,
    shown: bool,
) {
    let mut keys = keys.keys(id).iter().map(|combo| {
        let mut shortcut = spelled(combo);
        shortcut.page_first = !reserved(id);
        shortcut
    });
    if shown {
        out.push(MenuItem::new(title, action.clone(), keys.next()));
    }
    out.extend(keys.map(|shortcut| MenuItem::Item {
        title: title.to_owned(),
        action: action.clone(),
        shortcut: Some(shortcut),
        enabled: true,
        checked: false,
        hidden: true,
        icon: None,
        tooltip: None,
        alternate: false,
    }));
}

/// Keeps the shortcuts of `items` alone, as hidden items.
fn hide(items: Vec<MenuItem>, unlisted: &mut Vec<MenuItem>) {
    for mut item in items {
        if let MenuItem::Item {
            shortcut: Some(_),
            hidden,
            ..
        } = &mut item
        {
            *hidden = true;
            unlisted.push(item);
        }
    }
}

/// `entries` as items. The shortcuts of filled and hidden menus go to `unlisted`, as hidden items.
pub(super) fn items(
    entries: &[Entry],
    keys: &Shortcuts,
    unlisted: &mut Vec<MenuItem>,
) -> Vec<MenuItem> {
    let run = |command: &str| MenuAction::Command(command.to_owned());
    let mut out = Vec::with_capacity(entries.len());
    for entry in entries {
        match entry {
            Item(id, title, _, does) => {
                push(&mut out, keys, id, &say(title), &does.action(), true);
            }
            Keys(id, title, _, command) => {
                push(&mut out, keys, id, &say(title), &run(command), false);
            }
            Digits(id, title, last, _) => {
                for n in 1..=9 {
                    let id = format!("{id}{n}");
                    push(
                        &mut out,
                        keys,
                        &id,
                        &digit_title(title, last, n),
                        &run(&id),
                        true,
                    );
                }
            }
            Line => out.push(MenuItem::Separator),
            // Its shortcuts work either way.
            Menu("Develop", _, entries)
                if keys
                    .settings
                    .get("showDevelopMenu", |on| on == Some("false")) =>
            {
                let entries = items(entries, keys, unlisted);
                hide(entries, unlisted);
            }
            Menu(title, role, entries) => out.push(MenuItem::Submenu {
                title: say(title),
                role: *role,
                icon: None,
                items: items(entries, keys, unlisted),
            }),
            Developer(entries) => {
                let on = |value: Option<&str>| value == Some("true");
                if keys.settings.get("developerToolsUnlocked", on) {
                    out.extend(items(entries, keys, unlisted));
                }
            }
            Filled(title, id) => {
                if *id == "spaces" {
                    let known = [SPACES[0], &[SPACE_DIGITS], SPACES[1]];
                    for entries in known {
                        let known = items(entries, keys, &mut Vec::new());
                        hide(known, unlisted);
                    }
                }
                out.push(MenuItem::Filled {
                    title: say(title),
                    id: (*id).to_owned(),
                    icon: None,
                });
            }
        }
    }
    out
}

pub(super) fn bar(keys: &Shortcuts) -> Vec<MenuItem> {
    let mut unlisted = Vec::new();
    let mut bar = items(BAR, keys, &mut unlisted);
    if let Some(MenuItem::Submenu { items, .. }) = bar.first_mut() {
        items.append(&mut unlisted);
        items.extend_from_slice(&keys.extensions);
    }
    bar
}

#[test]
fn lilo_help_opens_the_guide_in_a_tab() {
    let (dir, shortcuts) = super::shortcuts::tests::open("help");
    let bar = bar(&shortcuts);
    let Some(MenuItem::Submenu { items, .. }) = bar.last() else {
        panic!("{bar:?}");
    };
    let MenuItem::Item { title, action, .. } = &items[0] else {
        panic!("{items:?}");
    };
    assert_eq!(title, "Lilo Help");
    let MenuAction::Command(command) = action else {
        panic!("{action:?}");
    };
    let message = super::json::parse(command).unwrap();
    assert_eq!(message.get("action").unwrap().as_str(), Some("createTab"));
    let url = message.get("payload").unwrap().get("url").unwrap();
    assert!(super::web_url(url.as_str().unwrap()));
    lilo_store::drain();
    std::fs::remove_dir_all(dir).unwrap();
}
