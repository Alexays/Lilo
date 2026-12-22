//! Tools on the shown page: its captures, source, article and developer tools, and where it can go.
mod captures;
mod devtools;
mod popups;
mod qr;
mod suggestions;
mod translate;
use super::{Host, Id, Result, addons, parse_id, web_url, words::say};
pub(super) use captures::stamp;
use captures::with_image;
pub(super) use devtools::DevTools;
use lilo_core::{chrome, outside::outside};
use lilo_store::import::host;
pub(super) use popups::listen;
use std::cell::{Cell, RefCell};
use stitch_sdk::{
    Navigate, SaveFormat, ViewHandle,
    json::{self, Value},
    window::{FileDialogOptions, ItemState, Rect, WindowApp},
};

/// The page laid out as on a device: its size in CSS pixels and its density, 0 for the screen's.
#[derive(Clone, Copy, PartialEq)]
struct Device {
    size: [u32; 2],
    density: f32,
}

/// What a window's tools keep.
#[derive(Default)]
pub(super) struct Tools {
    captures: captures::Captures,
    suggestions: suggestions::Suggestions,
    devices: RefCell<Vec<(Id, Device)>>,
    /// The device the interface was last told.
    device: Cell<Option<Device>>,
    /// The last tab a page opened, after the one it opened from.
    opened: Cell<Option<(Id, Id)>>,
    /// The desktop picture's event last sent, while the interface follows it.
    wallpaper: RefCell<Option<Vec<u8>>>,
}

/// The room around the page of a device, and its toolbar's.
const MARGIN: u32 = 12;
const TOOLBAR: u32 = 52;

/// The article's text size, theme and width, the same on every site.
const READER: &str = "readerPreferences";

/// Shows the page's article, or tells it already shows: `"shown"`, `"leave"`, or null for a page that is none.
const ARTICLE: [&str; 4] = [
    "(() => {
if (document.documentElement.classList.contains('lilo-reader-active')) return 'leave';
const webkit = { messageHandlers: { liloReaderPrefs: { postMessage(picked) {
    globalThis.liloReaderPicked = picked;
    globalThis.liloReaderTell?.();
} } } };
const liloReaderPrefs = ",
    concat!(
        ";\n",
        include_str!("../../../Lilo/Reader/Readability.js"),
        "\n;\n"
    ),
    include_str!("../../../Lilo/Reader/ReaderView.js"),
    "
return document.documentElement.classList.contains('lilo-reader-active') ? 'shown' : null;
})()",
];

/// Waits for what the article's controls pick next.
const PICKED: &str = "new Promise((resolve) => {
    const tell = () => {
        const picked = globalThis.liloReaderPicked;
        globalThis.liloReaderPicked = globalThis.liloReaderTell = undefined;
        resolve(picked);
    };
    if (globalThis.liloReaderPicked) tell();
    else globalThis.liloReaderTell = tell;
})";

/// The numbers of a JSON array.
#[expect(clippy::cast_possible_truncation, reason = "CSS pixels of a viewport")]
fn numbers<const N: usize>(text: &str) -> Option<[f32; N]> {
    let value = json::parse(text).ok()?;
    let numbers = value.as_array()?.iter().map(Value::as_f64);
    let numbers: Vec<_> = numbers
        .map(|n| n.map(|n| n as f32))
        .collect::<Option<_>>()?;
    numbers.try_into().ok()
}

/// Runs `work` on `window` if it is still open, once the engine's answer to a call is over.
pub(super) fn back(window: u64, work: impl FnOnce(&Host) -> Result<()> + Send + 'static) {
    WindowApp::post(move || {
        let windows = addons::app().map(|app| app.windows()).unwrap_or_default();
        if let Some(host) = windows.iter().find(|host| host.id == window) {
            work(host).unwrap_or_else(Host::alert);
        }
    });
}

impl Host {
    /// The shown page and its address, when it is on the web.
    fn web_page(&self) -> Option<(ViewHandle, String)> {
        let view = self.navigation_target()?;
        let url = view.state().ok()?.url().to_owned();
        url.starts_with("http").then_some((view, url))
    }

    fn focus_target(&self) -> stitch_sdk::Result<()> {
        let peek = self.peek.view().is_some();
        self.focus(if peek { &self.peek } else { self.page() })
    }

