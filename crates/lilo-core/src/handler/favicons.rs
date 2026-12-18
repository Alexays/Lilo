//! The profile's favicons: the app fetches and decodes a page's icon, then puts it here with the page's address, keyed by
//! its site. A `partition` names a private space, whose icons stay in memory and apart from the profile's.

use std::collections::HashSet;
use std::io;

use lilo_store::favicons::{Favicons, List, Put, key};
use lilo_store::history::site_host;
use lilo_store::tabs::Tabs;
use stitch_sdk::json::{self, Value};

use super::tabs::{parse_id, write_id};
use super::{now_ms, number, text, time};

fn urls<'v>(payload: &'v Value<'_>) -> impl Iterator<Item = &'v str> {
    payload
        .get("urls")
        .and_then(Value::as_array)
        .unwrap_or_default()
        .iter()
        .filter_map(Value::as_str)
}

fn put<'v>(payload: &'v Value<'_>, checked: i64) -> Put<'v> {
    Put {
        data_url: text(payload, "dataURL").unwrap_or_default(),
        color: text(payload, "color").unwrap_or_default(),
        icon_url: text(payload, "iconURL").unwrap_or_default(),
        checked,
    }
}

pub(super) fn run(
    favicons: &mut Favicons,
    window: Option<u64>,
    action: &str,
    payload: &Value<'_>,
    out: &mut Vec<u8>,
) -> io::Result<()> {
    let partition = text(payload, "partition");
    let site = || site_host(text(payload, "url").unwrap_or_default());
    match action {
        "favicons.put" => {
            let site = site();
            if !site.is_empty() {
                favicons.put(&key(partition, &site), &put(payload, now_ms()))?;
            }
        }
        // `{"<site>":{"dataURL","color","iconURL","checked"}}` of the urls' sites that have one.
        "favicons.get" => {
            out.push(b'{');
            let mut seen = HashSet::new();
            for site in urls(payload).map(site_host) {
                if site.is_empty() || seen.contains(&site) {
                    continue;
                }
                let Some(icon) = favicons.get(&key(partition, &site)) else {
                    continue;
                };
                if !seen.is_empty() {
                    out.push(b',');
                }
                json::string(out, &site);
                out.extend_from_slice(b":{\"dataURL\":");
                icon.write_data_url(out);
                out.extend_from_slice(b",\"color\":");
                json::string(out, icon.color());
                out.extend_from_slice(b",\"iconURL\":");
                json::string(out, icon.icon_url());
                out.extend_from_slice(b",\"checked\":");
                time(out, icon.checked());
                out.push(b'}');
                seen.insert(site);
            }
            out.push(b'}');
        }
        // `{"<site>":"<data URL>"}` of the urls' sites whose icon the window's `list` does not hold yet.
        "favicons.join" => {
            let list = match text(payload, "list").unwrap_or_default() {
                "archivedTabs" => List::ArchivedTabs,
                "sidebar" => List::Sidebar,
                other => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("unknown list {other}"),
                    ));
                }
            };
            let sites: Vec<String> = urls(payload).map(site_host).collect();
            favicons.join(
                out,
                window,
                list,
                partition,
                sites.iter().map(String::as_str),
            );
        }
        "favicons.remove" => favicons.remove(&key(partition, &site()))?,
        "favicons.forget" => {
            if let Some(window) = window {
                favicons.forget(window);
            }
        }
        // The app's: another browser's icons, or an older store's, newest first, `[{url, dataURL, color, checked}]`. An
        // icon keeps when it was fetched, else counts as fetched now: a move never sends every site's icon again at once.
        "favicons.import" => favicons.import(
            payload
                .get("icons")
                .and_then(Value::as_array)
                .unwrap_or_default()
                .iter()
                .map(|icon| {
                    (
                        site_host(text(icon, "url").unwrap_or_default()),
                        put(icon, number(icon.get("checked")).unwrap_or_else(now_ms)),
                    )
                })
                .filter(|(site, _)| !site.is_empty()),
        )?,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("unknown action {action}"),
            ));
        }
    }
    Ok(())
}

/// Posts a `browserStatePatch` carrying `url`'s site icon to each window showing `space` whose sidebar does not hold
/// that icon yet.
pub(super) fn push(tabs: &Tabs, favicons: &mut Favicons, payload: &Value<'_>) -> io::Result<()> {
    let Some(space) = text(payload, "space").and_then(parse_id) else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "missing space"));
    };
    let site = site_host(text(payload, "url").unwrap_or_default());
    if site.is_empty() {
        return Ok(());
    }
    let partition = text(payload, "partition");
    for (window, shown) in tabs.shown() {
        if shown != space {
            continue;
        }
        let mut icons = Vec::new();
        favicons.join(
            &mut icons,
            Some(window),
            List::Sidebar,
            partition,
            [site.as_str()],
        );
        if icons == b"{}" {
            continue;
        }
        let mut patch = Vec::with_capacity(96 + icons.len());
        patch.extend_from_slice(br#"{"event":"browserStatePatch","changedSpaceId":"#);
        write_id(&mut patch, space);
        patch.extend_from_slice(br#","operations":[],"favicons":"#);
        patch.extend_from_slice(&icons);
        patch.push(b'}');
        crate::chrome::post(window, patch);
    }
    Ok(())
}
