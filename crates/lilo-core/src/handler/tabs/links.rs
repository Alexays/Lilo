use super::{Field, Section, Value, id_of, insert, io, number, text};
use crate::{handler::Core, page};
use lilo_store::tabs::Siblings;

impl Core {
    pub fn open_dropped_links(&self, window: u64, payload: &Value<'_>) -> io::Result<bool> {
        let Some(urls) = payload.get("urls").and_then(Value::as_array) else {
            return Ok(false);
        };
        let mut links = urls
            .iter()
            .filter_map(Value::as_str)
            .filter(|url| page::web_url(url) && lilo_store::import::host(url).is_some());
        if payload.get("tabId").is_some() {
            let (Some(id), Some(url)) = (id_of(payload, "tabId"), links.next()) else {
                return Ok(false);
            };
            let Some(space) = self.with_tabs(|tabs| {
                let node = tabs.node(id)?;
                (node.tab().is_some()
                    && node.space == tabs.shown_space(window)?
                    && !tabs.locked(id))
                .then_some(node.space)
            }) else {
                return Ok(false);
            };
            page::load(id, url).map_err(io::Error::other)?;
            return self.edit_tabs(|tabs, now| {
                tabs.activate(window, space, id, now)?;
                tabs.update(id, &[(Field::Url, Some(url))])?;
                Ok(true)
            });
        }
        let Some(section) = text(payload, "section").and_then(Section::parse) else {
            return Ok(false);
        };
        let parent = id_of(payload, "parentFolderId");
        if (parent.is_none() && payload.get("parentFolderId") != Some(&Value::Null))
            || payload.get("index").is_some()
            || number(payload.get("fallbackIndex")).is_none_or(|n| n < 0)
        {
            return Ok(false);
        }
        self.edit_tabs(|tabs, now| {
            let Some(space) = tabs.shown_space(window) else {
                return Ok(false);
            };
            let target = Siblings {
                space,
                parent,
                section,
            };
            let Some(first) = tabs.insert_links(target, insert(payload), links, now) else {
                return Ok(false);
            };
            tabs.activate(window, space, first, now)?;
            Ok(true)
        })
    }
}