    /// Runs a page tool; false for a command that is not one.
    pub(super) fn tool_action(&self, action: &str, payload: &Value<'_>) -> Result<bool> {
        let text = |key| payload.get(key).and_then(Value::as_str);
        match action {
            "screenshotPage" => self.capture(text("mode").unwrap_or_default())?,
            "editCapture"
            | "releaseCapture"
            | "screenshot.saveDefault"
            | "screenshot.saveAs"
            | "screenshot.copy"
            | "screenshot.cancel" => self.capture_action(action, payload)?,
            "requestTabPreview" => {
                if let Some(tab) = text("tabId").and_then(parse_id) {
                    self.preview(tab)?;
                    self.tell_usage(tab)?;
                }
            }
            "searchSuggestions" => {
                self.suggest(
                    text("query").unwrap_or_default(),
                    text("engine").unwrap_or("google"),
                )?;
            }
            "savePageAs" => self.save_page()?,
            "printPage" => self.print_page()?,
            "viewPageSource" => self.view_source()?,
            "toggleReader" => self.toggle_reader()?,
            "translatePage" => self.toggle_translation()?,
            "sharePage" => {
                if let Some((_, url)) = self.web_page() {
                    // The sheet drops from the middle of the top edge.
                    let middle = Rect::new(self.window.content_size().0 / 2., 0., 1., 1.);
                    outside().share_url(&self.window, url, middle)?;
                }
            }
            "showQRCode" => self.show_qr_code()?,
            "findSelection" => self.find_selection()?,
            "sampleScreenColor" => {
                let window = self.id;
                outside().sample_color(Box::new(move |color| {
                    let color = color.map(|color| format!(r#","color":"{}""#, hex(color)));
                    let color = color.unwrap_or_default();
                    let event = format!(r#"{{"event":"screenColorSampled"{color}}}"#);
                    chrome::send(window, event.as_bytes());
                }))?;
            }
            "setWallpaperColorWatch" => {
                let on = payload.get("enabled").is_some_and(Value::truthy);
                self.tools.wallpaper.replace(on.then(Vec::new));
                self.read_wallpaper()?;
            }
            "setResponsiveMode" => {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a conversion of floats saturates"
                )]
                let device = || {
                    let number = |key| payload.get(key).and_then(Value::as_f64);
                    let side = |key| number(key).map(|n| n as u32).filter(|&n| n > 0);
                    Some(Device {
                        size: [side("width")?, side("height")?],
                        density: number("deviceScaleFactor").unwrap_or_default() as f32,
                    })
                };
                self.set_device(device())?;
            }
            "toggleResponsiveMode" => {
                let device = self.tools.device.get();
                let device = if device.is_none() {
                    self.whole_page()?
                } else {
                    None
                };
                self.set_device(device)?;
            }
            "showInspector" => self.inspect("elements")?,
            "showConsole" => self.inspect("console")?,
            "showSources" => self.inspect("sources")?,
            "profilePage" => self.inspect("timeline")?,
            "inspectElement" => self.inspect_element()?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// What the menu bar shows of a page tool.
    pub(super) fn tool_state(&self, command: &str) -> Option<ItemState> {
        let mut title = None;
        let enabled = match command {
            r#"{"action":"screenshotPage","payload":{"mode":"region"}}"# => {
                title = Some("Selected Area");
                self.navigation_target().is_some()
            }
            r#"{"action":"screenshotPage","payload":{"mode":"viewport"}}"# => {
                title = Some("Visible Area");
                self.navigation_target().is_some()
            }
            r#"{"action":"screenshotPage","payload":{"mode":"full"}}"# => {
                title = Some("Full Page");
                self.navigation_target().is_some()
            }
            "savePageAs" | "printPage" | "toggleReader" | "translatePage" | "findSelection"
            | "showInspector" | "showConsole" | "showSources" | "profilePage"
            | "inspectElement" => self.navigation_target().is_some(),
            "sharePage" | "showQRCode" | "viewPageSource" => self.web_page().is_some(),
            "toggleResponsiveMode" => {
                if self.tools.device.get().is_some() {
                    title = Some("Exit Responsive Design Mode");
                }
                self.page().view().is_some() && !self.panes.multiple()
            }
            _ => return None,
        };
        Some(ItemState {
            enabled,
            checked: false,
            title: title.map(say),
        })
    }

