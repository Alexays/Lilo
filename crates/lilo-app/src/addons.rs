//! User-selected unpacked extensions for the current profile. Only the
//! picker and trusted Rust callers supply directories. Chrome sends an ID.
mod installed;
mod manifest;
#[cfg(test)]
mod tests;
use super::{Browser, Core, Host, Result};
use lilo_core::{chrome, extensions};
use std::path::Path;
use stitch_sdk::{
    ProfileEvent, ViewHandle, ViewKind,
    json::{self, Value},
};

struct Addon {
    id: String,
    path: String,
    name: String,
    version: String,
    popup: Option<String>,
    origin: Option<String>,
}

pub(super) struct Catalog {
    installed: installed::Installed,
    items: Vec<Addon>,
}

impl Catalog {
    pub(super) fn count(&self) -> usize {
        let items = &self.items;
        items.len() - usize::from(items.last().is_some_and(|item| item.origin.is_none()))
    }

    pub(super) fn names(&self) -> Vec<&str> {
        self.items.iter().map(|item| &*item.name).collect()
    }

    /// The chrome's list of the profile's extensions.
    pub(super) fn list(&self) -> Vec<u8> {
        let items = &self.items;
        let mut out = br#"{"event":"extensionsChanged","ids":["#.to_vec();
        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                out.push(b',');
            }
            json::string(&mut out, &item.id);
        }
        out.extend_from_slice(br#"],"extensions":["#);
        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                out.push(b',');
            }
            out.extend_from_slice(br#"{"id":"#);
            json::string(&mut out, &item.id);
            out.extend_from_slice(br#","name":"#);
            json::string(&mut out, &item.name);
            out.extend_from_slice(br#","version":"#);
            json::string(&mut out, &item.version);
            out.extend_from_slice(br#","isUnpacked":true,"isEnabled":true,"hasPopup":"#);
            let popup = item.popup.is_some();
            out.extend_from_slice(if popup { b"true" } else { b"false" });
            out.push(b'}');
        }
        out.extend_from_slice(b"]}");
        out
    }

    pub(super) fn update(&mut self, core: &Core, update: ProfileEvent) {
        for event in update.events {
            let failed = event.error_domain != 0 || event.name.is_empty();
            if !extensions::handle_done(update.profile, event.id, &event.name, failed) {
                continue;
            }
            if failed {
                self.items.pop();
            } else if let Some(item) = self.items.last_mut() {
                item.origin = Some(event.name);
                self.installed.confirm(item);
                core.tell(None, &self.list());
            }
            self.resume(update.profile);
        }
    }

    fn submit(&mut self, profile: u64, item: Addon, resume: bool) -> Result<()> {
        self.items.push(item);
        let mut wanted = vec![b'['];
        for (i, item) in self.items.iter().enumerate() {
            if i > 0 {
                wanted.push(b',');
            }
            wanted.extend_from_slice(br#"{"id":"#);
            json::string(&mut wanted, &item.id);
            wanted.extend_from_slice(br#","path":"#);
            json::string(&mut wanted, &item.path);
            if resume && item.origin.is_none() {
                wanted.extend_from_slice(br#","resume":true"#);
            }
            wanted.extend_from_slice(br#","access":{"mode":"withheld"}}"#);
        }
        wanted.push(b']');
        extensions::sync_extensions(profile, &wanted);
        if !extensions::has_extensions(profile) {
            self.items.pop();
            return Err("Extension submission failed".into());
        }
        Ok(())
    }
}

impl Browser {
    pub fn load_unpacked(&self, path: &Path) -> Result<String> {
        let profile = self.front().profile();
        profile.addons().load(profile.web.raw(), path)
    }
    pub fn extension_ready(&self, id: &str) -> bool {
        self.front()
            .profile()
            .addons()
            .items
            .iter()
            .any(|e| e.id == id && e.origin.is_some())
    }
    pub fn extension_view(&self) -> Option<ViewHandle> {
        self.front().extension.view()
    }
}

impl Host {
    pub(super) fn pick_extension(&self) -> Result<()> {
        if let Some(path) = Core::pick_folder()? {
            let profile = self.profile();
            profile.addons().load(profile.web.raw(), &path)?;
        }
        Ok(())
    }

    pub(super) fn open_extension(&self, id: &str) -> Result<()> {
        let profile = self.profile();
        let catalog = profile.addons();
        let Some(item) = catalog.items.iter().find(|item| item.id == id) else {
            return Ok(());
        };
        let Some(origin) = &item.origin else {
            return Ok(());
        };
        let info = extensions::side_panel_info_json(profile.web.raw(), id, None);
        let info = json::parse(&info)?;
        let popup = item
            .popup
            .as_deref()
            .filter(|_| info.get("openOnActionClick") != Some(&Value::Bool(true)));
        let popup_url;
        let (url, kind) = if let Some(path) = popup {
            popup_url = format!(
                "chrome-extension://{origin}/{}",
                path.trim_start_matches('/')
            );
            (popup_url.as_str(), ViewKind::Popup)
        } else if let Some(url) = info.get("url").and_then(Value::as_str) {
            (url, ViewKind::SidePanel)
        } else {
            return Ok(());
        };
        drop(catalog);
        self.extension.open(self, url, kind)?;
        self.focus(&self.extension)?;
        let mut out = br#"{"event":"extensionSurfaceChanged","id":"#.to_vec();
        json::string(&mut out, id);
        if kind == ViewKind::SidePanel {
            out.extend_from_slice(br#","panel":true"#);
        }
        out.push(b'}');
        chrome::send(self.id, &out);
        Ok(())
    }
}
