//! The menu of a secondary press on a page: Stitch's items for what is there, then Lilo's, the extensions' and Inspect
//! Element. As in Chrome, those of the page itself stay out where a link, an image, a selection or a field is: a stray
//! Back loses what was typed.
use super::{
    Host, Rc, Result, ViewHandle,
    context::Menu,
    json, page,
    pages::escaped,
    tabs::{item, message},
    terminal,
    words::say,
};
use lilo_core::page::web_url;
use lilo_store::settings::Settings;
use stitch_sdk::{
    json::Value,
    window::{ContextMenuRequest, ContextMenus, MenuAction, MenuItem},
};

const IMAGE: u32 = 1;
/// The engines the interface offers until the user edits them (searchEngineModel.ts).
const ENGINES: [[&str; 3]; 4] = [
    ["google", "Google", "https://www.google.com/search?q=%s"],
    ["duckduckgo", "DuckDuckGo", "https://duckduckgo.com/?q=%s"],
    ["bing", "Bing", "https://www.bing.com/search?q=%s"],
    [
        "brave",
        "Brave Search",
        "https://search.brave.com/search?q=%s",
    ],
];

/// The name and address of the user's search engine.
fn engine(settings: &Settings) -> [String; 2] {
    let wanted = settings.get("searchEngine", |id| id.unwrap_or("google").to_owned());
    let own = settings.get("searchEngines", |list| {
        let list = json::parse(list?).ok()?;
        let engines = list.as_array()?.iter().filter_map(|engine| {
            let text = |key| {
                let text = engine.get(key).and_then(Value::as_str)?.trim();
                (!text.is_empty()).then(|| text.to_owned())
            };
            Some([text("id")?, text("name")?, text("urlTemplate")?])
        });
        let engines: Vec<_> = engines.collect();
        (!engines.is_empty()).then_some(engines)
    });
    let mut engines = own.unwrap_or_else(|| ENGINES.map(|engine| engine.map(str::to_owned)).into());
    let at = engines.iter().position(|[id, ..]| *id == wanted);
    let [_, name, address] = engines.swap_remove(at.unwrap_or_default());
    [name, address]
}

/// Who finds an image by its address: Bing for who searches there, else Google Lens, as the others do not.
fn image_engine(address: &str) -> [&'static str; 2] {
    if address.starts_with("https://www.bing.com/") {
        let search = "https://www.bing.com/images/search?view=detailv2&iss=sbi&q=imgurl:%s";
        ["Bing", search]
    } else {
        ["Google Lens", "https://lens.google.com/uploadbyurl?url=%s"]
    }
}

/// The user's search engine's results for `wanted`.
pub(super) fn search(settings: &Settings, wanted: &str) -> String {
    results(&engine(settings)[1], wanted)
}

fn results(address: &str, wanted: &str) -> String {
    let wanted = escaped(wanted, b'-');
    if address.contains("%s") {
        address.replace("%s", &wanted)
    } else {
        address.to_owned() + &wanted
    }
}

struct Presses;

impl ContextMenus for Presses {
    fn items(&self, view: ViewHandle, on: &ContextMenuRequest) -> Vec<MenuItem> {
        // A page that is no tab, as an extension's, has what any page has.
        window_of(view).map_or_else(|| on.items(), |host| host.page_menu(on))
    }

    fn chosen(&self, view: ViewHandle, on: &ContextMenuRequest, id: &str) {
        if let Some(host) = window_of(view) {
            host.page_command(view, on, id).unwrap_or_else(Host::alert);
        }
    }
}

fn window_of(view: ViewHandle) -> Option<Rc<Host>> {
    let shows = |host: &Rc<Host>| {
        let mut panes = host.panes.shown();
        host.peek.view() == Some(view) || panes.any(|(_, tab)| page::view(tab) == Some(view))
    };
    terminal::app()?.windows().into_iter().find(shows)
}

pub(super) fn listen() {
    stitch_sdk::window::set_context_menus(Presses);
}

