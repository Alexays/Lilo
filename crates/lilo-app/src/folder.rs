use super::{Host, Id, Result, Value, WINDOW, chrome, json};
use lilo_core::handler::tabs::{format_id, removal::FolderRemoval};
use std::cell::Cell;

#[derive(Default)]
pub(super) struct Confirmation {
    serial: Cell<u64>,
    pending: Cell<Option<FolderRemoval>>,
}

impl Host {
    pub(super) fn delete_folder(&self, id: Option<Id>, data: &Value<'_>) -> Result<()> {
        let Some(id) = id else { return Ok(()) };
        let dialog = &self.folder;
        if let Some(token) = data.get("requestId") {
            if token.as_str() != Some(dialog.serial.get().to_string().as_str()) {
                return Ok(());
            }
            if let Some(request) = dialog.pending.take()
                && request.id == id
                && data.get("confirmed") == Some(&Value::Bool(true))
            {
                let removed = self.core().remove_folder(WINDOW, &request)?;
                if request.split && removed.is_some() && self.panes.multiple() {
                    self.show()?;
                }
                self.release_tabs(removed)?;
            }
        } else if let Some(request) = self.core().folder_removal(WINDOW, id) {
            let serial = dialog.serial.get().wrapping_add(1);
            let mut msg = format!(
                r#"{{"event":"confirmFolderRemoval","id":"{}","requestId":"{serial}","count":{},"split":{},"name":"#,
                format_id(id), request.count, request.split
            ).into_bytes();
            json::string(&mut msg, &request.name);
            msg.push(b'}');
            dialog.serial.set(serial);
            dialog.pending.set(Some(request));
            chrome::send(WINDOW, &msg);
        }
        Ok(())
    }
}
