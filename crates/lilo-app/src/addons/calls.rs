//! What extensions tell and ask the app: the end of their loads, their buttons and menus, and the `chrome.*` calls the
//! engine leaves to its host. A call nothing here serves is refused.
mod changes;
mod downloads;
mod groups;
mod identity;
mod machine;
mod native;
mod notices;
mod past;
mod speech;
use super::{
    Catalog, Id, Result, Shown, commands::running, event, list, manifest, object, put, string,
};
use crate::{Host, page, page::web_url, press, profiles::Profile, windows::App, words::say};
pub use downloads::listen as hear_downloads;
pub(super) use groups::group_of;
pub use identity::{CANCELED, watch};
use lilo_core::{
    chrome,
    extensions::{self, Asked, Call, answer_reply},
    handler::tabs::format_id,
    outside::outside,
};
use lilo_store::{
    import::host,
    tabs::{Field, Insert, Node, Section},
};
pub use notices::NOTIFICATION;
use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::{Rc, Weak},
};
use stitch_sdk::{
    Navigate, ProfileEvent, ViewKind,
    json::{self, Value},
    window::WindowApp,
};

thread_local! {
    /// The engine's handlers cross threads by type and hold no app, but run on this one.
    static APP: RefCell<Weak<App>> = RefCell::default();
}

pub fn listen(app: &Rc<App>) {
    APP.set(Rc::downgrade(app));
}

/// The running app, for work that comes back to this thread without it.
pub fn app() -> Option<Rc<App>> {
    APP.with_borrow(Weak::upgrade)
}

/// An extension of a session, by its id in the records.
type Who = (u64, String);

/// What the calls of extensions leave behind until it is over, or their extension stops.
#[derive(Default)]
pub struct Held {
    /// The events each extension listens to, of those Lilo tells.
    events: RefCell<BTreeSet<(String, Who)>>,
    changes: changes::State,
    downloads: downloads::State,
    identity: identity::State,
    machine: machine::State,
    native: native::State,
    notices: notices::State,
    speech: speech::State,
}

/// Runs `work` on the window `id`, if it is still open, then shows what it changed.
pub fn with_window(id: u64, work: impl FnOnce(&Host) -> Result<()>) {
    let Some(host) = app().and_then(|app| app.windows().into_iter().find(|w| w.id == id)) else {
        return;
    };
    work(&host).unwrap_or_else(Host::alert);
    host.app.settle().unwrap_or_else(Host::alert);
}

pub fn receive(update: ProfileEvent) {
    if update.events.is_empty() {
        return;
    }
    let Some(app) = app() else {
        return;
    };
    let raw = update.profile;
    let Some((profile, private)) = app.profiles.named(raw) else {
        return;
    };
    for event in update.events {
        // A private session never reaches the history.
        let core = private.is_none().then_some(&*profile.core);
        match extensions::receive(raw, core, event) {
            Some(Asked::Loaded { id, error }) => {
                if let Some(error) = error {
                    let known = error.trim();
                    let error = if known.is_empty() {
                        say("Couldn't load extension")
                    } else {
                        known.to_owned()
                    };
                    let mut catalog = profile.addons.borrow_mut();
                    if private.is_none() {
                        catalog.fail(&id, error);
                    }
                }
                app.publish_addons(&profile);
            }
            Some(Asked::Call(call)) => app.serve(&profile, private, raw, &call),
            None => {}
        }
    }
    app.settle().unwrap_or_else(Host::alert);
}

/// The JSON a call answers; none when the answer comes later.
type Answer = std::result::Result<Option<String>, String>;

const NULL: &str = "null";

/// Who calls: the extension by its id in the records and in the engine, its session, and the tab it calls from.
struct Caller<'a> {
    app: &'a App,
    profile: &'a Rc<Profile>,
    private: Option<Id>,
    raw: u64,
    id: String,
    origin: String,
    tab: i32,
}

fn number(value: Option<&Value<'_>>) -> Option<i32> {
    value.and_then(Value::as_i64)?.try_into().ok()
}