impl Host {
    pub(super) fn page_menu(&self, on: &ContextMenuRequest) -> Vec<MenuItem> {
        let mut menu = Menu(on.items());
        let [name, address] = engine(&self.app.profiles.home.settings);
        let selection = on.selection_text.trim();
        if !selection.is_empty() {
            menu.line();
            let title = say("Search with %@").replace("%@", &name);
            menu.0.push(item(&title, "search".into()));
        }
        if web_url(&on.link_url) {
            menu.line();
            menu.add("Open Link in New Tab", "tab".into());
            if !self.single_window() {
                menu.add("Open Link in New Window", "window".into());
            }
            menu.add("Open Link in New Private Space", "private".into());
            menu.add("Open Link in Split View", "split".into());
            menu.add("Open Link in Little Window", "little".into());
            menu.add("Download Linked File", "downloadLink".into());
        }
        let image = on.media == IMAGE && web_url(&on.src_url);
        if image {
            menu.line();
            let title = say("Search Image with %@").replace("%@", image_engine(&address)[0]);
            menu.0.push(item(&title, "searchImage".into()));
            menu.add("Download Image", "downloadImage".into());
        }
        if on.link_url.is_empty() && !image && !on.editable && selection.is_empty() {
            menu.line();
            let start = menu.0.len();
            menu.add("Back", "goBack".into());
            menu.add("Forward", "goForward".into());
            menu.add("Reload", "reload".into());
            menu.line();
            menu.add("Copy Page URL", "copyPageURL".into());
            menu.add("Bookmark This Page", "bookmarkPage".into());
            menu.line();
            menu.add("Translate Page", "translatePage".into());
            for item in &mut menu.0[start..] {
                if let MenuItem::Item {
                    action: MenuAction::Command(command),
                    enabled,
                    checked,
                    ..
                } = item
                {
                    let state = self.item_state(command);
                    if let Some(state) = state.or_else(|| self.tool_state(command)) {
                        (*enabled, *checked) = (state.enabled, state.checked);
                    }
                }
            }
        }
        menu.line();
        menu.0.extend(self.page_items(on));
        menu.line();
        menu.add("Inspect Element", "inspect".into());
        menu.0
    }

    pub(super) fn page_command(
        &self,
        view: ViewHandle,
        on: &ContextMenuRequest,
        command: &str,
    ) -> Result<()> {
        let settings = &self.app.profiles.home.settings;
        let link = &*on.link_url;
        match command {
            "search" => self.new_tab(&search(settings, on.selection_text.trim()), true),
            "searchImage" => {
                let [_, address] = image_engine(&engine(settings)[1]);
                self.new_tab(&results(address, &on.src_url), true)
            }
            "tab" => self.new_tab(link, true),
            "window" => {
                self.new_window()?;
                if let Some(front) = self.app.front() {
                    front.menu_command(&message("navigate", &[("url", link)]));
                }
                Ok(())
            }
            "private" => {
                self.new_private_space()?;
                self.menu_command(&message("navigate", &[("url", link)]));
                Ok(())
            }
            "split" => {
                self.menu_command(&message("splitURL", &[("url", link), ("side", "right")]));
                Ok(())
            }
            "little" => self.app.open_little(Some(link)),
            "downloadLink" | "downloadImage" => {
                let url = if command == "downloadLink" {
                    link
                } else {
                    &on.src_url
                };
                Ok(self.core().save_url(self.private_space(), url)?)
            }
            "inspect" => {
                self.inspect("elements")?;
                #[expect(clippy::cast_possible_truncation, reason = "a place in a window")]
                view.inspect_at(on.x as f32, on.y as f32)?;
                Ok(())
            }
            _ => {
                let item = json::parse(command).ok();
                let payload = item.as_ref().and_then(|item| item.get("payload"));
                if let Some(payload) = payload {
                    let id = payload.get("id").and_then(Value::as_str);
                    return self.choose_extension_item(id.unwrap_or_default(), payload, Some(on));
                }
                self.menu_command(command);
                Ok(())
            }
        }
    }
}
