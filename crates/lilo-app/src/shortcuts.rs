//! Each action's keys: its defaults, or what the user gave it.
//! A combo is text, as the settings keep it: modifiers in ⌃⌥⇧⌘ order, then an unshifted key ("⇧⌘]") or a name ("⌥⌘left").
use super::{App, Host, Result, Value, menus::actions};
use lilo_core::chrome;
use lilo_store::settings::Settings;
use std::{collections::BTreeMap, io::Write as _, rc::Rc, sync::Arc};
use stitch_sdk::{
    json,
    window::{ALT, CONTROL, KeyEvent, META, MenuAction, MenuItem, SHIFT, Shortcut},
};

const SETTING: &str = "keyboardShortcuts";
const MODIFIERS: [(char, u8); 4] = [('⌃', CONTROL), ('⌥', ALT), ('⇧', SHIFT), ('⌘', META)];
/// The keys without a character: their name in a combo, the DOM's, and what menus show.
const NAMED: [(&str, &str, &str); 14] = [
    ("left", "ArrowLeft", "←"),
    ("right", "ArrowRight", "→"),
    ("up", "ArrowUp", "↑"),
    ("down", "ArrowDown", "↓"),
    ("tab", "Tab", "⇥"),
    ("return", "Enter", "↩"),
    ("escape", "Escape", "⎋"),
    ("delete", "Backspace", "⌫"),
    ("forwarddelete", "Delete", "⌦"),
    ("space", " ", "Space"),
    ("home", "Home", "↖"),
    ("end", "End", "↘"),
    ("pageup", "PageUp", "⇞"),
    ("pagedown", "PageDown", "⇟"),
];
/// Arc's defaults on macOS, where Lilo has the action; each combo has one owner over the defaults it keeps.
const ARC: [(&str, &[&str]); 9] = [
    ("sidebar.toggle", &["⌘s"]),
    ("page.save", &["⇧⌘s"]),
    ("tab.pin", &["⌘d"]),
    ("terminal.newBeside", &[]),
    ("tab.previous", &["⌥⌘up", "⇧⌘["]),
    ("tab.next", &["⌥⌘down", "⇧⌘]"]),
    ("space.previous", &["⌥⌘left", "⌃⌘left"]),
    ("space.next", &["⌥⌘right", "⌃⌘right"]),
    ("downloads.show", &["⇧⌘j"]),
];

fn split(combo: &str) -> (u8, &str) {
    let mut rest = combo;
    let mut modifiers = 0;
    while let Some(first) = rest.chars().next()
        && let Some((_, flag)) = MODIFIERS.iter().find(|(glyph, _)| *glyph == first)
    {
        modifiers |= flag;
        rest = &rest[first.len_utf8()..];
    }
    (modifiers, rest)
}

fn function_key(name: &str) -> bool {
    let number = name.get(1..).and_then(|n| n.parse::<u8>().ok());
    name.starts_with(['f', 'F']) && number.is_some()
}

pub(super) fn spelled(combo: &str) -> Shortcut {
    let (modifiers, key) = split(combo);
    let named = NAMED.iter().find(|(name, ..)| *name == key);
    let key = match named {
        Some((_, dom, _)) => (*dom).to_owned(),
        None if function_key(key) => key.to_uppercase(),
        None => key.to_owned(),
    };
    Shortcut {
        key,
        modifiers,
        page_first: false,
    }
}

/// The combo of a key press; none for the keys that type, which no action takes.
pub(super) fn combo(press: &Shortcut) -> Option<String> {
    let function = function_key(&press.key);
    if press.modifiers & (CONTROL | ALT | META) == 0 && !function {
        return None;
    }
    let held = MODIFIERS
        .iter()
        .filter(|(_, flag)| press.modifiers & flag != 0);
    let mut combo: String = held.map(|(glyph, _)| glyph).collect();
    let named = NAMED.iter().find(|(_, dom, _)| *dom == press.key);
    match named {
        Some((name, ..)) => combo.push_str(name),
        None => combo.push_str(&press.key.to_lowercase()),
    }
    Some(combo)
}

