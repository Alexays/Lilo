//! User-selected unpacked extensions for the current browser session. Only the
//! picker and trusted Rust callers supply directories. Chrome sends an ID.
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
    events: Receiver<ProfileEvent>,
    items: RefCell<Vec<Addon>>,
}

impl Catalog {
    pub fn new(events: Receiver<ProfileEvent>) -> Self {
        Self {
            events,
            items: RefCell::default(),
        }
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
            out.extend_from_slice(if item.popup.is_some() {
                b"true"
            } else {
                b"false"
            });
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
                }
            }
        }
    }

    fn load(&self, profile: u64, path: &Path) -> Result<String> {
        self.finish();
        let dir = path.canonicalize()?;
        let path = dir.to_str().ok_or("Invalid extension path")?;
        let manifest = dir.join("manifest.json");
        if manifest.metadata()?.len() > 512 * 1024 {
            return Err("Manifest too large".into());
        }
        let bytes = std::fs::read(manifest)?;
        let manifest = json::parse(&bytes)?;
        // The host applies site access only after load completion. Until Stitch can
        // enforce it at creation, only accept MV3 surfaces without site privileges.
        if manifest.get("manifest_version") != Some(&Value::Int(3))
            || ["host_permissions", "optional_host_permissions", "optional_permissions", "content_scripts"]
                .iter().any(|key| manifest.get(key).is_some_and(|v| !matches!(v, Value::Array(a) if a.is_empty())))
            || manifest.get("permissions").is_some_and(|v| !matches!(v, Value::Array(a) if a.iter().all(|p| p.as_str() == Some("sidePanel"))))
        {
            return Err("Only unpacked MV3 surfaces without site access are supported".into());
        }
        let name = manifest
            .get("name")
            .and_then(Value::as_str)
            .ok_or("Missing extension name")?;
        let version = manifest
            .get("version")
            .and_then(Value::as_str)
            .ok_or("Missing extension version")?;
        let popup = manifest
            .get("action")
            .and_then(|a| a.get("default_popup"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        if popup.is_none()
            && manifest
                .get("side_panel")
                .and_then(|v| v.get("default_path"))
                .and_then(Value::as_str)
                .is_none()
        {
            return Err("Missing popup or side panel".into());
        }
        let mut items = self.items.borrow_mut();
        if let Some(item) = items.iter().find(|item| item.path == path) {
            return Ok(item.id.clone());
        }
        if items.last().is_some_and(|item| item.origin.is_none()) {
            return Err("Extension load in progress".into());
        }
        let id = format!("unpacked-{}", items.len() + 1);
        items.push(Addon {
            id: id.clone(),
            path: path.into(),
            name: name.into(),
            version: version.into(),
            popup,
            origin: None,
        });
        let mut wanted = vec![b'['];
        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                wanted.push(b',');
            }
            wanted.extend_from_slice(br#"{"id":"#);
            json::string(&mut wanted, &item.id);
            wanted.extend_from_slice(br#","path":"#);
            json::string(&mut wanted, &item.path);
            wanted.extend_from_slice(br#","access":{"mode":"withheld"}}"#);
        }
        wanted.push(b']');
        drop(items);
        extensions::sync_extensions(profile, &wanted);
        if !extensions::has_extensions(profile) {
            self.items.borrow_mut().pop();
            return Err("Extension submission failed".into());
        }
        self.announce();
        Ok(id)
    }
}

impl Browser<'_> {
    pub fn load_unpacked(&self, path: &Path) -> Result<String> {
        self.host
            .addons
            .load(self.host.profile.handle().raw(), path)
    }
    pub fn extension_ready(&self, id: &str) -> bool {
        self.host.addons.finish();
        self.host
            .addons
            .items
            .borrow()
            .iter()
            .any(|e| e.id == id && e.origin.is_some())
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
            self.addons.load(self.profile.handle().raw(), path)?;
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
        let info = extensions::side_panel_info_json(self.profile.handle().raw(), id, None);
        let info = json::parse(&info)?;
        let panel =
            item.popup.is_none() || info.get("openOnActionClick") == Some(&Value::Bool(true));
        let url = if panel {
            let Some(url) = info.get("url").and_then(Value::as_str) else {
                return Ok(());
            };
            url.to_owned()
        } else {
            format!(
                "chrome-extension://{origin}/{}",
                item.popup
                    .as_deref()
                    .unwrap_or_default()
                    .trim_start_matches('/')
            )
        };
        drop(items);
        let kind = if panel {
            ViewKind::SidePanel
        } else {
            ViewKind::Popup
        };
        self.extension.open(self, &url, kind)?;
        let mut out = br#"{"event":"extensionSurfaceChanged","id":"#.to_vec();
        json::string(&mut out, id);
        if panel {
            out.extend_from_slice(br#","panel":true"#);
        }
        out.push(b'}');
        chrome::send(WINDOW, &out);
        Ok(())
    }
    pub(super) fn close_extension(&self) -> Result<()> {
        if let Some(old) = self.extension.replace(self, None)? {
            chrome::send(WINDOW, br#"{"event":"extensionSurfaceChanged"}"#);
            old.destroy()?;
        }
        Ok(())
    }
}
