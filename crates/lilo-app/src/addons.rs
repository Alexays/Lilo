//! User-selected unpacked extensions for the current profile. Only the
//! picker and trusted Rust callers supply directories. Chrome sends an ID.
mod installed;
mod manifest;
#[cfg(test)]
mod tests;
use super::{Browser, Host, Result, WINDOW};
use lilo_core::{chrome, extensions};
use std::{cell::RefCell, path::Path, sync::mpsc::Receiver};
use stitch_sdk::{
    ProfileEvent, ViewHandle, ViewKind,
    json::{self, Value},
    window::{Dialog, FileDialogOptions},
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
    events: Receiver<ProfileEvent>,
    items: RefCell<Vec<Addon>>,
}

impl Catalog {
    pub(super) fn count(&self) -> usize {
        let items = self.items.borrow();
        items.len() - usize::from(items.last().is_some_and(|item| item.origin.is_none()))
    }

    fn announce(&self) {
        let items = self.items.borrow();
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
        drop(items);
        chrome::send(WINDOW, &out);
    }

    // Only one new directory is submitted per sync. The host owns the completion tag.
    pub(super) fn finish(&self) {
        for update in self.events.try_iter() {
            for event in update.events {
                let failed = event.error_domain != 0 || event.name.is_empty();
                if !extensions::handle_done(update.profile, event.id, &event.name, failed) {
                    continue;
                }
                if failed {
                    self.items.borrow_mut().pop();
                    self.announce();
                } else if let Some(item) = self.items.borrow_mut().last_mut() {
                    item.origin = Some(event.name);
                    self.installed.confirm(item);
                }
                self.resume();
            }
        }
    }

    fn submit(&self, item: Addon, resume: bool) -> Result<()> {
        let mut items = self.items.borrow_mut();
        items.push(item);
        let mut wanted = vec![b'['];
        for (i, item) in items.iter().enumerate() {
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
        drop(items);
        let profile = self.installed.profile;
        extensions::sync_extensions(profile, &wanted);
        if !extensions::has_extensions(profile) {
            self.items.borrow_mut().pop();
            return Err("Extension submission failed".into());
        }
        self.announce();
        Ok(())
    }
}

impl Browser<'_> {
    pub fn load_unpacked(&self, path: &Path) -> Result<String> {
        self.host.addons.load(path)
    }
    pub fn extension_ready(&self, id: &str) -> bool {
        self.host.addons.finish();
        let items = self.host.addons.items.borrow();
        items.iter().any(|e| e.id == id && e.origin.is_some())
    }
    pub fn extension_view(&self) -> Option<ViewHandle> {
        self.host.extension.view()
    }
}

impl Host {
    pub(super) fn pick_extension(&self) -> Result<()> {
        let paths = Dialog::open_file(&FileDialogOptions {
            can_choose_directories: true,
            can_choose_files: false,
            ..FileDialogOptions::default()
        })?;
        if let Some(path) = paths.first() {
            self.addons.load(path)?;
        }
        Ok(())
    }

    pub(super) fn open_extension(&self, id: &str) -> Result<()> {
        let items = self.addons.items.borrow();
        let Some(item) = items.iter().find(|item| item.id == id) else {
            return Ok(());
        };
        let Some(origin) = &item.origin else {
            return Ok(());
        };
        let info = extensions::side_panel_info_json(self.profile.raw(), id, None);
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
        drop(items);
        self.extension.open(self, url, kind)?;
        self.focus(&self.extension)?;
        let mut out = br#"{"event":"extensionSurfaceChanged","id":"#.to_vec();
        json::string(&mut out, id);
        if kind == ViewKind::SidePanel {
            out.extend_from_slice(br#","panel":true"#);
        }
        out.push(b'}');
        chrome::send(WINDOW, &out);
        Ok(())
    }
}
