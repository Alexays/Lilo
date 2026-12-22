use super::super::text;
use crate::conversations::DEFAULTS;
use lilo_store::settings::Settings;
use std::io::Write as _;
use stitch_sdk::json::{self, Value};

const EDGES: &[&str] = &["left", "right", "top", "bottom"];
const ADDRESSES: &[&str] = &["tabs", "page", "hidden"];

pub fn layout(settings: &Settings) -> (&'static str, &'static str) {
    let choice = |key: &str, values: &[&'static str]| {
        settings.get(key, |v| values.iter().copied().find(|&s| Some(s) == v))
    };
    let edge = choice("tabPosition", EDGES).unwrap_or("left");
    let address = choice("addressPlacement", ADDRESSES).unwrap_or(match edge {
        "right" | "bottom" => "page",
        _ => "tabs",
    });
    (edge, address)
}

/// Every setting, with the default of those that have one and no value.
pub(super) fn loaded(settings: &Settings, out: &mut Vec<u8>) {
    out.extend_from_slice(br#"{"event":"settingsLoaded","settings":{"#);
    let mut write = |key: &str, value: &str| {
        if out.last() != Some(&b'{') {
            out.push(b',');
        }
        json::string(out, key);
        out.push(b':');
        json::string(out, value);
    };
    settings.each(&mut write);
    for (key, value) in DEFAULTS {
        if settings.get(key, |known| known.is_none()) {
            write(key, value);
        }
    }
    out.extend_from_slice(b"}}");
}

pub(super) fn set(settings: &Settings, payload: &Value<'_>, out: &mut Vec<u8>) {
    let (Some(key), Some(value)) = (text(payload, "key"), text(payload, "value")) else {
        return;
    };
    if settings.get(key, |old| old == Some(value)) {
        return;
    }
    // An emptied text brings its default back.
    if value.is_empty() && DEFAULTS.iter().any(|(known, _)| *known == key) {
        settings.set(key, None);
        return loaded(settings, out);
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
