use super::{Host, MenuAction, MenuItem, Result, Value, ViewHandle, page};
use lilo_core::outside::outside;
use stitch_sdk::{HangAnswer, Navigate};

/// The site of a web page.
pub(super) fn host_of(url: &str) -> Option<String> {
    super::host(url).filter(|host| super::web_url(url) && !host.is_empty())
}

fn destinations(
    entries: &[(String, String)],
    current: u32,
    forward: bool,
) -> impl Iterator<Item = (i32, &(String, String))> {
    (1..=i32::MAX).map_while(move |distance| {
        let delta = if forward { distance } else { -distance };
        let index = current.checked_add_signed(delta)?;
        Some((delta, entries.get(index as usize)?))
    })
}

fn menu(entries: &[(String, String)], current: u32, forward: bool) -> Vec<MenuItem> {
    destinations(entries, current, forward)
        .map(|(delta, (url, title))| {
            let label = if title.trim().is_empty() { url } else { title };
            MenuItem::new(label, MenuAction::Command(delta.to_string()), None)
        })
        .collect()
}

pub(super) fn reload(view: ViewHandle) -> stitch_sdk::Result<()> {
    if view.state()?.unresponsive() {
        view.answer_hang(HangAnswer::Reload)
    } else {
        view.navigate(Navigate::Reload)
    }
}

impl Host {
    pub(super) fn navigation_target(&self) -> Option<ViewHandle> {
        let page = || {
            self.page().view()?;
            self.active().and_then(page::view)
        };
        self.peek.view().or_else(page)
    }

    pub(super) fn history(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let Some(view) = self.navigation_target() else {
            return Ok(());
        };
        match action {
            "reload" => reload(view)?,
            "reloadWithoutCache" => view.navigate(Navigate::Refetch)?,
            "showCachedCopy" => view.navigate(Navigate::Cached)?,
            "loadBypassingContentBlocker" => view.navigate(Navigate::Unfiltered)?,
            "goBack" => view.navigate(Navigate::Go(-1))?,
            "goForward" => view.navigate(Navigate::Go(1))?,
            "stopLoading" => view.navigate(Navigate::Stop)?,
            "openHistoryInNewTab" => {
                let state = view.state()?;
                let forward = payload.get("forward").is_some_and(Value::truthy);
                let background = !payload.get("foreground").is_some_and(Value::truthy);
                if let Some((_, (url, _))) =
                    destinations(state.history_entries(), state.history_index(), forward).next()
                    && super::web_url(url)
                {
                    self.new_tab(url, background)?;
                }
            }
            "showBackHistoryMenu" | "showForwardHistoryMenu" => {
                let state = view.state()?;
                let items = menu(
                    state.history_entries(),
                    state.history_index(),
                    action == "showForwardHistoryMenu",
                );
                if items.is_empty() {
                    return Ok(());
                }
                let point = |key| payload.get(key).and_then(Value::as_f64).unwrap_or_default();
                let Some(command) = outside().popup_menu(
                    &self.window,
                    &items,
                    point("x"),
                    point("y") + point("height"),
                )?
                else {
                    return Ok(());
                };
                // The native menu runs a nested event loop. A relative jump must still refer to the same entry.
                if self.navigation_target() == Some(view) {
                    let now = view.state()?;
                    if now.history_index() == state.history_index()
                        && now.history_entries() == state.history_entries()
                    {
                        view.navigate(Navigate::Go(command.parse()?))?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_menus_use_relative_offsets_nearest_first_even_for_duplicate_titles() {
        let entries = ["", "Same", "Current", "Same", "Last"]
            .map(|title| ("https://example.com/".into(), title.into()));
        let item =
            |name, offset: &str| MenuItem::new(name, MenuAction::Command(offset.into()), None);
        assert_eq!(
            menu(&entries, 2, false),
            [item("Same", "-1"), item("https://example.com/", "-2")]
        );
        assert_eq!(
            menu(&entries, 2, true),
            [item("Same", "1"), item("Last", "2")]
        );
        assert!(menu(&entries, 0, false).is_empty());
        assert!(menu(&entries, 4, true).is_empty());
        assert!(menu(&[], 0, false).is_empty());
    }
}