    /// A page is saved with what it shows. Any other document is downloaded again, as the file it is.
    fn save_page(&self) -> Result<()> {
        let Some(view) = self.navigation_target() else {
            return Ok(());
        };
        let window = self.id;
        view.evaluate("document.contentType", move |kind| {
            let page = kind.is_ok_and(|kind| kind.contains("html"));
            back(window, move |window| window.save_as(view, page));
        })?;
        Ok(())
    }

    fn save_as(&self, view: ViewHandle, page: bool) -> Result<()> {
        let state = view.state()?;
        if !page && web_url(state.url()) {
            self.session(self.private_space())?.download(state.url())?;
            return Ok(());
        }
        let name = Some(state.title()).filter(|title| !title.is_empty());
        let name = name.map(str::to_owned).or_else(|| host(state.url()));
        let name = name
            .unwrap_or_else(|| "Page".into())
            .replace(['/', ':'], "-");
        let options = FileDialogOptions {
            default_name: Some(format!("{name}.mhtml")),
            ..FileDialogOptions::default()
        };
        let Some(path) = outside().save_file(&options)? else {
            return Ok(());
        };
        let html = path
            .extension()
            .is_some_and(|kind| kind == "html" || kind == "htm");
        let format = if html {
            SaveFormat::Html
        } else {
            SaveFormat::Mhtml
        };
        let window = self.id;
        view.save(path, format, move |saved| back(window, move |_| Ok(saved?)))?;
        Ok(())
    }

    fn print_page(&self) -> Result<()> {
        if let Some(view) = self.navigation_target() {
            let window = self.id;
            view.print_pdf(None, move |pdf| {
                back(window, move |host| {
                    Ok(outside().print_pdf(&host.window, &pdf?)?)
                });
            })?;
        }
        Ok(())
    }

    /// Opens a tab with the markup the page came from, which is not asked again.
    fn view_source(&self) -> Result<()> {
        let Some((view, url)) = self.web_page() else {
            return Ok(());
        };
        let window = self.id;
        view.source(move |source| {
            back(window, move |window| {
                let mut script = format!("({})(", include_str!("tools/source.js")).into_bytes();
                json::string(&mut script, &format!("view-source:{url}"));
                script.push(b',');
                json::string(&mut script, &source?);
                script.push(b')');
                window.new_tab("about:blank", false)?;
                if let Some(view) = window.page().view() {
                    let script = String::from_utf8(script)?;
                    let again = script.clone();
                    // The blank page can still be on its way, which ends the first call.
                    view.evaluate(&script, move |shown| {
                        if shown.is_err() {
                            let _ = view.evaluate(&again, |_| {});
                        }
                    })?;
                }
                Ok(())
            });
        })?;
        Ok(())
    }

