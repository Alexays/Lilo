//! What the interface and the menus ask of extensions.
use super::{
    Addon, Catalog, Host, Path, Result, Value,
    calls::acknowledge,
    manifest::{Command, confirm_install},
    object, put, string,
    updates::is_store_id,
};
use crate::{
    history::host_of,
    menus, page,
    profiles::Profile,
    shortcuts::combo,
    tabs::{message, plain},
    windows::App,
    words::say,
};
use lilo_core::{
    chrome,
    extensions::{answer_reply, send_event, side_panel_info_json, stitch_id},
    handler::{Core, tabs::parse_id},
    outside::outside,
};
use std::rc::Rc;
use stitch_sdk::{
    ProfileHandle, ViewHandle, ViewKind, json,
    window::{MenuAction, MenuItem},
};

/// The engine's id of an extension that runs.
pub(super) fn running(profile: u64, id: &str) -> Option<String> {
    stitch_id(profile, id).filter(|id| !id.is_empty())
}

/// Hosts as the records keep them: no scheme, path or `www.`, each once.
fn sites(hosts: &[Value<'_>]) -> Vec<String> {
    let mut sites = Vec::new();
    for host in hosts.iter().filter_map(Value::as_str) {
        let host = host.trim().to_lowercase();
        let host = host.split_once("://").map_or(&*host, |(_, rest)| rest);
        let host = host.split(['/', '?', '#']).next().unwrap_or_default();
        let host = host.strip_prefix("www.").unwrap_or(host).to_owned();
        if host.contains('.') && !sites.contains(&host) {
            sites.push(host);
        }
    }
    sites
}

impl App {
    /// Runs what the records of a profile say after a change of them, and shows it.
    pub(crate) fn follow_addons(&self, profile: &Rc<Profile>) {
        self.profiles.sync_addons(profile, false);
        self.publish_addons(profile);
    }

    /// Brings every window up to what the extensions of a profile are, and ends the actions their loads settle.
    pub(super) fn publish_addons(&self, profile: &Rc<Profile>) {
        let Some(raw) = profile.web_raw() else {
            return;
        };
        let mut ended = Vec::new();
        for item in &mut profile.addons.borrow_mut().items {
            if (running(raw, &item.id).is_some() || !item.error.is_empty())
                && let Some(action) = item.pending.take()
            {
                ended.push((item.id.clone(), action, item.error.clone()));
            }
        }
        self.follow_debuggers();
        self.follow_panels();
        for window in self.windows() {
            if Rc::ptr_eq(&window.profile(), profile) {
                window.close_stopped().unwrap_or_else(Host::alert);
                window.list_addons();
            } else if window.addons.other.get() == Some(profile.core.profile_id()) {
                window.list_other(&profile.addons.borrow(), Some(raw));
            }
        }
        for (id, action, error) in ended {
            let runs = error.is_empty();
            if matches!(action, "update" | "reinstall") {
                profile.addons.borrow_mut().settle_update(&id, runs);
                if !runs {
                    self.follow_addons(profile);
                }
            }
            let owner = profile.core.profile_id();
            let error = (!runs).then_some(&*error);
            let told = action == "install" && self.end_install(owner, &id, error);
            if action != "reinstall" && !told {
                acknowledge(&id, action, error);
            }
        }
    }

    /// Tells every window which extensions debug a tab, when that changed. One the engine stopped debugs none.
    pub(crate) fn follow_debuggers(&self) {
        let mut debuggers = Vec::new();
        for profile in self.profiles.opened() {
            let mut catalog = profile.addons.borrow_mut();
            let owner = catalog.owner.clone();
            for addon in &mut catalog.items {
                let id = &addon.id;
                addon.debugs.retain(|&(raw, _)| running(raw, id).is_some());
                if !addon.debugs.is_empty() {
                    debuggers.push((addon.name().to_owned(), format!("{owner}/{id}")));
                }
            }
        }
        debuggers.sort_unstable();
        if *self.addons.debuggers.borrow() != debuggers {
            chrome::broadcast(&debugging(&debuggers));
            self.addons.debuggers.replace(debuggers);
        }
        self.release_stopped();
    }

    /// Ends every debugging of the extension `owner` names as `extensionDebuggers` does.
    fn cancel_debugging(&self, owner: &str) -> Result<()> {
        let Some((profile, id)) = owner.split_once('/') else {
            return Ok(());
        };
        let mut opened = self.profiles.opened().into_iter();
        let profile = opened.find(|known| known.addons.borrow().owner == profile);
        let mut sessions: Vec<u64> = profile.map_or_else(Vec::new, |profile| {
            let catalog = profile.addons.borrow();
            let addon = catalog.get(id);
            addon.map_or_else(Vec::new, |addon| {
                addon.debugs.iter().map(|(raw, _)| *raw).collect()
            })
        });
        sessions.dedup();
        for raw in sessions {
            if let Some(origin) = running(raw, id) {
                ProfileHandle::from_raw(raw).detach_extension_debugger(&origin)?;
            }
        }
        Ok(())
    }

    pub(super) fn enable_addon(&self, profile: &Rc<Profile>, id: &str, on: bool) {
        profile.addons.borrow_mut().edit(id, |addon| {
            put(&mut addon.record, "enabled", Some(Value::Bool(on)));
            if on {
                addon.pending = Some("enable");
                addon.refresh();
            }
        });
        self.follow_addons(profile);
        if !on {
            acknowledge(id, "disable", None);
        }
    }

    pub(super) fn uninstall(&self, profile: &Rc<Profile>, id: &str) {
        let removed = profile.addons.borrow_mut().remove(id);
        if removed.is_some() {
            for action in ["userScripts.removeAll", "extensionSettings.removeAll"] {
                let ask = message(action, &[("owner", id)]);
                profile.core.handle(ask.as_bytes());
            }
        }
        self.follow_addons(profile);
        acknowledge(id, "uninstall", None);
    }

    /// Reads the folder of an extension again and runs what it holds now.
    fn reload(&self, profile: &Rc<Profile>, id: &str) {
        let exclude = |addon: &mut Addon| "reloading".clone_into(&mut addon.error);
        if let Some(addon) = profile.addons.borrow_mut().get_mut(id) {
            exclude(addon);
        }
        self.profiles.sync_addons(profile, false);
        if let Some(addon) = profile.addons.borrow_mut().get_mut(id) {
            addon.pending = Some("reload");
            addon.refresh();
        }
        self.follow_addons(profile);
    }

    /// The keys of the front window's extensions, as hidden items of the menu bar; an action of Lilo keeps its own.
    pub(crate) fn extension_keys(&self) -> Result<()> {
        let Some(front) = self.front() else {
            return Ok(());
        };
        let Ok(session) = front.session(front.private_space()) else {
            return Ok(());
        };
        let raw = session.raw();
        let profile = front.profile();
        let mut items = Vec::new();
        let mut shortcuts = self.shortcuts.borrow_mut();
        for addon in &profile.addons.borrow().items {
            let Some(manifest) = addon.manifest.as_ref() else {
                continue;
            };
            if running(raw, &addon.id).is_none() {
                continue;
            }
            for (command, key, modifiers) in manifest.keys(addon.access.get("commandShortcuts")) {
                let shortcut = Command::shortcut(&key, modifiers);
                let combo = shortcut.as_ref().and_then(combo);
                if combo.is_none_or(|combo| shortcuts.owner(&combo).is_some()) {
                    continue;
                }
                let run = [("id", &*addon.id), ("command", &*command.id)];
                let title = Some(&*command.title).filter(|title| !title.is_empty());
                items.push(MenuItem::Item {
                    title: title.unwrap_or_else(|| addon.name()).to_owned(),
                    action: MenuAction::Command(message("extensionCommand", &run)),
                    shortcut,
                    enabled: true,
                    checked: false,
                    hidden: true,
                    icon: None,
                    tooltip: None,
                    alternate: false,
                });
            }
        }
        if shortcuts.extensions != items {
            shortcuts.extensions = items;
            if let Some(runtime) = self.runtime() {
                runtime.set_menu_bar(&menus::bar(&shortcuts))?;
            }
        }
        drop(shortcuts);
        Ok(())
    }

    /// What already has the keys someone wants for a command.
    fn keys_owner(
        &self,
        catalog: &Catalog,
        wanted: (&str, &str),
        key: &str,
        modifiers: u32,
    ) -> Option<String> {
        let shortcut = Command::shortcut(key, modifiers)?;
        let shortcuts = self.shortcuts.borrow();
        if let Some(owner) = combo(&shortcut).and_then(|combo| shortcuts.owner(&combo)) {
            return Some(owner.title.clone());
        }
        drop(shortcuts);
        let mut items = catalog.items.iter().filter(|item| item.enabled());
        let owner = items.find(|item| {
            let Some(manifest) = &item.manifest else {
                return false;
            };
            let keys = manifest.keys(item.access.get("commandShortcuts"));
            keys.iter().any(|(command, known, held)| {
                (&*item.id, &*command.id) != wanted
                    && *held == modifiers
                    && known.eq_ignore_ascii_case(key)
            })
        });
        owner.map(|owner| owner.name().to_owned())
    }
}

impl Host {
    /// What extensions call the tab on screen.
    pub(super) fn extension_tab(&self) -> Option<i32> {
        let state = page::view(self.active()?)?.state().ok()?;
        state.extension_tab_id()?.try_into().ok()
    }

    /// Hands the interface what changed in the rows of its extensions.
    pub(crate) fn list_addons(&self) {
        let private = self.private_space();
        let Ok(session) = self.session(private) else {
            return;
        };
        if !self.ready.get() {
            return;
        }
        let tab = self.extension_tab().unwrap_or(-1);
        self.addons.tab.set(tab);
        let profile = self.profile();
        let Some(live) = profile.web_raw() else {
            return;
        };
        let catalog = profile.addons.borrow();
        let rows = catalog.rows(Some(live), session.raw(), tab);
        let check = catalog.update_check(&self.app.addons.look.borrow());
        drop(catalog);
        let downloads = self.app.shows_downloads(session.raw());
        let update = self
            .addons
            .update(rows, private, self.space(), check, downloads);
        if let Some(event) = update {
            chrome::send(self.id, &event);
        }
        if self.app.front().is_some_and(|front| front.id == self.id) {
            self.app.extension_keys().unwrap_or_else(Self::alert);
        }
    }

    /// Hands the settings every row of a profile the window does not show.
    fn list_other(&self, catalog: &Catalog, live: Option<u64>) {
        let rows = catalog.rows(live, live.unwrap_or_default(), -1).into_iter();
        let event = super::event(
            "profileExtensionsLoaded",
            vec![
                ("profileId", string(&catalog.owner)),
                ("live", Value::Bool(live.is_some())),
                (
                    "extensions",
                    Value::Array(rows.map(|(_, row)| row).collect()),
                ),
            ],
        );
        chrome::send(self.id, &event);
    }

    /// Shows a page of an extension over the window or beside its page.
    pub(super) fn show_extension(&self, id: &str, url: &str, kind: ViewKind) -> Result<()> {
        // The interface gives it the keys as it draws its place: Stitch drops them before.
        if !self.extension.open(self, url, kind, 0)? {
            self.focus(&self.extension)?;
        }
        let mut fields = vec![("id", string(id))];
        if kind == ViewKind::SidePanel {
            fields.push(("panel", Value::Bool(true)));
        }
        chrome::send(self.id, &super::event("extensionSurfaceChanged", fields));
        Ok(())
    }

    /// Closes the page of an extension that no longer runs.
    fn close_stopped(&self) -> Result<()> {
        let Some(view) = self.extension.view() else {
            return Ok(());
        };
        let raw = self.session(self.private_space())?.raw();
        let state = view.state()?;
        let profile = self.profile();
        let runs = profile.addons.borrow().items.iter().any(|addon| {
            running(raw, &addon.id).is_some_and(|origin| state.url().contains(&origin))
        });
        if runs {
            return Ok(());
        }
        self.dismiss(&self.extension, Self::EXTENSION_CLOSED, Some(self.page()))
    }

    /// Closes the page of the extension the engine calls `origin`; false when it shows none.
    pub(super) fn close_extension(&self, origin: &str) -> Result<bool> {
        let own = format!("chrome-extension://{origin}/");
        let state = self.extension.view().map(ViewHandle::state).transpose()?;
        let shown = state.is_some_and(|state| state.url().starts_with(&own));
        if shown {
            self.dismiss(&self.extension, Self::EXTENSION_CLOSED, Some(self.page()))?;
        }
        Ok(shown)
    }

    /// What a click on an extension's button does: its panel, its popup, or its own handler.
    pub(super) fn open_extension(&self, id: &str) -> Result<()> {
        let session = self.session(self.private_space())?.raw();
        let Some(origin) = running(session, id) else {
            return Ok(());
        };
        if self.close_extension(&origin)? {
            return Ok(());
        }
        let profile = self.profile();
        let manifest = |catalog: &Catalog| {
            let manifest = catalog.get(id)?.manifest.as_ref()?;
            Some((manifest.action, manifest.popup.clone()))
        };
        let Some((action, popup)) = manifest(&profile.addons.borrow()) else {
            return Ok(());
        };
        let tab = self.extension_tab();
        let info = side_panel_info_json(session, id, tab);
        let info = json::parse(&info)?;
        let panel = info.get("url").and_then(Value::as_str);
        if let Some(url) =
            panel.filter(|_| !action || info.get("openOnActionClick") == Some(&Value::Bool(true)))
        {
            return self.show_extension(id, url, ViewKind::SidePanel);
        }
        if let Some(tab) = tab {
            // The engine grants the tab to the extension, then asks back for the popup it has there.
            send_event(session, id, "action.onClicked", &format!("[{tab}]"));
        } else if let Some(popup) = popup {
            let popup = popup.trim_start_matches('/');
            let url = format!("chrome-extension://{origin}/{popup}");
            self.show_extension(id, &url, ViewKind::Popup)?;
        }
        Ok(())
    }

    fn options(&self, id: &str) -> Option<String> {
        let profile = self.profile();
        let catalog = profile.addons.borrow();
        catalog.get(id)?.manifest.as_ref()?.options.clone()
    }

    pub(crate) fn has_options(&self, id: &str) -> bool {
        self.options(id).is_some()
    }

    pub(super) fn open_options(&self, id: &str) -> Result<()> {
        let session = self.session(self.private_space())?.raw();
        let options = self.options(id);
        if let Some((origin, options)) = running(session, id).zip(options) {
            let options = options.trim_start_matches('/');
            self.new_tab(&format!("chrome-extension://{origin}/{options}"), false)?;
        }
        Ok(())
    }

    /// Installs the extension of a folder or of a page of the store, once the user read what it can do.
    fn install(&self, path: &str) -> Result<()> {
        if path.starts_with("https://") {
            let Some(id) = path.rsplit('/').find(|part| is_store_id(part)) else {
                let error = say("Failed to download extension: %@").replace("%@", path);
                acknowledge(path, "install", Some(&error));
                return Ok(());
            };
            let own = id.to_owned();
            let done = move |error: Option<&str>| acknowledge(&own, "install", error);
            let profile = self.profile();
            (self.app).install_from_store(&profile, id, true, Box::new(done));
            return Ok(());
        }
        let dir = Path::new(path);
        let manifest = super::Manifest::read(dir)?;
        if !confirm_install(&manifest.name, &manifest.permissions, &manifest.hosts)? {
            acknowledge(path, "install", Some(""));
            return Ok(());
        }
        let profile = self.profile();
        let mut catalog = profile.addons.borrow_mut();
        let id = catalog.add(dir)?;
        if let Some(addon) = catalog.get_mut(&id) {
            addon.pending = Some("install");
        }
        drop(catalog);
        self.app.follow_addons(&profile);
        Ok(())
    }

    /// The profile a command of the settings names, opened if it was not, else the window's.
    fn addons_of(&self, payload: &Value<'_>) -> Result<Rc<Profile>> {
        let profiles = &self.app.profiles;
        let named = payload.get("profileId").and_then(Value::as_str);
        let named = named.and_then(parse_id);
        match named.filter(|&id| profiles.home.has_profile(id)) {
            Some(id) => profiles.load(id, self.app.started.get()),
            None => Ok(self.profile()),
        }
    }

    /// Runs a command about extensions; false for another.
    pub(crate) fn addon_action(&self, action: &str, payload: &Value<'_>) -> Result<bool> {
        let text = |key| payload.get(key).and_then(Value::as_str).unwrap_or_default();
        let id = text("id");
        let allowed = || {
            Some(Value::Bool(
                payload.get("allowed").is_some_and(Value::truthy),
            ))
        };
        match action {
            "loadUnpackedExtension" => {
                if let Some(path) = Core::pick_folder()? {
                    self.install(path.to_str().ok_or("Invalid extension path")?)?;
                }
            }
            "installExtension" => self.install(text("path"))?,
            "openExtensionPopup" => self.open_extension(id)?,
            "openExtensionOptions" => self.open_options(id)?,
            "extensionCommand" => {
                let command = text("command");
                if command == "_execute_action" {
                    self.open_extension(id)?;
                } else {
                    let session = self.session(self.private_space())?.raw();
                    let tab = self.extension_tab().map_or(Value::Null, Value::Int);
                    let args = Value::Array(vec![string(command), tab]).to_string();
                    send_event(session, id, "commands.onCommand", &args);
                }
            }
            "extensionMenuItem" => self.choose_extension_item(id, payload, None)?,
            "showExtensionContextMenu" => self.show_context_menu(action, payload)?,
            "enableExtension" | "disableExtension" => {
                let profile = self.addons_of(payload)?;
                self.app
                    .enable_addon(&profile, id, action == "enableExtension");
            }
            "uninstallExtension" => self.app.uninstall(&self.addons_of(payload)?, id),
            "reloadExtension" => self.app.reload(&self.addons_of(payload)?, id),
            "updateExtension" => App::update_extension(&self.addons_of(payload)?, id),
            "checkExtensionUpdates" => self.app.look_for_extension_updates()?,
            "getExtensionDebuggers" => {
                let event = debugging(&self.app.addons.debuggers.borrow());
                chrome::send(self.id, &event);
            }
            "cancelExtensionDebugging" => self.app.cancel_debugging(id)?,
            "setExtensionSiteAccess" | "setExtensionPrivateAccess" | "setExtensionUserScripts" => {
                let (key, value) = match action {
                    "setExtensionPrivateAccess" => ("allowsPrivateAccess", allowed()),
                    "setExtensionUserScripts" => ("allowsUserScripts", allowed()),
                    _ => {
                        let hosts = payload.get("hosts").and_then(Value::as_array);
                        ("hosts", hosts.map(|hosts| super::list(&sites(hosts))))
                    }
                };
                let profile = self.addons_of(payload)?;
                let change = |addon: &mut Addon| put(&mut addon.access, key, value);
                profile.addons.borrow_mut().edit(id, change);
                self.app.follow_addons(&profile);
            }
            "setExtensionCommandShortcut" => self.set_command_keys(id, payload)?,
            "getProfileExtensions" => {
                let known = parse_id(text("profileId"));
                let profiles = &self.app.profiles;
                let other = known.filter(|&other| {
                    other != self.core().profile_id() && profiles.home.has_profile(other)
                });
                self.addons.other.set(other);
                let Some(other) = other else { return Ok(true) };
                let mut opened = profiles.opened().into_iter();
                let mut profile = opened.find(|profile| profile.core.profile_id() == other);
                if profile.is_none() && payload.get("live").is_some_and(Value::truthy) {
                    profile = Some(profiles.load(other, self.app.started.get())?);
                }
                if let Some(profile) = profile {
                    self.list_other(&profile.addons.borrow(), profile.web_raw());
                } else {
                    self.list_other(&Catalog::open(&profiles.home, other), None);
                }
            }
            "acceptExtensionHostAccessRequest" => self.accept_site(id)?,
            "extensionPermissionResponse" => {
                let request = text("requestId").parse::<u64>().ok();
                let mut asks = self.app.addons.asks.borrow_mut();
                let at = asks.iter().position(|(known, _)| Some(*known) == request);
                let reply = at.map(|at| asks.remove(at).1);
                drop(asks);
                if let Some(reply) = reply {
                    let granted = payload.get("granted").is_some_and(Value::truthy);
                    answer_reply(reply, true, if granted { "true" } else { "false" });
                }
            }
            "getExtensionDiagnostics" => self.list_diagnostics(),
            "clearExtensionDiagnostics" => {
                self.profile().addons.borrow_mut().log.clear();
                self.list_diagnostics();
                self.completed(action, "Extension diagnostics cleared", true);
            }
            "copyExtensionDiagnostics" => {
                let copied = outside()
                    .copy(&plain(&log(&self.profile().addons.borrow())))
                    .is_ok();
                let told = if copied {
                    "Extension diagnostics copied"
                } else {
                    "Unable to copy extension diagnostics"
                };
                self.completed(action, told, copied);
            }
            "omniboxInputStarted"
            | "omniboxInputChanged"
            | "omniboxInputEntered"
            | "omniboxInputCancelled"
            | "omniboxDeleteSuggestion" => self.omnibox(action, payload)?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn list_diagnostics(&self) {
        let entries = self.profile().addons.borrow().log.clone();
        let entries = vec![("entries", Value::Array(entries))];
        chrome::send(
            self.id,
            &super::event("extensionDiagnosticsLoaded", entries),
        );
    }

    pub(crate) fn completed(&self, action: &str, told: &str, done: bool) {
        let fields = vec![
            ("action", string(action)),
            ("message", string(&say(told))),
            ("level", string(if done { "success" } else { "error" })),
        ];
        chrome::send(self.id, &super::event("settingsActionCompleted", fields));
    }

    fn set_command_keys(&self, id: &str, payload: &Value<'_>) -> Result<()> {
        let text = |key| payload.get(key).and_then(Value::as_str).unwrap_or_default();
        let (command, key) = (text("command"), text("key"));
        let modifiers = payload.get("modifiers").and_then(Value::as_i64);
        let modifiers = modifiers.and_then(|n| u32::try_from(n).ok());
        let modifiers = modifiers.unwrap_or_default();
        let profile = self.addons_of(payload)?;
        let mut catalog = profile.addons.borrow_mut();
        let owner = self.app.keys_owner(&catalog, (id, command), key, modifiers);
        if owner.is_none() {
            catalog.edit(id, |addon| {
                let known = addon.access.get("commandShortcuts").cloned();
                let mut chosen = known.unwrap_or(Value::Object(Vec::new()));
                let mut keys = object(vec![("modifiers", Value::Number(modifiers.into()))]);
                let key = Some(key).filter(|key| !key.is_empty());
                put(&mut keys, "key", key.map(string));
                put(&mut chosen, command, Some(keys));
                put(&mut addon.access, "commandShortcuts", Some(chosen));
            });
        }
        drop(catalog);
        self.app.publish_addons(&profile);
        acknowledge(id, "shortcut", owner.as_deref());
        Ok(())
    }

    /// Lets an extension on the site of the tab it asked for.
    fn accept_site(&self, id: &str) -> Result<()> {
        let session = self.session(self.private_space())?.raw();
        let tab = self.extension_tab().unwrap_or(-1);
        let profile = self.profile();
        let mut catalog = profile.addons.borrow_mut();
        let Some(addon) = catalog.get_mut(id) else {
            return Ok(());
        };
        let mine = |(at, on, _): &(u64, i32, String)| (*at, *on) == (session, tab);
        let Some(at) = addon.requests.iter().position(mine) else {
            return Ok(());
        };
        let (.., origin) = addon.requests.swap_remove(at);
        if let Some((mut hosts, site)) = addon.hosts().zip(host_of(&origin)) {
            hosts.extend(sites(&[string(&site)]));
            catalog.edit(id, |addon| {
                put(&mut addon.access, "hosts", Some(super::list(&hosts)));
            });
        }
        drop(catalog);
        self.app.follow_addons(&profile);
        Ok(())
    }
}

fn debugging(debuggers: &[(String, String)]) -> Vec<u8> {
    let rows = debuggers
        .iter()
        .map(|(name, id)| object(vec![("id", string(id)), ("name", string(name))]));
    let rows = vec![("debuggers", Value::Array(rows.collect()))];
    super::event("extensionDebuggers", rows)
}

/// The diagnostics as text, one a line.
fn log(catalog: &Catalog) -> String {
    let lines = catalog.log.iter().map(|entry| {
        let text = |key| entry.get(key).and_then(Value::as_str).unwrap_or_default();
        let (id, level, message) = (text("extensionId"), text("level"), text("message"));
        let name = catalog.get(id).map_or("", Addon::name);
        format!("[{level}] {name} ({id}): {message}")
    });
    lines.collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sites_are_hosts_each_once() {
        let typed = [
            "https://www.a.example/x",
            "A.example",
            "b.example",
            "word",
            "",
        ];
        let typed: Vec<_> = typed.iter().map(|host| string(host)).collect();
        assert_eq!(sites(&typed), ["a.example", "b.example"]);
    }
}