fn failed(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// The host a loaded tab is on, whose zoom it has.
fn site(tab: Id) -> std::result::Result<String, String> {
    let view = page::view(tab).ok_or("The tab is not loaded")?;
    let state = view.state().map_err(failed)?;
    Ok(host(state.url()).unwrap_or_default())
}

/// Answers with the number extensions know `tab` by, once it has one.
fn answer_tab(tab: Id, reply: u64) {
    page::number(tab, move |number| {
        let (allow, text) = match number {
            Some(number) => (true, number.to_string()),
            None => (false, "The tab closed".into()),
        };
        answer_reply(reply, allow, &text);
    });
}

impl App {
    pub(super) fn serve(&self, profile: &Rc<Profile>, private: Option<Id>, raw: u64, call: &Call) {
        let directive = json::parse(&call.directive).unwrap_or(Value::Null);
        let text = |key| directive.get(key).and_then(Value::as_str);
        let id = text("extensionId").or_else(|| text("id"));
        let id = id.unwrap_or_default().to_owned();
        let caller = Caller {
            app: self,
            profile,
            private,
            raw,
            origin: extensions::stitch_id(raw, &id).unwrap_or_default(),
            id,
            tab: call.tab,
        };
        let args = json::parse(&call.args).unwrap_or(Value::Null);
        let args = args.as_array().unwrap_or_default();
        let action = text("action").unwrap_or_default();
        let answer = match action {
            "forward" if call.notice => {
                match &*call.method {
                    "listening" => {
                        let event = args.first().and_then(Value::as_str);
                        caller.listens(event.unwrap_or_default());
                    }
                    "runtime.connectNative"
                    | "runtime.nativePostMessage"
                    | "runtime.nativeDisconnect" => caller.native_port(&call.method, args),
                    method => caller.note(method, args),
                }
                Ok(None)
            }
            "forward" => caller.answer(&call.method, args, call.reply),
            "openPopup" => caller.show(text("url"), ViewKind::Popup),
            "sidePanelNotice" => match text("method") {
                Some("sidePanel.open") => caller.show(text("url"), ViewKind::SidePanel),
                Some("sidePanel.close") => caller.close_panel(),
                _ => Ok(None),
            },
            "devtoolsNotice" => {
                self.follow_panels();
                Ok(None)
            }
            "managementUninstall" => {
                let confirm = directive.get("showConfirmDialog") == Some(&Value::Bool(true));
                caller.uninstall(confirm)
            }
            "managementSetEnabled" => {
                let on = directive.get("enabled") == Some(&Value::Bool(true));
                self.enable_addon(profile, &caller.id, on);
                Ok(Some(NULL.into()))
            }
            // The page asks for the package once the user agreed.
            "webstoreBeginInstall" => {
                let asked = |key| manifest::strings(directive.get(key));
                let (permissions, hosts) = (asked("permissions"), asked("hostPermissions"));
                let name = text("name").unwrap_or_default();
                let agreed = manifest::confirm_install(name, &permissions, &hosts);
                let agreed = agreed.unwrap_or(false);
                extensions::webstore_confirm(raw, &caller.id, call.reply, agreed);
                return;
            }
            "webstoreCompleteInstall" => {
                let reply = call.reply;
                let done = move |error: Option<&str>| {
                    answer_reply(reply, error.is_none(), error.unwrap_or(NULL));
                };
                return self.install_from_store(profile, &caller.id, false, Box::new(done));
            }
            _ => Err(format!("{} is not available", call.method)),
        };
        if call.notice {
            return;
        }
        match answer {
            Ok(Some(value)) => answer_reply(call.reply, true, &value),
            Err(error) => answer_reply(call.reply, false, &error),
            Ok(None) => return,
        };
    }
}

impl App {
    /// The extensions that run and listen to `event`.
    fn listeners(&self, event: &str) -> Vec<Who> {
        if event.is_empty() {
            return Vec::new();
        }
        let events = self.addons.held.events.borrow();
        if events.is_empty() {
            return Vec::new();
        }
        let from = (event.to_owned(), (0, String::new()));
        let known = events.range(from..).take_while(|(known, _)| known == event);
        known.map(|(_, who)| who.clone()).collect()
    }

    fn tell_listeners(&self, event: &str, args: &str) {
        for (raw, id) in self.listeners(event) {
            extensions::send_event(raw, &id, event, args);
        }
    }

    fn tell_session(&self, raw: u64, event: &str, args: &str) {
        for (_, id) in self.listeners(event).iter().filter(|who| who.0 == raw) {
            extensions::send_event(raw, id, event, args);
        }
    }

    /// Lets go of what the extensions that stopped left.
    pub(super) fn release_stopped(&self) {
        let runs = |(raw, id): &Who| running(*raw, id).is_some();
        let mut events = self.addons.held.events.borrow_mut();
        events.retain(|(_, who)| runs(who));
        drop(events);
        self.release_downloads(runs);
        self.release_identity(runs);
        self.release_machine(runs);
        self.release_native(runs);
        self.release_notices(runs);
        self.release_speech(runs);
        self.tell_changes();
    }
}

/// Tells the interface how an action of the user on an extension ended.
pub(super) fn acknowledge(id: &str, action: &str, error: Option<&str>) {
    let mut fields = vec![
        ("id", string(id)),
        ("action", string(action)),
        ("success", Value::Bool(error.is_none())),
    ];
    // An install without an error is one the user gave up.
    if let Some(error) = error.filter(|error| !error.is_empty()) {
        fields.push(("error", string(error)));
    }
    chrome::broadcast(&event("extensionActionCompleted", fields));
}

/// A badge color as the interface takes it: a CSS string, or `[r, g, b, a]` from 0 to 255.
fn color(value: Option<&Value<'_>>) -> String {
    let parts = value.and_then(Value::as_array).unwrap_or_default();
    let parts: Vec<f64> = parts.iter().filter_map(Value::as_f64).collect();
    match (value.and_then(Value::as_str), parts.as_slice()) {
        (Some(color), _) => color.to_owned(),
        (None, [r, g, b, a]) => format!("rgba({r}, {g}, {b}, {})", a / 255.),
        _ => String::new(),
    }
}

/// The field of a row a notice about a button sets, and its value; an empty one goes back to the default.
pub(super) fn button(
    method: &str,
    args: &[Value<'_>],
) -> Option<(i32, &'static str, Option<Value<'static>>)> {
    let first = args.first().unwrap_or(&Value::Null);
    let text = |key| first.get(key).and_then(Value::as_str);
    let (field, value) = match method {
        "action.setBadgeText" => ("badgeText", text("text").map(string)),
        "action.setTitle" => ("actionLabel", text("title").map(string)),
        "action.setPopup" => (
            "hasPopup",
            text("popup").map(|popup| Value::Bool(!popup.is_empty())),
        ),
        "action.setBadgeBackgroundColor" => {
            ("badgeColor", Some(string(&color(first.get("color")))))
        }
        "action.setBadgeTextColor" => ("badgeTextColor", Some(string(&color(first.get("color"))))),
        "action.enable" | "action.disable" => (
            "actionEnabled",
            Some(Value::Bool(method == "action.enable")),
        ),
        _ => return None,
    };
    let tab = number(first.get("tabId").or(Some(first)));
    Some((tab.unwrap_or(-1), field, value))
}

impl Caller<'_> {
    fn who(&self) -> Who {
        (self.raw, self.id.clone())
    }

    fn listens(&self, event: &str) {
        let mut events = self.app.addons.held.events.borrow_mut();
        let new = events.insert((event.to_owned(), self.who()));
        drop(events);
        if new {
            self.app.watch_machine();
            self.app.look_idle();
            self.app.tell_changes();
        }
    }

    /// The last used window of the session.
    fn window(&self) -> Option<Rc<Host>> {
        let mut windows = self.app.windows();
        windows.retain(|window| {
            Rc::ptr_eq(&window.profile(), self.profile) && window.private_space() == self.private
        });
        windows.pop()
    }

    /// The tab a value names, else the caller's, else the one on screen; with its space.
    fn tab(&self, value: Option<&Value<'_>>) -> std::result::Result<(Id, Id), String> {
        let named = value.filter(|value| **value != Value::Null);
        let wanted = named.map_or(self.tab, |value| number(Some(value)).unwrap_or(-1));
        if named.is_none() && wanted < 0 {
            let window = self.window();
            let shown = window.and_then(|window| Some((window.active()?, window.space()?)));
            return shown.ok_or_else(|| "No active tab".into());
        }
        let loaded = self.app.loaded_tabs(self.profile, self.private);
        let mut tabs = loaded.iter().filter_map(|tab| Some((tab, tab.number()?)));
        let found = tabs.find(|&(_, number)| number == wanted);
        let found = found.map(|(tab, _)| (tab.id, tab.place.space));
        found.ok_or_else(|| format!("No tab with id: {wanted}."))
    }

    /// An address the extension may open: the web's, or a page of its own.
    fn address(&self, url: &str) -> std::result::Result<String, String> {
        let own = format!("chrome-extension://{}/", self.origin);
        if web_url(url) || url.starts_with(&own) {
            Ok(url.to_owned())
        } else if url.contains(':') {
            Err(format!("Illegal URL: {url}"))
        } else {
            Ok(format!("{own}{}", url.trim_start_matches('/')))
        }
    }

    /// Records what the extension shows on its button and menus, or was granted.
    fn note(&self, method: &str, args: &[Value<'_>]) {
        let first = args.first().unwrap_or(&Value::Null);
        let mut catalog = self.profile.addons.borrow_mut();
        match method {
            "access" if self.private.is_none() => {
                let granted = |key| first.get(key).cloned().map(Value::into_owned);
                let (permissions, origins) = (granted("permissions"), granted("origins"));
                let same = |addon: &super::Addon, key, value: &Option<Value<'static>>| {
                    addon.access.get(key) == value.as_ref()
                        || addon.access.get(key).is_none()
                            && *value == Some(Value::Array(Vec::new()))
                };
                let known = catalog.get(&self.id).is_none_or(|addon| {
                    same(addon, "optionalPermissions", &permissions)
                        && same(addon, "optionalMatchPatterns", &origins)
                });
                if !known {
                    catalog.edit(&self.id, |addon| {
                        put(&mut addon.access, "optionalPermissions", permissions);
                        put(&mut addon.access, "optionalMatchPatterns", origins);
                    });
                }
                return;
            }
            "removal" => {
                let error = first.as_str().unwrap_or("removal failed");
                return catalog.fail(&self.id, error.to_owned());
            }
            _ => {}
        }
        let Some(addon) = catalog.get_mut(&self.id) else {
            return;
        };
        if let Some(change) = method.strip_prefix("debugger.") {
            let tab = (self.raw, number(first.get("tabId")).unwrap_or(-1));
            addon.debugs.retain(|known| *known != tab);
            if change == "attach" {
                addon.debugs.push(tab);
            }
            drop(catalog);
            return self.app.follow_debuggers();
        }
        if let Some(change) = method.strip_prefix("contextMenus.") {
            return super::menus::change(&mut addon.menus, self.raw, change, args);
        }
        let (tab, field, value) = if method == "action.setIcon" {
            let icon = first
                .get("path")
                .and_then(|p| manifest::icon(addon.path(), p));
            // An icon given as pixels stays the last one drawn from a file.
            let Some(icon) = icon else { return };
            let tab = number(first.get("tabId")).unwrap_or(-1);
            (tab, "iconDataURL", Some(string(&icon)))
        } else if let Some(change) = button(method, args) {
            change
        } else {
            return;
        };
        let raw = self.raw;
        if tab >= 0 && !addon.shown.iter().any(|s| (s.profile, s.tab) == (raw, tab)) {
            // The states of closed tabs go when a new tab brings its own.
            let loaded = self.app.loaded_tabs(self.profile, self.private);
            let open: Vec<_> = loaded
                .iter()
                .filter_map(super::placement::Loaded::number)
                .collect();
            addon
                .shown
                .retain(|s| s.profile != raw || s.tab < 0 || open.contains(&s.tab));
        }
        addon
            .shown
            .retain(|s| (s.profile, s.tab, s.field) != (raw, tab, field));
        addon.shown.extend(value.map(|value| Shown {
            profile: raw,
            tab,
            field,
            value,
        }));
        drop(catalog);
        self.app.publish_addons(self.profile);
    }

    fn show(&self, url: Option<&str>, kind: ViewKind) -> Answer {
        if let Some((window, url)) = self.window().zip(url) {
            window.show_extension(&self.id, url, kind).map_err(failed)?;
        }
        Ok(None)
    }

    fn close_panel(&self) -> Answer {
        if let Some(window) = self.window() {
            window.close_extension(&self.origin).map_err(failed)?;
        }
        Ok(None)
    }

    fn uninstall(&self, confirm: bool) -> Answer {
        if confirm {
            let name = {
                let catalog = self.profile.addons.borrow();
                let addon = catalog.get(&self.id);
                addon.map_or_else(String::new, |addon| addon.name().to_owned())
            };
            let (remove, cancel) = (say("Remove"), say("Cancel"));
            if !(outside().confirm(&name, "", &remove, &cancel)).map_err(failed)? {
                return Err("User canceled uninstall".into());
            }
        }
        self.app.uninstall(self.profile, &self.id);
        Ok(Some(NULL.into()))
    }

    fn answer(&self, method: &str, args: &[Value<'_>], reply: u64) -> Answer {
        let first = args.first();
        let null = Ok(Some(NULL.into()));
        match method {
            "tabs.create" => self.create_tab(first.unwrap_or(&Value::Null), reply),
            "tabs.duplicate" => {
                let (id, _) = self.tab(first)?;
                let url = self.profile.core.with_tabs(|tabs| {
                    let url = tabs.node(id)?.tab()?.get(Field::Url)?;
                    Some(url.to_owned())
                });
                let url = url.ok_or("The tab has no address")?;
                self.create_tab(&object(vec![("url", string(&url))]), reply)
            }
            "tabs.update" => self.update_tab(args, reply),
            "search.query" => {
                let query = first.unwrap_or(&Value::Null);
                let text = |key| query.get(key).and_then(Value::as_str);
                let settings = &self.app.profiles.home.settings;
                let url = press::search(settings, text("text").unwrap_or_default());
                if matches!(text("disposition"), Some("NEW_TAB" | "NEW_WINDOW")) {
                    let window = self.window().ok_or("No window is open")?;
                    self.open(&window, &url, true)?;
                    return null;
                }
                let (id, space) = self.tab(query.get("tabId"))?;
                let window = self.app.showing(space).pop();
                let window = window.ok_or("The tab's space is not on screen")?;
                window.navigate_tab(id, &url).map_err(failed)?;
                null
            }
            "tabs.remove" => {
                let ids = first.and_then(Value::as_array);
                let ids = ids
                    .or_else(|| first.map(std::slice::from_ref))
                    .unwrap_or_default();
                let tabs = ids.iter().map(|id| self.tab(Some(id)));
                let tabs = tabs.collect::<std::result::Result<Vec<_>, _>>()?;
                for (id, space) in tabs {
                    let window = self.app.showing(space).pop();
                    let window = window.ok_or("The tab's space is not on screen")?;
                    window.close_tabs([id]).map_err(failed)?;
                }
                null
            }
            "tabs.reload" | "tabs.goBack" | "tabs.goForward" => {
                let id = first.filter(|value| value.as_object().is_none());
                let (id, _) = self.tab(id)?;
                let go = match method {
                    "tabs.goBack" => Navigate::Go(-1),
                    "tabs.goForward" => Navigate::Go(1),
                    _ => Navigate::Reload,
                };
                let view = page::view(id).ok_or("The tab is not loaded")?;
                view.navigate(go).map_err(failed)?;
                null
            }
            "tabs.discard" => {
                let (id, _) = self.tab(first)?;
                let view = page::view(id).ok_or("The tab is not loaded")?;
                view.discard().map_err(failed)?;
                answer_tab(id, reply);
                Ok(None)
            }
            "tabs.setZoom" | "tabs.getZoom" => self.zoom(method, args),
            "tabs.setZoomSettings" => {
                let settings = args.iter().rfind(|value| value.as_object().is_some());
                let other = |key, usual| {
                    let value = settings.and_then(|settings| settings.get(key)?.as_str());
                    value.is_some_and(|value| value != usual)
                };
                if other("mode", "automatic") || other("scope", "per-origin") {
                    return Err("Lilo zooms a site as a whole".into());
                }
                null
            }
            "tabs.getZoomSettings" => {
                self.tab(first)?;
                Ok(Some(self.zoom_settings().to_string()))
            }
            "tabs.move" => self.move_tabs(args, reply),
            "tabs.highlight" => {
                let info = first.unwrap_or(&Value::Null);
                let space = self.space(info.get("windowId"))?;
                let wanted = info.get("tabs");
                let wanted = wanted.and_then(|tabs| tabs.as_array()?.first()).or(wanted);
                let wanted = number(wanted).ok_or("No tab at that index")?;
                let loaded = self.app.loaded_tabs(self.profile, self.private);
                let mut tabs = loaded.iter().filter(|tab| tab.place.space == space);
                let tab = tabs.find(|tab| tab.place.index == wanted);
                self.activate(tab.ok_or("No tab at that index")?.id, space)?;
                Ok(Some(self.describe(space).to_string()))
            }
            "windows.create" => {
                let url = first.and_then(|details| details.get("url"));
                let url = url.and_then(|url| url.as_array()?.first()).or(url);
                let url = url.and_then(Value::as_str).unwrap_or("about:blank");
                let window = self.window().ok_or("No window is open")?;
                self.open(&window, url, true)?;
                let space = window.space().ok_or("No window is open")?;
                Ok(Some(self.describe(space).to_string()))
            }
            "windows.remove" => {
                let space = self.space(first)?;
                let window = self.app.showing(space).pop();
                let window = window.ok_or("The window is not on screen")?;
                window.close().map_err(failed)?;
                null
            }
            "windows.get" => Ok(Some(self.describe(self.space(first)?).to_string())),
            "windows.getCurrent" | "windows.getLastFocused" => {
                Ok(Some(self.describe(self.space(None)?).to_string()))
            }
            "windows.getAll" => {
                let spaces = self.spaces().into_iter();
                let windows = spaces.map(|space| self.describe(space));
                Ok(Some(Value::Array(windows.collect()).to_string()))
            }
            "windows.update" => {
                let space = self.space(first)?;
                let focused = args.get(1).and_then(|changes| changes.get("focused"));
                if focused == Some(&Value::Bool(true))
                    && let Some(window) = self.app.showing(space).pop()
                {
                    window.window.focus();
                }
                Ok(Some(self.describe(space).to_string()))
            }
            "runtime.openOptionsPage" => {
                let window = self.window().ok_or("No window is open")?;
                window.open_options(&self.id).map_err(failed)?;
                null
            }
            "action.openPopup" => {
                let window = self.window().ok_or("No window is open")?;
                window.open_extension(&self.id).map_err(failed)?;
                null
            }
            "management.uninstallSelf" => {
                let confirm = args.get(1).and_then(|to| to.get("showConfirmDialog"));
                self.uninstall(confirm == Some(&Value::Bool(true)))
            }
            "permissions.request" => self.ask(first.unwrap_or(&Value::Null), reply),
            "permissions.addHostAccessRequest" | "permissions.removeHostAccessRequest" => {
                let details = first.unwrap_or(&Value::Null);
                let tab = number(details.get("tabId")).unwrap_or(self.tab);
                let origin = details.get("origin").and_then(Value::as_str);
                let mut catalog = self.profile.addons.borrow_mut();
                if let Some(addon) = catalog.get_mut(&self.id) {
                    addon
                        .requests
                        .retain(|&(raw, on, _)| (raw, on) != (self.raw, tab));
                    if method == "permissions.addHostAccessRequest" {
                        let origin = origin.ok_or("The tab has no site")?.to_owned();
                        addon.requests.push((self.raw, tab, origin));
                    }
                }
                drop(catalog);
                self.app.publish_addons(self.profile);
                null
            }
            "omnibox.setDefaultSuggestion" => {
                let text = first.and_then(|first| first.get("description")?.as_str());
                let mut catalog = self.profile.addons.borrow_mut();
                if let Some(addon) = catalog.get_mut(&self.id) {
                    text.unwrap_or_default().clone_into(&mut addon.suggestion);
                }
                drop(catalog);
                null
            }
            "omnibox.sendSuggestions" => {
                self.suggest(args);
                null
            }
            "runtime.sendNativeMessage" => self.native_message(args, reply),
            "tabs.group" | "tabs.ungroup" => self.regroup(method, first.unwrap_or(&Value::Null)),
            _ => match method
                .rsplit_once('.')
                .map_or("", |(namespace, _)| namespace)
            {
                "browsingData" => self.browsing_data(method, args, reply),
                "downloads" => self.downloads(method, args, reply),
                "identity" => self.identity(method, args, reply),
                "idle" | "power" | "system.cpu" | "system.display" | "system.memory"
                | "system.storage" => self.machine(method, args, reply),
                "notifications" => self.notices(method, args),
                "sessions" => self.sessions(method, args),
                "tabGroups" => self.groups(method, args),
                "topSites" => self.top_sites(),
                "tts" => self.speech(method, args),
                _ => Err(format!("{method} is not available")),
            },
        }
    }

    fn suggest(&self, args: &[Value<'_>]) {
        let catalog = self.profile.addons.borrow();
        let default = catalog.get(&self.id).map(|addon| &*addon.suggestion);
        let sessions = self.app.addons.omnibox.borrow();
        if let Some(session) = sessions.as_ref()
            && let Some(event) = session.suggestions(self.raw, &self.id, args, default)
        {
            chrome::send(session.window, &event);
        }
    }

    fn open(&self, window: &Rc<Host>, url: &str, active: bool) -> std::result::Result<Id, String> {
        let url = self.address(url)?;
        let core = window.core();
        let id = core.new_tab(window.id, &url, !active).map_err(failed)?;
        if active {
            window.show_tab(false).map_err(failed)?;
        } else {
            window.recent.note_background(id);
        }
        // Extensions know a tab by its page, even one in the background.
        window.view_for(Some(id)).map_err(failed)?;
        Ok(id)
    }

    fn create_tab(&self, details: &Value<'_>, reply: u64) -> Answer {
        let window = self.window().ok_or("No window is open")?;
        let url = details.get("url").and_then(Value::as_str);
        // The welcome pages of the extensions an import brings wait behind it.
        let active = details.get("active") != Some(&Value::Bool(false))
            && self.app.imports.covers.get() != Some(window.id);
        let id = self.open(&window, url.unwrap_or("about:blank"), active)?;
        if details.get("pinned") == Some(&Value::Bool(true)) {
            window.saved_tab("pinTab", Some(id), "").map_err(failed)?;
        } else if let Some(index) = number(details.get("index")) {
            self.place_at(id, index).map_err(failed)?;
        }
        answer_tab(id, reply);
        Ok(None)
    }

    fn update_tab(&self, args: &[Value<'_>], reply: u64) -> Answer {
        let named = args.first().filter(|value| value.as_object().is_none());
        let (id, space) = self.tab(named)?;
        let changes = args.iter().rfind(|value| value.as_object().is_some());
        let changes = changes.unwrap_or(&Value::Null);
        let flag = |key| match changes.get(key) {
            Some(Value::Bool(on)) => Some(*on),
            _ => None,
        };
        let window = self.app.showing(space).pop();
        if let Some(url) = changes.get("url").and_then(Value::as_str) {
            let url = self.address(url)?;
            let window = window.as_ref().ok_or("The tab's space is not on screen")?;
            window.navigate_tab(id, &url).map_err(failed)?;
        }
        if let Some(pinned) = flag("pinned") {
            let window = window.as_ref().ok_or("The tab's space is not on screen")?;
            let action = if pinned { "pinTab" } else { "unpinTab" };
            window.saved_tab(action, Some(id), "").map_err(failed)?;
        }
        if let Some(muted) = flag("muted") {
            let change = object(vec![
                ("tab", string(&format_id(id))),
                ("isMuted", Value::Bool(muted)),
            ]);
            let change = object(vec![
                ("action", string("tabs.runtime")),
                ("payload", change),
            ]);
            self.profile.core.handle(change.to_string().as_bytes());
            self.app
                .place_session(self.profile, self.private, self.raw, reply);
        }
        if flag("active") == Some(true) || flag("highlighted") == Some(true) {
            self.activate(id, space)?;
        }
        answer_tab(id, reply);
        Ok(None)
    }

    fn activate(&self, id: Id, space: Id) -> std::result::Result<(), String> {
        let window = self.app.showing(space).pop().or_else(|| self.window());
        let window = window.ok_or("No window is open")?;
        window.go_to_tab(id).map_err(failed)
    }

    fn zoom(&self, method: &str, args: &[Value<'_>]) -> Answer {
        let setting = method == "tabs.setZoom";
        let named = args.first().filter(|_| !setting || args.len() > 1);
        let (id, _) = self.tab(named)?;
        let shown = self.factor(id)?;
        if !setting {
            return Ok(Some(shown.to_string()));
        }
        let factor = args.last().and_then(Value::as_f64).unwrap_or_default();
        #[expect(clippy::cast_possible_truncation, reason = "a zoom in percent")]
        let delta = ((factor - shown) * 100.).round() as i32;
        // 0 asks for the usual zoom, and is also what a change of nothing would be.
        if factor == 0. || delta != 0 {
            let delta = if factor == 0. { 0 } else { delta };
            let zoomed = self
                .app
                .adjust_zoom(self.profile, self.private, &site(id)?, delta);
            zoomed.map_err(failed)?;
        }
        Ok(Some(NULL.into()))
    }

    /// The zoom of a loaded tab, which is its site's.
    fn factor(&self, id: Id) -> std::result::Result<f64, String> {
        Ok(self.profile.core.zoom_level(self.private, &site(id)?))
    }

    fn move_tabs(&self, args: &[Value<'_>], reply: u64) -> Answer {
        let first = args.first();
        let ids = first.and_then(Value::as_array);
        let several = ids.is_some();
        let ids = ids
            .or_else(|| first.map(std::slice::from_ref))
            .unwrap_or_default();
        let at = args
            .get(1)
            .and_then(|to| number(to.get("index")))
            .unwrap_or(-1);
        let mut moved = Vec::new();
        for id in ids {
            let offset = i32::try_from(moved.len()).unwrap_or_default();
            let (tab, _) = self.tab(Some(id))?;
            self.place_at(tab, if at < 0 { at } else { at + offset })
                .map_err(failed)?;
            moved.push((tab, id.clone().into_owned()));
        }
        if !several && let Some((tab, _)) = moved.first() {
            answer_tab(*tab, reply);
            return Ok(None);
        }
        let moved = moved.into_iter().map(|(_, id)| id).collect();
        Ok(Some(Value::Array(moved).to_string()))
    }

    /// Moves a tab among those of its section, before the one at `index`, or last.
    fn place_at(&self, id: Id, index: i32) -> Result<()> {
        self.profile.core.edit_tabs(|tabs, now| {
            let Some((space, section)) = tabs.node(id).map(|node| (node.space, node.section))
            else {
                return Ok(());
            };
            let mut order = crate::tabs::open_tabs(tabs, space);
            order.retain(|&tab| tab != id);
            let beside = |tab: &Id| {
                let node: Option<&Node> = tabs.node(*tab);
                node.is_some_and(|node| node.section == section && node.parent.is_none())
            };
            let before = usize::try_from(index).ok();
            let before = before
                .and_then(|index| order.get(index).copied())
                .filter(beside);
            let insert = Insert::Anchored {
                fallback: usize::MAX,
                before,
                after: None,
            };
            if section == Section::Bookmarked {
                tabs.move_to_bookmarked(id, insert, now)
            } else {
                tabs.move_item(id, None, section, insert, now)
            }
        })?;
        Ok(())
    }

    /// The spaces of the session: extensions see one window in each.
    fn spaces(&self) -> Vec<Id> {
        self.profile.core.with_tabs(|tabs| {
            let mine = |space: &lilo_store::tabs::Space, id| {
                space.props.private.then_some(id) == self.private
            };
            let spaces = tabs.spaces().filter(|&(id, space)| mine(space, id));
            spaces.map(|(id, _)| id).collect()
        })
    }

    /// The space a window's number names, else the one on screen.
    fn space(&self, window: Option<&Value<'_>>) -> std::result::Result<Id, String> {
        // -2 is Chrome's current window.
        if let Some(number) = number(window).filter(|&number| number != -2) {
            let mut spaces = self.spaces().into_iter();
            let space = spaces.find(|&space| super::placement::window_id(space) == number);
            return space.ok_or_else(|| format!("No window with id: {number}."));
        }
        let space = self.window().and_then(|window| window.space());
        space.ok_or_else(|| "No window is open".into())
    }

    /// Chrome's `windows.Window`, its tabs by number: the engine describes them.
    fn describe(&self, space: Id) -> Value<'static> {
        let window = self.app.showing(space).pop();
        let front = self.app.front().and_then(|front| front.space());
        let loaded = self.app.loaded_tabs(self.profile, self.private);
        let tabs = loaded.iter().filter(|tab| tab.place.space == space);
        let tabs = tabs
            .filter_map(super::placement::Loaded::number)
            .map(Value::Int)
            .collect();
        let state = match &window {
            Some(window) if window.window.is_fullscreen() => "fullscreen",
            Some(_) => "normal",
            None => "minimized",
        };
        let mut fields = vec![
            ("id", Value::Int(super::placement::window_id(space))),
            ("focused", Value::Bool(front == Some(space))),
            ("incognito", Value::Bool(self.private.is_some())),
            ("type", string("normal")),
            ("state", string(state)),
            ("alwaysOnTop", Value::Bool(false)),
            ("tabs", Value::Array(tabs)),
        ];
        if let Some(window) = window {
            let frame = window.window.frame();
            let frame = WindowApp::flip(frame).unwrap_or(frame);
            for (key, value) in [
                ("left", frame.x),
                ("top", frame.y),
                ("width", frame.width),
                ("height", frame.height),
            ] {
                #[expect(clippy::cast_possible_truncation, reason = "window geometry in points")]
                fields.push((key, Value::Int(value as i32)));
            }
        }
        object(fields)
    }

    /// Asks the user, in the window on screen; the response comes as `extensionPermissionResponse`.
    fn ask(&self, wanted: &Value<'_>, reply: u64) -> Answer {
        let window = self.window().ok_or("No window is open")?;
        let texts = |key| -> Vec<String> {
            let texts = wanted.get(key).and_then(Value::as_array);
            let texts = texts.unwrap_or_default().iter().filter_map(Value::as_str);
            texts.map(str::to_owned).collect()
        };
        let (permissions, origins) = (texts("permissions"), texts("origins"));
        let kind = if permissions.is_empty() {
            "matchPatterns"
        } else {
            "permissions"
        };
        let shared = &self.app.addons;
        let request = shared.asked.get() + 1;
        shared.asked.set(request);
        shared.asks.borrow_mut().push((request, reply));
        let catalog: std::cell::Ref<'_, Catalog> = self.profile.addons.borrow();
        let name = catalog.get(&self.id).map_or("", |addon| addon.name());
        let event = event(
            "extensionPermissionRequested",
            vec![
                ("requestId", string(&request.to_string())),
                ("extensionId", string(&self.id)),
                ("extensionName", string(name)),
                ("permissions", list(&permissions)),
                ("origins", list(&origins)),
                ("type", string(kind)),
            ],
        );
        drop(catalog);
        chrome::send(window.id, &event);
        Ok(None)
    }
}
