use super::{Field, Host, Id, Result, page, web_url};
use lilo_store::tabs::Section;

impl Host {
    pub(super) fn navigate_tab(&self, id: Id, url: &str) -> Result<()> {
        let early = self.take_preload(Some(id), url);
        let pending = page::load(id, url)?;
        self.core().edit_tabs(|tabs, _| tabs.update(id, &pending))?;
        if let Some(page) = early {
            page.adopt(&self.core(), id)?;
        }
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
        let Some((section, destination)) = self.core().with_tabs(|tabs| {
            let node = tabs.node(id)?;
            let tab = node.tab()?;
            if Some(node.space) != tabs.shown_space(self.id) || tabs.locked(id) {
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
        match (action, destination) {
            ("duplicateActiveTab", Some(url)) => self.new_tab(&url, false)?,
            ("returnTabHome", Some(url)) => self.navigate_tab(id, &url)?,
            ("setTabHomeURL", _) if !url.is_empty() => {
                self.core()
                    .edit_tabs(|tabs, _| tabs.set_home(id, Some(url)))?;
            }
            ("bookmarkTab" | "unbookmarkTab" | "pinTab" | "unpinTab" | "togglePinActiveTab", _) => {
                self.core().edit_tabs(|tabs, now| match action {
                    "togglePinActiveTab" => tabs.set_pinned(id, section != Section::Pinned, now),
                    "pinTab" | "unpinTab" => tabs.set_pinned(id, action == "pinTab", now),
                    _ => tabs.set_bookmarked(id, action == "bookmarkTab", now),
                })?;
                if self.panes.multiple() && self.panes.contains(id) {
                    self.panes.mount(self, true)?;
                } else if self.glanced.get() == Some(id)
                    && self.core().tab_space(self.id, id).is_none()
                {
                    self.end_glance()?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}
