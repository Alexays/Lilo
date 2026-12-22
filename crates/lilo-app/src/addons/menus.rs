//! The Extensions menu, and what extensions add to it with `chrome.contextMenus`.
use super::{Host, Result, Value, commands::running, string};
use crate::{
    menus::{Entry, items},
    tabs::{item, message},
    words::say,
};
use lilo_core::extensions::send_event;
use stitch_sdk::window::{MenuItem, SubmenuRole};

type Items = Vec<(u64, Value<'static>)>;

/// Item ids are numbers or texts.
fn id_of(item: &Value<'_>, key: &str) -> Option<String> {
    let id = item.get(key).filter(|id| **id != Value::Null)?;
    Some(id.to_string())
}

/// Follows `contextMenus.<change>` of an extension in the session `profile`.
pub(super) fn change(menus: &mut Items, profile: u64, change: &str, args: &[Value<'_>]) {
    let first = args.first().unwrap_or(&Value::Null);
    let is = |item: &(u64, Value<'_>), key: &str, id: &str| {
        item.0 == profile && id_of(&item.1, key).as_deref() == Some(id)
    };
    match change {
        "create" => {
            if let Some(id) = id_of(first, "id") {
                menus.retain(|item| !is(item, "id", &id));
            }
            menus.push((profile, first.clone().into_owned()));
        }
        "update" => {
            let id = first.to_string();
            let known = menus.iter_mut().find(|item| is(item, "id", &id));
            if let Some((_, item)) = known
                && let Some(Value::Object(fields)) = args.get(1)
            {
                for (key, value) in fields {
                    super::put(item, key, Some(value.clone().into_owned()));
                }
            }
        }
        "remove" => {
            let mut gone = vec![first.to_string()];
            while let Some(id) = gone.pop() {
                let children = menus.iter().filter(|item| is(item, "parentId", &id));
                gone.extend(children.filter_map(|(_, item)| id_of(item, "id")));
                menus.retain(|item| !is(item, "id", &id));
            }
        }
        "removeAll" => menus.retain(|(at, _)| *at != profile),
        _ => {}
    }
}

/// The items an extension shows on its button under `parent`.
fn entries(menus: &Items, profile: u64, extension: &str, parent: Option<&str>) -> Vec<MenuItem> {
    let mut out = Vec::new();
    for (_, entry) in menus.iter().filter(|(at, _)| *at == profile) {
        let text = |key| entry.get(key).and_then(Value::as_str).unwrap_or_default();
        let off = |key| entry.get(key) == Some(&Value::Bool(false));
        let contexts = entry.get("contexts").and_then(Value::as_array);
        let mut contexts = contexts
            .unwrap_or_default()
            .iter()
            .filter_map(Value::as_str);
        let here = parent.is_some() || contexts.any(|on| on == "action" || on == "all");
        if id_of(entry, "parentId").as_deref() != parent || !here || off("visible") {
            continue;
        }
        if text("type") == "separator" {
            out.push(MenuItem::Separator);
            continue;
        }
        let Some(id) = id_of(entry, "id") else {
            continue;
        };
        let under = entries(menus, profile, extension, Some(&id));
        if !under.is_empty() {
            out.push(MenuItem::Submenu {
                title: text("title").to_owned(),
                role: SubmenuRole::Plain,
                icon: None,
                items: under,
            });
            continue;
        }
        let run = [("id", extension), ("item", &*id)];
        let mut shown = item(text("title"), message("extensionMenuItem", &run));
        if let MenuItem::Item {
            enabled, checked, ..
        } = &mut shown
        {
            *enabled = !off("enabled");
            *checked = entry.get("checked") == Some(&Value::Bool(true));
        }
        out.push(shown);
    }
    out
}

/// What the end of the menu holds whatever is installed.
static FIXED: &[Entry] = &[
    Entry::Item(
        "",
        "Add Extension…",
        &[],
        crate::menus::Does::Run(
            r#"{"action":"createTab","payload":{"url":"https://chromewebstore.google.com"}}"#,
        ),
    ),
    Entry::Line,
    Entry::Item(
        "",
        "Manage Extensions",
        &[],
        crate::menus::Does::Run("openExtensions"),
    ),
    Entry::Item(
        "",
        "Check for Extension Updates",
        &[],
        crate::menus::Does::Run("checkExtensionUpdates"),
    ),
];

impl Host {
    /// The Extensions menu: each one that runs opens as its button does, or lists what it adds.
    pub(crate) fn extensions_menu(&self) -> Vec<MenuItem> {
        let mut menu = Vec::new();
        if let Ok(session) = self.session(self.private_space()) {
            let session = session.raw();
            let profile = self.profile();
            for addon in &profile.addons.borrow().items {
                if running(session, &addon.id).is_none() {
                    continue;
                }
                let open = message("openExtensionPopup", &[("id", &addon.id)]);
                let mut own = entries(&addon.menus, session, &addon.id, None);
                if own.is_empty() {
                    menu.push(item(addon.name(), open));
                    continue;
                }
                own.extend([MenuItem::Separator, item(&say("Open Popup"), open)]);
                menu.push(MenuItem::Submenu {
                    title: addon.name().to_owned(),
                    role: SubmenuRole::Plain,
                    icon: None,
                    items: own,
                });
            }
        }
        if !menu.is_empty() {
            menu.push(MenuItem::Separator);
        }
        menu.extend(items(FIXED, &self.app.shortcuts.borrow(), &mut Vec::new()));
        menu
    }

    /// Tells an extension the user chose one of its items, whose id is JSON.
    pub(super) fn choose_extension_item(&self, id: &str, payload: &Value<'_>) -> Result<()> {
        let session = self.session(self.private_space())?.raw();
        let chosen = payload.get("item").and_then(Value::as_str);
        let profile = self.profile();
        let mut catalog = profile.addons.borrow_mut();
        let Some(addon) = catalog.get_mut(id) else {
            return Ok(());
        };
        let mut known = addon.menus.iter().filter(|(at, _)| *at == session);
        let known = known.find(|(_, item)| id_of(item, "id").as_deref() == chosen);
        let Some(item) = known.map(|(_, item)| item.clone()) else {
            return Ok(());
        };
        let on = |item: &Value<'_>| item.get("checked") == Some(&Value::Bool(true));
        let kind = item.get("type").and_then(Value::as_str).unwrap_or_default();
        let checked = kind == "radio" || kind == "checkbox" && !on(&item);
        let mut info = vec![("editable", Value::Bool(false))];
        info.extend(item.get("id").map(|id| ("menuItemId", id.clone())));
        let parent = item.get("parentId").filter(|id| **id != Value::Null);
        info.extend(parent.map(|id| ("parentMenuItemId", id.clone())));
        if matches!(kind, "radio" | "checkbox") {
            info.push(("wasChecked", Value::Bool(on(&item))));
            info.push(("checked", Value::Bool(checked)));
            for (at, other) in &mut addon.menus {
                let same = other.get("id") == item.get("id");
                let group = kind == "radio"
                    && other.get("type") == item.get("type")
                    && other.get("parentId") == item.get("parentId");
                if *at == session && (same || group) {
                    super::put(other, "checked", Some(Value::Bool(same && checked)));
                }
            }
        }
        drop(catalog);
        let page = self.selected_state().unwrap_or_default();
        info.extend(page.map(|page| ("pageUrl", string(page.url()))));
        let tab = self.extension_tab().map_or(Value::Null, Value::Int);
        let args = Value::Array(vec![super::object(info), tab]).to_string();
        send_event(session, id, "contextMenus.onClicked", &args);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stitch_sdk::{json, window::MenuAction};

    fn follow(menus: &mut Items, name: &str, args: &str) {
        let args = json::parse(args).unwrap();
        change(menus, 7, name, args.as_array().unwrap());
    }

    #[test]
    fn a_button_lists_the_items_made_for_it() {
        let mut menus = Items::new();
        for item in [
            r#"[{"id":"a","title":"A","contexts":["action"]}]"#,
            r#"[{"id":"page","title":"Page","contexts":["page"]}]"#,
            r#"[{"id":"more","title":"More","contexts":["all"]}]"#,
            r#"[{"id":5,"title":"Five","parentId":"more","type":"checkbox","checked":true}]"#,
        ] {
            follow(&mut menus, "create", item);
        }
        follow(
            &mut menus,
            "update",
            r#"["a",{"title":"B","enabled":false}]"#,
        );
        let shown = entries(&menus, 7, "ext", None);
        let [
            MenuItem::Item { title, enabled, .. },
            MenuItem::Submenu { items, .. },
        ] = &shown[..]
        else {
            panic!("{shown:?}");
        };
        assert_eq!((&**title, *enabled), ("B", false));
        let [
            MenuItem::Item {
                checked, action, ..
            },
        ] = &items[..]
        else {
            panic!("{items:?}");
        };
        let run = r#"{"action":"extensionMenuItem","payload":{"id":"ext","item":"5"}}"#;
        assert_eq!((*checked, action), (true, &MenuAction::Command(run.into())));
        assert!(
            entries(&menus, 8, "ext", None).is_empty(),
            "another session"
        );
        follow(&mut menus, "remove", r#"["more"]"#);
        assert_eq!(menus.len(), 2, "children go with their parent");
        follow(&mut menus, "removeAll", "[]");
        assert!(menus.is_empty());
    }
}
