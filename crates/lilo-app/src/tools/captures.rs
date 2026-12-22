//! Captures of the page: copied as they are taken, held for the card that shows them and for the editor.
use crate::{Host, Id, Result, words::say};
use lilo_core::{chrome, handler::tabs::format_id, page};
use lilo_store::import::{base64, host};
use std::{cell::RefCell, io::Write as _, path::Path, time::SystemTime};
use stitch_sdk::{
    CallError, SnapshotArea, ViewHandle,
    json::{self, Value},
    window::{Clipboard, Dialog, FileDialogOptions},
};

/// The pixels of a hover card's width on a Retina display.
const PREVIEW: u32 = 560;

struct Capture {
    id: String,
    filename: String,
    png: Vec<u8>,
}

#[derive(Default)]
pub(super) struct Captures {
    /// Those a card shows.
    copied: RefCell<Vec<Capture>>,
    /// The editor holds one at a time.
    edited: RefCell<Option<Capture>>,
}

/// `YYYY-MM-DDTHH-MM-SS`, `seconds` after 1970.
pub(crate) fn stamp(seconds: u64) -> String {
    let (day, second) = (seconds / 86400, seconds % 86400);
    // Years start in March, so that a leap day ends one: 719468 days separate 0000-03-01 from 1970.
    let day = day + 719_468;
    let (era, day) = (day / 146_097, day % 146_097);
    let year = (day - day / 1460 + day / 36524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let date = day - (153 * month + 2) / 5 + 1;
    let (year, month) = match month {
        ..10 => (year + era * 400, month + 3),
        _ => (year + era * 400 + 1, month - 9),
    };
    let (hour, minute, second) = (second / 3600, second / 60 % 60, second % 60);
    format!("{year:04}-{month:02}-{date:02}T{hour:02}-{minute:02}-{second:02}")
}

/// The bytes of a base64 data URL.
fn data(url: &str) -> Option<Vec<u8>> {
    let text = url.split_once(";base64,")?.1.trim_end_matches('=');
    let mut out = Vec::with_capacity(text.len() / 4 * 3 + 2);
    for group in text.as_bytes().chunks(4) {
        let mut bits = 0;
        for byte in group {
            let value = match byte {
                b'A'..=b'Z' => byte - b'A',
                b'a'..=b'z' => byte - b'a' + 26,
                b'0'..=b'9' => byte - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return None,
            };
            bits = bits << 6 | u32::from(value);
        }
        bits <<= 6 * (4 - group.len());
        if group.len() == 1 {
            return None;
        }
        out.extend_from_slice(&bits.to_be_bytes()[1..group.len()]);
    }
    Some(out)
}

/// An event ending with an image: `head` is the event's object up to it.
pub(super) fn with_image(head: &str, key: &str, kind: &str, image: &[u8]) -> Vec<u8> {
    let mut out = format!(r#"{head},"{key}":"data:image/{kind};base64,"#).into_bytes();
    out.reserve(image.len() / 3 * 4 + 8);
    base64(&mut out, image);
    out.extend_from_slice(br#""}"#);
    out
}

/// Writes `png` to a new file of `folder`, `name` numbered when it is taken.
fn write_new(folder: &Path, name: &str, png: &[u8]) -> std::io::Result<String> {
    let stem = name.strip_suffix(".png").unwrap_or(name);
    let mut number = 1;
    loop {
        let path = folder.join(match number {
            1 => format!("{stem}.png"),
            _ => format!("{stem} ({number}).png"),
        });
        match std::fs::File::create_new(&path) {
            Ok(mut file) => {
                file.write_all(png)?;
                return Ok(path.to_string_lossy().into_owned());
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => number += 1,
            Err(error) => return Err(error),
        }
    }
}

impl Host {
    fn capture_failed(&self, message: &str) {
        let mut event = br#"{"event":"screenshotError","message":"#.to_vec();
        json::string(&mut event, message);
        event.push(b'}');
        chrome::send(self.id, &event);
    }

    pub(super) fn capture(&self, mode: &str) -> Result<()> {
        let Some(view) = self.navigation_target() else {
            return Ok(());
        };
        let area = match mode {
            "region" => return self.capture_region(view),
            "full" => SnapshotArea::FullPage,
            _ => SnapshotArea::Viewport,
        };
        self.take(view, area)
    }

    fn take(&self, view: ViewHandle, area: SnapshotArea) -> Result<()> {
        let site = host(view.state()?.url());
        let id = self.id;
        view.snapshot_png(area, move |png| {
            super::back(id, move |window| window.captured(png, site.as_deref()));
        })?;
        Ok(())
    }

    fn capture_region(&self, view: ViewHandle) -> Result<()> {
        // The page takes Escape and the arrows.
        self.focus_target()?;
        let mut script = format!("({})(", include_str!("region.js")).into_bytes();
        json::string(
            &mut script,
            &say(
                "Click an element or drag an area. Arrow keys change the element, Return captures, Esc cancels.",
            ),
        );
        script.push(b')');
        let id = self.id;
        view.evaluate(&String::from_utf8(script)?, move |picked| {
            // Leaving the page gives the area up.
            if let Some(area) = picked.ok().and_then(|picked| super::numbers(&picked)) {
                super::back(id, move |window| {
                    window.take(view, SnapshotArea::Rect(area))
                });
            }
        })?;
        Ok(())
    }

    fn captured(
        &self,
        png: std::result::Result<Vec<u8>, CallError>,
        site: Option<&str>,
    ) -> Result<()> {
        let Ok(png) = png else {
            self.capture_failed(&say("Could not capture the page."));
            return Ok(());
        };
        let item = [("image/png".to_owned(), png, String::new())];
        Clipboard::write(&item)?;
        let [(_, png, _)] = item;
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?;
        let (id, filename) = (
            format!("capture-{}", now.as_nanos()),
            format!(
                "screenshot-{}-{}.png",
                site.unwrap_or("page"),
                stamp(now.as_secs())
            ),
        );
        let head =
            format!(r#"{{"event":"captureCopied","captureId":"{id}","filename":"{filename}""#);
        chrome::send(self.id, &with_image(&head, "thumbURL", "png", &png));
        self.tools
            .captures
            .copied
            .borrow_mut()
            .push(Capture { id, filename, png });
        Ok(())
    }

    fn drop_capture(&self, id: &str) {
        let captures = &self.tools.captures;
        captures
            .copied
            .borrow_mut()
            .retain(|capture| capture.id != id);
        captures
            .edited
            .borrow_mut()
            .take_if(|capture| capture.id == id);
    }

    /// The editor takes the capture over from its card, whose release then finds nothing.
    fn edit_capture(&self, id: &str) {
        let captures = &self.tools.captures;
        let found = captures
            .copied
            .borrow_mut()
            .extract_if(.., |capture| capture.id == id)
            .next();
        let Some(mut capture) = found else {
            return self.capture_failed(&say("The screenshot is no longer available."));
        };
        capture.id.push_str("-edited");
        let (id, filename) = (&capture.id, &capture.filename);
        let head = format!(r#"{{"event":"screenshotCaptured","id":"{id}","filename":"{filename}""#);
        chrome::send(self.id, &with_image(&head, "url", "png", &capture.png));
        captures.edited.replace(Some(capture));
    }

    /// What the interface drew over the capture, else the capture itself.
    fn exported(&self, payload: &Value<'_>) -> Option<Vec<u8>> {
        let text = |key| payload.get(key).and_then(Value::as_str);
        if let Some(url) = text("dataURL") {
            let png = data(url);
            if png.is_none() {
                self.capture_failed(&say("Could not decode the edited screenshot."));
            }
            return png;
        }
        let id = text("id").unwrap_or_default();
        let (copied, edited) = (&self.tools.captures.copied, &self.tools.captures.edited);
        let (copied, edited) = (copied.borrow(), edited.borrow());
        let mut known = copied.iter().chain(edited.as_ref());
        let png = known
            .find(|capture| capture.id == id)
            .map(|capture| capture.png.clone());
        if png.is_none() {
            self.capture_failed(&say("The screenshot is no longer available."));
        }
        png
    }

    pub(super) fn capture_action(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let text = |key| payload.get(key).and_then(Value::as_str);
        let id = text("id").or_else(|| text("captureId")).unwrap_or_default();
        match action {
            "editCapture" => self.edit_capture(id),
            "screenshot.copy" => {
                if let Some(png) = self.exported(payload) {
                    Clipboard::write(&[("image/png".into(), png, String::new())])?;
                    self.drop_capture(id);
                }
            }
            "screenshot.saveDefault" | "screenshot.saveAs" => {
                if let Some(png) = self.exported(payload) {
                    let name = text("filename").and_then(|name| name.rsplit('/').next());
                    self.save_capture(action == "screenshot.saveDefault", name, id, &png)?;
                }
            }
            // "releaseCapture" and "screenshot.cancel"
            _ => self.drop_capture(id),
        }
        Ok(())
    }

    /// Without a downloads folder, a plain save asks where too.
    fn save_capture(&self, plain: bool, name: Option<&str>, id: &str, png: &[u8]) -> Result<()> {
        let name = name.unwrap_or("screenshot.png");
        let folder = self.core().downloads_folder(self.private_space());
        let saved = if let Some(folder) = folder.filter(|_| plain) {
            write_new(&folder, name, png)
        } else {
            let options = FileDialogOptions {
                default_name: Some(name.to_owned()),
                ..FileDialogOptions::default()
            };
            // Giving the panel up leaves the capture to the editor.
            let Some(path) = Dialog::save_file(&options)? else {
                return Ok(());
            };
            std::fs::write(&path, png).map(|()| path.to_string_lossy().into_owned())
        };
        match saved {
            Ok(path) => {
                let mut event = br#"{"event":"screenshotSaved","path":"#.to_vec();
                json::string(&mut event, &path);
                event.push(b'}');
                chrome::send(self.id, &event);
                if plain {
                    self.drop_capture(id);
                }
            }
            Err(error) => {
                let message = say("Could not save the screenshot: %@");
                self.capture_failed(&message.replace("%@", &error.to_string()));
            }
        }
        Ok(())
    }

    /// A hover card always gets an answer: without a page in memory, one without an image.
    pub(super) fn preview(&self, tab: Id) -> Result<()> {
        let window = self.id;
        let head = format!(
            r#"{{"event":"tabPreviewReady","tabId":"{}""#,
            format_id(tab)
        );
        let Some(view) = page::view(tab) else {
            chrome::send(window, format!("{head}}}").as_bytes());
            return Ok(());
        };
        view.snapshot_jpeg(PREVIEW, 80, move |jpeg| {
            let event = match jpeg {
                Ok(jpeg) => with_image(&head, "image", "jpeg", &jpeg),
                Err(_) => format!("{head}}}").into_bytes(),
            };
            super::back(window, move |window| {
                chrome::send(window.id, &event);
                Ok(())
            });
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_capture_is_named_after_its_second() {
        assert_eq!(stamp(0), "1970-01-01T00-00-00");
        assert_eq!(stamp(951_827_696), "2000-02-29T12-34-56");
        assert_eq!(stamp(1_798_761_599), "2026-12-31T23-59-59");
    }

    #[test]
    fn an_edited_capture_comes_back_as_its_bytes() {
        for bytes in [&b""[..], b"\0", b"\x89PNG", b"\xff\xfe\xfd\xfc\xfb"] {
            let event = with_image("{", "image", "png", bytes);
            let event = String::from_utf8(event).unwrap();
            let url = event.split('"').nth(3).unwrap();
            assert_eq!(data(url).unwrap(), bytes, "{url}");
        }
        for broken in ["", "data:image/png;base64,A", "data:image/png;base64,AA*A"] {
            assert_eq!(data(broken), None, "{broken}");
        }
    }

    #[test]
    fn a_save_never_replaces_a_file() {
        let dir = std::env::temp_dir().join(format!("lilo-captures-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, bytes) in [("a.png", b"1"), ("a (2).png", b"2"), ("a (3).png", b"3")] {
            let path = write_new(&dir, "a.png", bytes).unwrap();
            assert_eq!(Path::new(&path), dir.join(name));
            assert_eq!(std::fs::read(path).unwrap(), bytes);
        }
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(write_new(&dir, "a.png", b"4").is_err());
    }
}
