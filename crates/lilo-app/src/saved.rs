use super::{Field, Host, Id, Result, WINDOW, page, web_url};
use lilo_store::tabs::Section;

impl Host {
    pub(super) fn navigate_tab(&self, id: Id, url: &str) -> Result<()> {
        page::load(id, url)?;
        self.core
            .edit_tabs(|tabs, _| tabs.update(id, &[(Field::Url, Some(url))]))?;
        if self.active() == Some(id) {
            if self.page().view().is_some() {
                self.focus(self.page())?;
            } else {
                self.show()?;
            }
        }
        Ok(())
    }

    pub(super) fn saved_tab(&self, action: &str, target: Option<Id>, url: &str) -> Result<()> {
        let Some(id) = target else { return Ok(()) };
        let Some((section, destination)) = self.core.with_tabs(|tabs| {
            let node = tabs.node(id)?;
            let tab = node.tab()?;
            if Some(node.space) != tabs.shown_space(WINDOW) || tabs.locked(id) {
                return None;
            }
            if matches!(action, "returnTabHome" | "setTabHomeURL")
                && (tab.closed() || node.section == Section::Unpinned)
            {
                return None;
            }
            let destination = match action {
                "duplicateActiveTab" => tab.get(Field::Url),
                "returnTabHome" => tab.get(Field::HomeUrl),
                _ => None,
            };
            Some((
                node.section,
                destination.filter(|url| web_url(url)).map(str::to_owned),
            ))
        }) else {
            return Ok(());
        };
        match action {
            "duplicateActiveTab" | "returnTabHome" => {
                let Some(url) = destination else {
                    return Ok(());
                };
                if action == "duplicateActiveTab" {
                    self.new_tab(&url, false)?;
                } else {
                    self.navigate_tab(id, &url)?;
                }
            }
            "setTabHomeURL" if !url.is_empty() => {
                self.core
                    .edit_tabs(|tabs, _| tabs.set_home(id, Some(url)))?;
            }
            "bookmarkTab" | "unbookmarkTab" | "unpinTab" | "togglePinActiveTab" => {
                self.core.edit_tabs(|tabs, now| match action {
                    "togglePinActiveTab" => tabs.set_pinned(id, section != Section::Pinned, now),
                    "unpinTab" => tabs.set_pinned(id, false, now),
                    _ => tabs.set_bookmarked(id, action == "bookmarkTab", now),
                })?;
                if self.glanced.get() == Some(id) && self.core.tab_space(WINDOW, id).is_none() {
                    self.end_glance()?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}
