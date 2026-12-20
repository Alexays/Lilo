use super::super::text;
use lilo_store::settings::Settings;
use std::io::Write as _;
use stitch_sdk::json::Value;

const EDGES: &[&str] = &["left", "right", "top", "bottom"];
const ADDRESSES: &[&str] = &["tabs", "page", "hidden"];

pub(super) fn layout(settings: &Settings) -> (&'static str, &'static str) {
    let edge = settings
        .get("tabPosition", |v| {
            EDGES.iter().copied().find(|&s| Some(s) == v)
        })
        .unwrap_or("left");
    let address = settings
        .get("addressPlacement", |v| {
            ADDRESSES.iter().copied().find(|&s| Some(s) == v)
        })
        .unwrap_or(match edge {
            "right" | "bottom" => "page",
            _ => "tabs",
        });
    (edge, address)
}

pub(super) fn set(settings: &Settings, payload: &Value<'_>, out: &mut Vec<u8>) {
    let (Some(key), Some(value)) = (text(payload, "key"), text(payload, "value")) else {
        return;
    };
    if settings.get(key, |old| old == Some(value)) {
        return;
    }
    let choices = match key {
        "tabPosition" => EDGES,
        "addressPlacement" => ADDRESSES,
        _ => {
            settings.set(key, Some(value));
            crate::session::changed(settings, key);
            return;
        }
    };
    if !choices.contains(&value) {
        return;
    }
    let before = layout(settings);
    settings.set(key, Some(value));
    let (position, address) = layout(settings);
    if before != (position, address) {
        let _ = write!(
            out,
            r#"{{"event":"tabLayoutChanged","position":"{position}","address":"{address}"}}"#
        );
    }
}
