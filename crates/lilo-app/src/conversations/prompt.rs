//! Prompts: the text and what the user attached, as the protocol's content blocks. The message shows in the thread at
//! once, with its chips; the pages and files are read after, off the main thread.
use super::{
    super::{Host, Value, parse_id, words::say},
    Id, Json, object, on_main, value,
};
use lilo_core::{
    agents::{page::Page, tools::flows::SKILL},
    conversations::{self as talks, catalog::expand},
    page,
};
use lilo_store::tabs::{Field, Node};
use std::{fmt::Write as _, fs, path::Path, sync::Arc, time::Duration};

/// A text file up to this goes along whole, any other as a link.
const WHOLE: u64 = 100_000;
/// Characters of a page's text.
const TEXT: i64 = 50_000;
const READ: Duration = Duration::from_secs(10);

enum Attached {
    File(String),
    Page {
        kind: String,
        tab: Id,
        url: String,
        title: String,
    },
}

pub(super) fn file_url(file: &Path) -> String {
    let mut out = "file://".to_owned();
    for &byte in file.to_string_lossy().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            out.push(byte.into());
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn resource(uri: &str, text: &str, mime: &str) -> Json {
    let resource = object! { "uri" => uri, "text" => text, "mimeType" => mime };
    object! { "type" => "resource", "resource" => resource }
}

fn link(uri: &str, name: &str) -> Json {
    object! { "type" => "resource_link", "uri" => uri, "name" => name }
}

fn file_block(path: &str) -> Json {
    let file = expand(path);
    let small = fs::metadata(&file).is_ok_and(|meta| meta.is_file() && meta.len() <= WHOLE);
    let text = small.then(|| fs::read_to_string(&file).ok()).flatten();
    let url = file_url(&file);
    match text {
        Some(text) => resource(&url, &text, "text/plain"),
        None => link(
            &url,
            &file.file_name().unwrap_or_default().to_string_lossy(),
        ),
    }
}

/// What a page gives; none for a selection or a picture there is not.
fn page_block(page: Option<&Page>, kind: &str, url: &str, title: &str) -> Option<Json> {
    match kind {
        "selection" => {
            let selected = page?.evaluate("String(getSelection())", READ).ok()?;
            let selected = selected.as_str().filter(|text| !text.is_empty())?;
            Some(resource(url, selected, "text/plain"))
        }
        "screenshot" => {
            let asked = object! { "format" => "png" };
            let shot = page?.ask("Page.captureScreenshot", asked).ok()?;
            Some(object! {
                "type" => "image", "data" => value::string(&shot, "data")?, "mimeType" => "image/png",
                "uri" => url,
            })
        }
        // An agent can open the link of a page that is not loaded with Lilo's tools.
        _ => {
            let asked = object! { "maxChars" => TEXT };
            let text = page.and_then(|page| page.text("text", &asked).ok());
            let text = text.filter(|text| !text.is_empty());
            Some(text.map_or_else(
                || link(url, title),
                |text| resource(url, &format!("# {title}\n\n{text}"), "text/markdown"),
            ))
        }
    }
}

impl Attached {
    fn block(&self) -> Option<Json> {
        let Self::Page {
            kind,
            tab,
            url,
            title,
        } = self
        else {
            let Self::File(path) = self else { return None };
            return Some(file_block(path));
        };
        let tab = *tab;
        let page: Option<Arc<Page>> = on_main(move |app| {
            let view = page::view(tab)?;
            app.agents.pages.open(tab, view, None).ok()
        })
        .flatten();
        let block = page_block(page.as_deref(), kind, url, title);
        on_main(move |app| {
            if !app.drives(tab) {
                app.agents.pages.forget(tab);
            }
        });
        block
    }
}

impl Host {
    pub(super) fn prompt(
        &self,
        host: &Arc<talks::Host>,
        tab: Id,
        payload: &Value<'_>,
        interrupt: bool,
    ) {
        let said = value::string(payload, "text").unwrap_or_default();
        let mut blocks = vec![object! { "type" => "text", "text" => said }];
        let (mut attached, mut chips) = (Vec::new(), Vec::new());
        let mut chip =
            |label: &str, uri: &str| chips.push(object! { "label" => label, "uri" => uri });
        let given = payload.get("attachments").and_then(Value::as_array);
        for item in given.unwrap_or_default() {
            let text = |key| value::string(item, key).unwrap_or_default();
            let kind = text("kind");
            match kind {
                "file" => {
                    let path = text("path");
                    let name = Path::new(path).file_name().unwrap_or_default();
                    chip(&name.to_string_lossy(), path);
                    attached.push(Attached::File(path.to_owned()));
                }
                "image" => {
                    chip(&say("Pasted image"), "");
                    blocks.push(object! {
                        "type" => "image", "data" => text("data"), "mimeType" => text("mimeType"),
                    });
                }
                _ => {
                    for (tab, url, title) in self.attached_tabs(kind, item) {
                        let label = match kind {
                            "screenshot" => say("Screenshot of %@").replace("%@", &title),
                            "selection" => say("Selection from %@").replace("%@", &title),
                            _ => title.clone(),
                        };
                        chip(&label, &url);
                        let kind = kind.to_owned();
                        attached.push(Attached::Page {
                            kind,
                            tab,
                            url,
                            title,
                        });
                    }
                }
            }
        }
        if !host.announce(tab, said, chips) {
            return;
        }
        // Any agent that reads an attachment learns that the flow tools exist, where they do.
        let settings = &self.app.profiles.home.settings;
        let tools = settings.get("agentControlEnabled", |on| on == Some("true"));
        if tools && host.takes_skill(tab) {
            blocks.push(resource(
                "lilo://skills/saved-flows.md",
                SKILL,
                "text/markdown",
            ));
        }
        if attached.is_empty() {
            return host.send(tab, blocks, interrupt);
        }
        let host = Arc::clone(host);
        std::thread::spawn(move || {
            blocks.extend(attached.iter().filter_map(Attached::block));
            host.send(tab, blocks, interrupt);
        });
    }

    /// The web tabs an attachment names, one or a folder's, each with its address and title.
    fn attached_tabs(&self, kind: &str, item: &Value<'_>) -> Vec<(Id, String, String)> {
        if self.private_space().is_some() {
            return Vec::new();
        }
        let id = |key| value::string(item, key).and_then(parse_id);
        self.core().with_tabs(|tabs| {
            let folder = id("folderId").filter(|_| kind == "folder");
            let ids = match folder.and_then(|folder| tabs.node(folder)?.folder()) {
                Some(folder) => folder.children.clone(),
                None => id("tabId").into_iter().collect(),
            };
            let web = |id: Id| {
                let node = tabs.node(id).filter(|_| !tabs.locked(id))?;
                if Some(node.space) != tabs.shown_space(self.id) {
                    return None;
                }
                let tab = Node::tab(node)?;
                let kind = tab.get(Field::Kind);
                let url = tab.get(Field::Url).filter(|url| !url.is_empty())?;
                let title = tab.get(Field::Title).unwrap_or_default();
                matches!(kind, None | Some("web")).then(|| (id, url.to_owned(), title.to_owned()))
            };
            ids.into_iter().filter_map(web).collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_text_file_goes_whole_and_any_other_as_a_link() {
        let folder = std::env::temp_dir().join(format!("lilo-prompt-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = |name: &str, bytes: &[u8]| {
            fs::write(folder.join(name), bytes).unwrap();
            file_block(folder.join(name).to_str().unwrap())
        };
        let text = file("a note.md", b"Hello");
        let held = text.get("resource").unwrap();
        assert_eq!(value::string(held, "text"), Some("Hello"));
        assert!(
            value::string(held, "uri")
                .unwrap()
                .ends_with("/a%20note.md")
        );
        let kind = |block: Json| value::string(&block, "type").unwrap().to_owned();
        assert_eq!(kind(file("binary", &[0xff, 0xfe])), "resource_link");
        assert_eq!(kind(file("large", &vec![b'a'; 100_001])), "resource_link");
        assert_eq!(kind(file_block(folder.to_str().unwrap())), "resource_link");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_page_that_is_not_loaded_goes_as_a_link() {
        let block = |kind| page_block(None, kind, "https://example.com/", "Example");
        let tab = block("tab").unwrap();
        assert_eq!(value::string(&tab, "name"), Some("Example"));
        assert!(block("selection").is_none() && block("screenshot").is_none());
    }
}