    /// Shows the page's article alone, or the page again. A page without one stays as it is.
    fn toggle_reader(&self) -> Result<()> {
        let Some(view) = self.navigation_target() else {
            return Ok(());
        };
        let settings = &self.app.profiles.home.settings;
        let picked = settings.get(READER, |value| value.unwrap_or("{}").to_owned());
        let [head, engine, article, tail] = ARTICLE;
        let script = [head, &picked, engine, article, tail].concat();
        let window = self.id;
        view.evaluate(&script, move |state| match state.as_deref() {
            Ok(r#""leave""#) => {
                let _ = view.navigate(Navigate::Reload);
            }
            Ok(r#""shown""#) => back(window, move |window| window.keep_reader(view)),
            _ => {}
        })?;
        Ok(())
    }

    /// Keeps each choice of the article's controls until the page goes.
    fn keep_reader(&self, view: ViewHandle) -> Result<()> {
        let window = self.id;
        view.evaluate(PICKED, move |picked| {
            if let Ok(picked) = picked {
                back(window, move |window| {
                    window.app.profiles.home.settings.set(READER, Some(&picked));
                    window.keep_reader(view)
                });
            }
        })?;
        Ok(())
    }

    /// Previews the code as a file, which the system's panel shares, copies and saves.
    fn show_qr_code(&self) -> Result<()> {
        let Some((_, url)) = self.web_page() else {
            return Ok(());
        };
        let image = qr::png(&url, 440).ok_or("The page's address is too long for a QR code.")?;
        let dir = std::env::temp_dir().join(format!("lilo-qr-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let site = host(&url).unwrap_or_else(|| "page".into());
        let path = dir.join(format!("{site} QR.png"));
        std::fs::write(&path, image)?;
        outside().quick_look(&self.window, path)?;
        Ok(())
    }

    fn find_selection(&self) -> Result<()> {
        if let Some(view) = self.navigation_target() {
            let window = self.id;
            view.selected_text(move |text| {
                back(window, move |window| {
                    let query = Value::Object(vec![("query".into(), Value::String(text?.into()))]);
                    chrome::find::command(window.id, Some(view), "findInPage", &query)?;
                    Ok(())
                });
            })?;
        }
        Ok(())
    }

    /// Reads the desktop picture while the interface follows it: nothing tells that it changes.
    pub(super) fn read_wallpaper(&self) -> Result<()> {
        if self.tools.wallpaper.borrow().is_none() {
            return Ok(());
        }
        let window = self.id;
        self.window.wallpaper(move |found| {
            let head =
                |color: &str| format!(r#"{{"event":"wallpaperColorChanged","color":"{color}""#);
            let event = match found {
                Some(found) => with_image(
                    &head(&hex(found.color)),
                    "thumbnail",
                    "jpeg",
                    &found.preview,
                ),
                None => format!("{}}}", head("")).into_bytes(),
            };
            back(window, move |window| {
                if let Some(sent) = &mut *window.tools.wallpaper.borrow_mut()
                    && *sent != event
                {
                    chrome::send(window.id, &event);
                    *sent = event;
                }
                Ok(())
            });
        })?;
        Ok(())
    }

    /// The size the page has, less the room its toolbar takes: nothing jumps until another one is picked.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a scale of 1 to 3"
    )]
    fn whole_page(&self) -> Result<Option<Device>> {
        let Some(view) = self.page().view() else {
            return Ok(None);
        };
        let (width, height) = view.device_size()?;
        let scale = (self.window.backing_scale() as u32).max(1);
        Ok(Some(Device {
            size: [
                (width / scale).saturating_sub(2 * MARGIN).max(1),
                (height / scale).saturating_sub(2 * MARGIN + TOOLBAR).max(1),
            ],
            density: 0.,
        }))
    }

    /// Lays the shown tab's page out as on `device`. A split has no room for one.
    fn set_device(&self, device: Option<Device>) -> Result<()> {
        let view = self.page().view().filter(|_| !self.panes.multiple());
        let (Some(tab), Some(view)) = (self.active(), view) else {
            return Ok(());
        };
        view.emulate(device.map(|device| (device.size, device.density)))?;
        let mut devices = self.tools.devices.borrow_mut();
        devices.retain(|(known, _)| *known != tab);
        devices.extend(device.map(|device| (tab, device)));
        drop(devices);
        self.tell_device();
        Ok(())
    }

    /// Tells the interface the shown tab's device when it is another one.
    pub(super) fn tell_device(&self) {
        let shown = self.active().filter(|_| !self.panes.multiple());
        let devices = self.tools.devices.borrow();
        let device = devices.iter().find(|(tab, _)| Some(*tab) == shown);
        let device = device.map(|(_, device)| *device);
        if self.tools.device.replace(device) == device {
            return;
        }
        let device = device.map(
            |Device {
                 size: [w, h],
                 density,
             }| {
                format!(r#","width":{w},"height":{h},"deviceScaleFactor":{density}"#)
            },
        );
        let event = format!(
            r#"{{"event":"responsiveModeChanged","active":{}{}}}"#,
            device.is_some(),
            device.unwrap_or_default()
        );
        chrome::send(self.id, event.as_bytes());
    }
}

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_s_numbers_are_as_many_as_asked() {
        assert_eq!(numbers("[1,2.5]"), Some([1., 2.5]));
        for other in ["null", "[1]", "[1,2,3]", r#"[1,"2"]"#, ""] {
            assert_eq!(numbers::<2>(other), None, "{other}");
        }
    }

    #[test]
    fn the_article_s_scripts_are_whole() {
        let [head, engine, article, tail] = ARTICLE;
        assert!(head.ends_with("liloReaderPrefs = "));
        assert!(engine.contains("function Readability("));
        assert!(article.trim_end().ends_with("})();"));
        assert!(article.contains("webkit.messageHandlers.liloReaderPrefs.postMessage"));
        assert!(tail.ends_with("})()"));
    }

    #[test]
    fn a_color_is_the_interface_s() {
        assert_eq!(hex([0, 127, 255]), "#007fff");
    }
}
