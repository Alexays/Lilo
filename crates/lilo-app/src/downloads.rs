//! What the user does with a download's file and its row.
use super::{Host, Result, Value, context::Menu, tabs::message, words::say};
use lilo_core::{
    handler::{Core, tabs::format_id},
    outside::outside,
};
use lilo_store::downloads::Download;
use std::path::Path;
use stitch_sdk::window::Notification;

/// Files that run when opened. Archives are left out: what they hold is quarantined as it comes out.
const RISKY: [&str; 16] = [
    "app",
    "dmg",
    "pkg",
    "mpkg",
    "command",
    "tool",
    "sh",
    "bash",
    "zsh",
    "scpt",
    "scptd",
    "applescript",
    "action",
    "workflow",
    "terminal",
    "jar",
];

fn risky(path: &Path) -> bool {
    let extension = path.extension().and_then(|ext| ext.to_str());
    extension.is_some_and(|ext| RISKY.contains(&ext.to_lowercase().as_str()))
}

/// Tells the user of a download that ended.
pub(super) fn tell(core: &Core, row: &Download) {
    let done = row.state == "complete";
    let title = say(if done {
        "Download Complete"
    } else {
        "Download Failed"
    });
    let _ = outside().notify(&Notification {
        id: &format!("download-{}-{}", format_id(core.profile_id()), row.id),
        title: &title,
        body: &row.filename,
        sound: done,
        ..Notification::default()
    });
}

/// A row's menu, by what the row and its file are now.
pub(super) fn menu(menu: &mut Menu, row: &Download) {
    let act = |action| {
        let id = row.id;
        format!(r#"{{"event":"downloadMenuAction","id":{id},"action":"{action}"}}"#)
    };
    if row.state == "complete" && !row.missing {
        menu.add("Open", act("open"));
        menu.add("Quick Look", act("quickLook"));
        menu.add("Show in Finder", act("showInFinder"));
        menu.line();
    }
    if row.state == "interrupted" && row.source != "blob" {
        menu.add("Retry", act("retry"));
    }
    menu.add("Copy URL", message("copyText", &[("text", &row.url)]));
    if matches!(row.state.as_str(), "inProgress" | "paused") {
        menu.add("Cancel", act("cancel"));
        return;
    }
    if !row.missing {
        menu.add("Delete File", act("deleteFile"));
    }
    menu.add("Remove from List", act("removeFromList"));
}

impl Host {
    pub(super) fn download_files(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let private = self.private_space();
        let core = self.core();
        if action == "showDownloadsFolder" {
            if let Some(dir) = core.downloads_folder(private) {
                outside().open_path(&dir)?;
            }
            return Ok(());
        }
        let Some(id) = payload.get("id").and_then(Value::as_i64) else {
            return Ok(());
        };
        if action == "removeDownloadFile" {
            return Ok(core.remove_download_file(private, id)?);
        }
        if matches!(action, "retryDownload" | "resumeDownload") {
            return Ok(core.resume_download(private, id)?);
        }
        let Some(path) = core.downloaded_file(private, id) else {
            return Ok(());
        };
        match action {
            "showDownloadInFinder" => return Ok(outside().reveal(&path)?),
            "quickLookDownload" => return Ok(outside().quick_look(&self.window, path)?),
            "startDownloadDrag" => {
                // Refused once the button is up again, which is only a click.
                let _ = outside().drag_file(&self.window, path);
                return Ok(());
            }
            _ => {}
        }
        if risky(&path) {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let text = say("%@ was downloaded from the internet. Open it anyway?");
            let text = text.replace("%@", &name);
            let title = say("Open this download?");
            if !outside().confirm(&title, &text, &say("Open"), &say("Cancel"))? {
                return Ok(());
            }
        }
        outside().open_path(&path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stitch_sdk::window::{MenuAction, MenuItem};

    #[test]
    fn a_program_asks_before_it_opens() {
        assert!(risky(Path::new("/d/Setup.DMG")) && !risky(Path::new("/d/dmg")));
    }

    #[test]
    fn a_rows_menu_offers_what_its_file_allows() {
        let shown = |state: &str, missing: bool| {
            let row = format!(
                r#"{{"id":7,"url":"https://example.com/","state":"{state}","startedAt":1,"fileMissing":{missing}}}"#
            );
            let row = Download::parse(&stitch_sdk::json::parse(&row).unwrap()).unwrap();
            let mut items = Menu::default();
            menu(&mut items, &row);
            let actions = items.0.into_iter().filter_map(|item| match item {
                MenuItem::Item {
                    action: MenuAction::Command(command),
                    ..
                } => Some(command),
                _ => None,
            });
            let mut found = Vec::new();
            for command in actions {
                let start = r#"{"event":"downloadMenuAction","id":7,"action":""#;
                let action = command.strip_prefix(start);
                found.push(
                    action
                        .map_or("copy", |a| a.trim_end_matches("\"}"))
                        .to_owned(),
                );
            }
            found.join(" ")
        };
        assert_eq!(shown("inProgress", false), "copy cancel");
        assert_eq!(shown("paused", false), "copy cancel");
        assert_eq!(
            shown("complete", false),
            "open quickLook showInFinder copy deleteFile removeFromList"
        );
        assert_eq!(shown("complete", true), "copy removeFromList");
        assert_eq!(
            shown("interrupted", false),
            "retry copy deleteFile removeFromList"
        );
        assert_eq!(shown("interrupted", true), "retry copy removeFromList");
    }
}