/// The combo as menus show it: "⇧⌘T", "⌥⌘←".
pub(super) fn display(combo: &str) -> String {
    let key = split(combo).1;
    let named = NAMED.iter().find(|(name, ..)| *name == key);
    let shown = named.map_or_else(|| key.to_uppercase(), |(.., glyph)| (*glyph).to_owned());
    format!("{}{shown}", &combo[..combo.len() - key.len()])
}

#[derive(Debug)]
pub(super) struct Action {
    pub id: String,
    /// The title of its top menu.
    pub menu: String,
    pub title: String,
    pub defaults: Vec<String>,
    /// What its menu item does.
    pub does: MenuAction,
}

#[derive(Debug)]
pub(super) struct Shortcuts {
    pub settings: Arc<Settings>,
    /// In the menus' order; the first of two actions on one combo has it.
    actions: Vec<Action>,
    /// What the user changed. An empty list leaves the action without keys.
    custom: BTreeMap<String, Vec<String>>,
    /// What System Settings gives an action, or takes from it, whatever Lilo's own settings say.
    system: BTreeMap<String, Vec<String>>,
    /// The keys of extensions, as hidden items of the menu bar.
    pub extensions: Vec<MenuItem>,
}

impl Shortcuts {
    pub fn open(settings: Arc<Settings>) -> Self {
        let custom = settings.get(SETTING, |stored| {
            let stored = json::parse(stored?).ok()?;
            let Value::Object(entries) = stored else {
                return None;
            };
            let combos = |list: &Value<'_>| -> Option<Vec<String>> {
                let list = list.as_array()?.iter();
                list.map(|combo| combo.as_str().map(str::to_owned))
                    .collect()
            };
            let entries = entries.iter();
            Some(
                entries
                    .filter_map(|(id, list)| Some((id.to_string(), combos(list)?)))
                    .collect(),
            )
        });
        let mut this = Self {
            settings,
            actions: Vec::new(),
            custom: custom.unwrap_or_default(),
            system: BTreeMap::new(),
            extensions: Vec::new(),
        };
        this.name();
        this
    }

    /// Names the actions in the language spoken now.
    pub fn name(&mut self) {
        self.actions = actions();
    }

    /// The keys its menu item shows.
    pub fn first(&self, id: &str) -> Option<Shortcut> {
        self.keys(id).first().map(|combo| spelled(combo))
    }

    fn defaults(&self, id: &str) -> &[String] {
        let action = self.actions.iter().find(|action| action.id == id);
        action.map_or(&[], |action| &action.defaults)
    }

    pub fn keys(&self, id: &str) -> &[String] {
        self.system
            .get(id)
            .or_else(|| self.custom.get(id))
            .map_or_else(|| self.defaults(id), Vec::as_slice)
    }

    /// Takes the shortcuts System Settings gives the items of the menu bar: whether they changed.
    pub fn follow_system(&mut self, given: Vec<(MenuAction, Option<Shortcut>)>) -> bool {
        let mut system = BTreeMap::new();
        for (item, shortcut) in given {
            if let Some(action) = self.actions.iter().find(|action| action.does == item) {
                let keys = shortcut.as_ref().and_then(combo).into_iter().collect();
                system.insert(action.id.clone(), keys);
            }
        }
        std::mem::replace(&mut self.system, system) != self.system
    }

    pub fn owner(&self, combo: &str) -> Option<&Action> {
        let has = |action: &&Action| self.keys(&action.id).iter().any(|key| key == combo);
        self.actions.iter().find(has)
    }

    /// Gives `id` the keys `combos`, or its defaults, each taken from the action that has it.
    pub fn set(&mut self, id: &str, combos: Option<Vec<String>>) {
        if !self.actions.iter().any(|action| action.id == id) {
            return;
        }
        let next = combos.unwrap_or_else(|| self.defaults(id).to_vec());
        for combo in &next {
            // What System Settings gives stays.
            let owner = self
                .owner(combo)
                .filter(|owner| owner.id != id && !self.system.contains_key(&owner.id));
            if let Some(owner) = owner.map(|owner| owner.id.clone()) {
                let mut left = self.keys(&owner).to_vec();
                left.retain(|key| key != combo);
                self.custom.insert(owner, left);
            }
        }
        self.custom.insert(id.to_owned(), next);
        self.save();
    }

    /// Gives `id` the keys pressed, and answers what the interface hears: the new list, or the action that has them.
    /// None for the keys that type, which never run an action: others are waited for.
    fn record(&mut self, id: &str, press: &Shortcut) -> Option<Vec<u8>> {
        match (press.modifiers, press.key.as_str()) {
            (0, "Escape") => {}
            (0, "Backspace" | "Delete") => self.set(id, Some(Vec::new())),
            _ => {
                let combo = combo(press)?;
                if let Some(owner) = self.owner(&combo).filter(|owner| owner.id != id) {
                    let mut out = Vec::from(*br#"{"event":"shortcutConflict""#);
                    for (key, text) in [
                        ("id", id),
                        ("combo", &combo),
                        ("keys", &display(&combo)),
                        ("owner", &owner.title),
                    ] {
                        let _ = write!(out, r#","{key}":"#);
                        json::string(&mut out, text);
                    }
                    out.push(b'}');
                    return Some(out);
                }
                self.set(id, Some(vec![combo]));
            }
        }
        Some(self.listed())
    }

    fn preset(&mut self, name: &str) {
        let changes: &[(&str, &[&str])] = if name == "arc" { &ARC } else { &[] };
        let owned = |keys: &[&str]| keys.iter().map(|&key| key.to_owned()).collect();
        self.custom = changes
            .iter()
            .map(|(id, keys)| ((*id).to_owned(), owned(keys)))
            .collect();
        self.save();
    }

    /// Keeps the changes of an action this build does not have: another one may.
    fn save(&mut self) {
        let actions = &self.actions;
        self.custom.retain(|id, keys| {
            let action = actions.iter().find(|action| action.id == *id);
            action.is_none_or(|action| action.defaults != *keys)
        });
        let mut out = Vec::from(*b"{");
        for (id, keys) in &self.custom {
            if out.len() > 1 {
                out.push(b',');
            }
            json::string(&mut out, id);
            out.push(b':');
            strings(&mut out, keys);
        }
        out.push(b'}');
        let text = String::from_utf8(out)
            .ok()
            .filter(|_| !self.custom.is_empty());
        self.settings.set(SETTING, text.as_deref());
    }

    /// Settings' list: every action by menu, with its keys as shown and whether the user changed them.
    fn listed(&self) -> Vec<u8> {
        let mut out = Vec::from(*br#"{"event":"shortcutsLoaded","groups":["#);
        let mut menu = None;
        for action in &self.actions {
            if menu == Some(&action.menu) {
                out.push(b',');
            } else {
                if menu.is_some() {
                    out.extend_from_slice(b"]},");
                }
                out.extend_from_slice(br#"{"title":"#);
                json::string(&mut out, &action.menu);
                out.extend_from_slice(br#","items":["#);
                menu = Some(&action.menu);
            }
            out.extend_from_slice(br#"{"id":"#);
            json::string(&mut out, &action.id);
            out.extend_from_slice(br#","title":"#);
            json::string(&mut out, &action.title);
            out.extend_from_slice(br#","keys":"#);
            let shown: Vec<_> = self
                .keys(&action.id)
                .iter()
                .map(|key| display(key))
                .collect();
            strings(&mut out, &shown);
            let custom = self.custom.contains_key(&action.id);
            let _ = write!(out, r#","custom":{custom}}}"#);
        }
        let recent = self
            .owner("⌃tab")
            .is_some_and(|owner| owner.id == "tab.recentNext");
        let order = if recent { "recent" } else { "sidebar" };
        let _ = write!(out, r#"]}}],"controlTabOrder":"{order}"}}"#);
        out
    }

    /// Each action's first keys, for the hints the interface shows.
    pub fn hints(&self) -> Vec<u8> {
        let mut out = Vec::from(*br#"{"event":"shortcutKeys","keys":{"#);
        for action in &self.actions {
            if let Some(key) = self.keys(&action.id).first() {
                if out.last() != Some(&b'{') {
                    out.push(b',');
                }
                json::string(&mut out, &action.id);
                out.push(b':');
                json::string(&mut out, &display(key));
            }
        }
        out.extend_from_slice(b"}}");
        out
    }
}

fn strings(out: &mut Vec<u8>, list: &[String]) {
    out.push(b'[');
    for (at, text) in list.iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        json::string(out, text);
    }
    out.push(b']');
}

/// What the keys held over the switcher ask of it.
pub(super) enum Held {
    Move(i32),
    /// Whether to show the selected tab.
    End(bool),
}

impl App {
    /// While the switcher's keys are held, they and the arrows move its selection, Return shows it, Escape cancels, and
    /// letting go shows it. Every key press stays out of the page meanwhile.
    pub(super) fn hold_switcher(self: &Rc<Self>, tell: impl Fn(Held) + 'static) {
        let (next, previous) = ("tab.recentNext", "tab.recentPrevious");
        let shortcuts = self.shortcuts.borrow();
        let keys = shortcuts.keys(next).iter().chain(shortcuts.keys(previous));
        let held: Vec<u8> = keys.map(|combo| split(combo).0 & !SHIFT).collect();
        let app = Rc::downgrade(self);
        let handler = move |event: &KeyEvent| {
            let Some(app) = app.upgrade() else {
                return false;
            };
            let end = |commit| {
                app.hear_keys(None);
                tell(Held::End(commit));
            };
            let (modifiers, press) = match event {
                KeyEvent::Down(press) => (press.modifiers, Some(press)),
                KeyEvent::Up(key) => (key.modifiers, None),
                KeyEvent::Modifiers(modifiers) => (*modifiers, None),
            };
            if !held.iter().any(|held| modifiers & held == *held) {
                // A press without them means their release went unheard: it settles first, and the key goes on.
                end(true);
                return false;
            }
            let Some(press) = press else { return false };
            let shortcuts = app.shortcuts.borrow();
            let owner = combo(press).and_then(|combo| Some(&*shortcuts.owner(&combo)?.id));
            match (owner, press.key.as_str()) {
                (Some(id), _) if id == next => tell(Held::Move(1)),
                (Some(id), _) if id == previous => tell(Held::Move(-1)),
                (_, "ArrowDown") => tell(Held::Move(1)),
                (_, "ArrowUp") => tell(Held::Move(-1)),
                (_, "Enter") => end(true),
                (_, "Escape") => end(false),
                _ => {}
            }
            true
        };
        self.hear_keys(Some(Box::new(handler)));
    }
}

impl Host {
    pub(super) fn shortcuts(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let text = |key| payload.get(key).and_then(Value::as_str).unwrap_or_default();
        let id = text("id");
        let mut shortcuts = self.app.shortcuts.borrow_mut();
        match action {
            "recordShortcut" => {
                drop(shortcuts);
                self.record_shortcut((!id.is_empty()).then_some(id));
                return Ok(());
            }
            "setShortcut" => shortcuts.set(id, Some(vec![text("combo").to_owned()])),
            "resetShortcut" => shortcuts.set(id, None),
            "applyShortcutPreset" => shortcuts.preset(text("preset")),
            // ⌃⇥ and ⌃⇧⇥ go to the recent tabs, or to the sidebar's next and previous one.
            "setControlTabOrder" => {
                let recent = text("order") == "recent";
                for (combo, by_use, by_place) in [
                    ("⌃tab", "tab.recentNext", "tab.next"),
                    ("⌃⇧tab", "tab.recentPrevious", "tab.previous"),
                ] {
                    let id = if recent { by_use } else { by_place };
                    let mut keys = shortcuts.keys(id).to_vec();
                    if !keys.iter().any(|key| key == combo) {
                        keys.push(combo.to_owned());
                        shortcuts.set(id, Some(keys));
                    }
                }
            }
            _ => {}
        }
        chrome::send(self.id, &shortcuts.listed());
        drop(shortcuts);
        if action != "getShortcuts" {
            self.app.refresh_menus()?;
        }
        Ok(())
    }

    /// The next key press becomes the keys of `id`: Escape cancels, Delete leaves it without any, and keys another
    /// action has go back to the interface to confirm.
    fn record_shortcut(&self, id: Option<&str>) {
        let Some(id) = id.map(str::to_owned) else {
            return self.app.hear_keys(None);
        };
        let (app, window) = (Rc::downgrade(&self.app), self.id);
        self.app.hear_keys(Some(Box::new(move |event| {
            let KeyEvent::Down(press) = event else {
                return false;
            };
            let app = app.upgrade();
            let host = app.and_then(|app| app.windows().into_iter().find(|w| w.id == window));
            if let Some(host) = host {
                host.recorded(&id, press).unwrap_or_else(Self::alert);
            }
            true
        })));
    }

    fn recorded(&self, id: &str, press: &Shortcut) -> Result<()> {
        let Some(told) = self.app.shortcuts.borrow_mut().record(id, press) else {
            return Ok(());
        };
        self.app.hear_keys(None);
        chrome::send(self.id, &told);
        self.app.refresh_menus()
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub fn open(name: &str) -> (std::path::PathBuf, Shortcuts) {
        let dir = std::env::temp_dir().join(format!("lilo-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let settings = Arc::new(Settings::open(&dir, "settings").unwrap().0);
        (dir, Shortcuts::open(settings))
    }

    #[test]
    fn every_combo_has_one_action_by_default_and_in_each_preset() {
        let (dir, mut shortcuts) = open("shortcut-owners");
        for preset in ["lilo", "arc"] {
            shortcuts.preset(preset);
            for action in &shortcuts.actions {
                for key in shortcuts.keys(&action.id) {
                    assert_eq!(
                        shortcuts.owner(key).unwrap().id,
                        action.id,
                        "{preset}: {key}"
                    );
                    assert_eq!(combo(&spelled(key)).as_deref(), Some(key.as_str()));
                }
            }
        }
        lilo_store::drain();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn keys_go_from_one_action_to_another_and_back_and_are_kept() {
        let (dir, mut shortcuts) = open("shortcut-moves");
        shortcuts.set("tab.pin", Some(vec!["⌘t".into()]));
        assert_eq!(shortcuts.keys("tab.pin"), ["⌘t"]);
        assert!(shortcuts.keys("tab.new").is_empty());
        shortcuts.set("unknown", Some(vec!["⌘n".into()]));
        assert_eq!(shortcuts.keys("window.new"), ["⌘n"]);
        let hints = String::from_utf8(shortcuts.hints()).unwrap();
        assert!(hints.contains(r#""tab.pin":"⌘T""#) && !hints.contains("tab.new"));
        let kept = Shortcuts::open(Arc::clone(&shortcuts.settings));
        assert_eq!(kept.keys("tab.pin"), ["⌘t"]);
        shortcuts.set("tab.new", None);
        assert_eq!(shortcuts.keys("tab.new"), ["⌘t"]);
        assert!(shortcuts.keys("tab.pin").is_empty());
        shortcuts.preset("lilo");
        shortcuts
            .settings
            .get(SETTING, |stored| assert_eq!(stored, None));
        json::parse(std::str::from_utf8(&shortcuts.listed()).unwrap()).unwrap();
        lilo_store::drain();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn recorded_keys_go_to_their_action_unless_another_has_them() {
        let (dir, mut shortcuts) = open("shortcut-record");
        let press = |key: &str, modifiers| Shortcut {
            key: key.into(),
            modifiers,
            page_first: false,
        };
        assert_eq!(shortcuts.record("tab.pin", &press("a", 0)), None);
        let conflict = shortcuts.record("tab.pin", &press("t", META)).unwrap();
        assert_eq!(
            String::from_utf8(conflict).unwrap(),
            r#"{"event":"shortcutConflict","id":"tab.pin","combo":"⌘t","keys":"⌘T","owner":"New Tab"}"#
        );
        assert_eq!(shortcuts.keys("tab.new"), ["⌘t"], "nothing moves unasked");
        let mut recorded = |key, modifiers| {
            let told = shortcuts.record("tab.pin", &press(key, modifiers)).unwrap();
            assert!(told.starts_with(br#"{"event":"shortcutsLoaded""#));
            shortcuts.keys("tab.pin").to_vec()
        };
        assert_eq!(recorded("1", CONTROL | ALT), ["⌃⌥1"]);
        assert_eq!(recorded("Escape", 0), ["⌃⌥1"], "cancelled");
        assert!(recorded("Backspace", 0).is_empty());
        lilo_store::drain();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_shortcuts_of_system_settings_win_and_count_as_conflicts() {
        let (dir, mut shortcuts) = open("shortcut-system");
        let press = |key: &str, modifiers| Shortcut {
            key: key.into(),
            modifiers,
            page_first: false,
        };
        let command = |command: &str| MenuAction::Command(command.into());
        let given = || {
            vec![
                (MenuAction::Zoom, Some(press("F6", CONTROL))),
                // An item hidden with other keys of the same action comes too.
                (command("nextTab"), Some(press("ArrowDown", META | ALT))),
                (command("nextTab"), Some(press("ArrowDown", META | ALT))),
                (command("newWindow"), None),
                (MenuAction::About, Some(press("i", META))),
            ]
        };
        assert!(shortcuts.follow_system(given()));
        assert!(!shortcuts.follow_system(given()), "nothing new");
        assert_eq!(shortcuts.keys("window.zoom"), ["⌃f6"]);
        assert_eq!(shortcuts.keys("tab.next"), ["⌥⌘down"]);
        assert!(shortcuts.keys("window.new").is_empty());
        let conflict = shortcuts.record("tab.pin", &press("F6", CONTROL)).unwrap();
        let conflict = String::from_utf8(conflict).unwrap();
        assert!(conflict.ends_with(r#""keys":"⌃F6","owner":"Zoom"}"#));
        // Taken all the same, the keys stay with the item the system gives them to.
        shortcuts.set("tab.pin", Some(vec!["⌃f6".into()]));
        assert_eq!(shortcuts.keys("window.zoom"), ["⌃f6"]);
        assert!(shortcuts.follow_system(Vec::new()));
        assert_eq!(shortcuts.keys("window.new"), ["⌘n"]);
        assert!(shortcuts.keys("window.zoom").is_empty());
        lilo_store::drain();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn combos_read_as_menus_show_them() {
        for (combo, shown) in [
            ("⇧⌘t", "⇧⌘T"),
            ("⌥⌘left", "⌥⌘←"),
            ("⌃`", "⌃`"),
            ("f5", "F5"),
        ] {
            assert_eq!(display(combo), shown);
        }
        let typed = |key: &str, modifiers| Shortcut {
            key: key.into(),
            modifiers,
            page_first: false,
        };
        assert_eq!(combo(&typed("a", SHIFT)), None);
        assert_eq!(combo(&typed("F6", 0)).as_deref(), Some("f6"));
    }
}
