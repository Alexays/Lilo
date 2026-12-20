//! The page zoom kept per site: the profile's in lilo-store's zoom store, holding only levels other than the default; a
//! private space's in memory, any level, over the profile's, until it closes. Hosts are trimmed and lowercased. A lookup
//! reads memory under a read lock, with no disk work and no allocation for a lowercase host.

use std::borrow::Cow;
use std::collections::HashMap;
use std::io;
use std::sync::{Mutex, PoisonError, RwLock, atomic::Ordering};

use lilo_store::zoom::Zoom;
use stitch_sdk::json::{self, Value};

use super::{Core, text};
use crate::session;

impl Core {
    pub fn adjust_zoom(&self, site: &str, delta: i32) -> stitch_sdk::Result<f64> {
        let default = session::default_zoom(&self.settings);
        let mut zoom = self.zoom.write().unwrap_or_else(PoisonError::into_inner);
        let prior = zoom.get(site);
        let current = prior.map_or(default, session::percent);
        let next = if delta == 0 {
            default
        } else {
            current.saturating_add_signed(delta).clamp(25, 500)
        };
        let level = f64::from(next) / 100.;
        let stored = (next != default).then_some(level);
        if prior != stored {
            let profile = self.stitch_profile.load(Ordering::Acquire);
            session::update_site(profile, site, |p| {
                p.zoom_percent = if stored.is_some() { next } else { 0 }
            })?;
            zoom.set(site, stored);
        }
        drop(zoom);
        Ok(level)
    }
}

/// A private space's levels, by `"<partition> <host>"`.
pub type Partitions = Mutex<HashMap<String, f64>>;

fn host(host: &str) -> Cow<'_, str> {
    let host = host.trim();
    if host.bytes().any(|byte| byte.is_ascii_uppercase()) || !host.is_ascii() {
        Cow::Owned(host.to_lowercase())
    } else {
        Cow::Borrowed(host)
    }
}

/// The level kept for `site`: the private space's of `partition` first, then the profile's.
pub fn level(
    zoom: &RwLock<Zoom>,
    partitions: &Partitions,
    site: &str,
    partition: Option<&str>,
) -> Option<f64> {
    let site = host(site);
    let private = partition.and_then(|partition| {
        let key = format!("{partition} {site}");
        partitions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
            .copied()
    });
    private.or_else(|| {
        zoom.read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&site)
    })
}

pub(super) fn run(
    zoom: &RwLock<Zoom>,
    partitions: &Partitions,
    action: &str,
    payload: &Value<'_>,
    out: &mut Vec<u8>,
) -> io::Result<()> {
    let site = host(text(payload, "host").unwrap_or_default());
    let write = || zoom.write().unwrap_or_else(PoisonError::into_inner);
    match action {
        // `{"host","zoom","default","partition"}`: the profile keeps no level at the default.
        "zoom.set" => {
            let Some(level) = payload.get("zoom").and_then(Value::as_f64) else {
                return Ok(());
            };
            if site.is_empty() || !level.is_finite() {
                return Ok(());
            }
            if let Some(partition) = text(payload, "partition") {
                partitions
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(format!("{partition} {site}"), level);
            } else if payload
                .get("default")
                .and_then(Value::as_f64)
                .is_some_and(|default| (level - default).abs() < 0.01)
            {
                write().set(&site, None);
            } else {
                write().set(&site, Some(level));
            }
        }
        "zoom.remove" => write().set(&site, None),
        // `{"event":"zoomLevelsLoaded","levels":[{"host","zoom"}]}`, sorted by host, ready for the chrome.
        "zoom.state" => {
            let guard = zoom.read().unwrap_or_else(PoisonError::into_inner);
            let mut list: Vec<(&str, f64)> = guard.levels().collect();
            list.sort_unstable_by_key(|(site, _)| *site);
            out.extend_from_slice(br#"{"event":"zoomLevelsLoaded","levels":["#);
            for (at, (site, level)) in list.into_iter().enumerate() {
                if at > 0 {
                    out.push(b',');
                }
                out.extend_from_slice(br#"{"host":"#);
                json::string(out, site);
                out.extend_from_slice(br#","zoom":"#);
                json::number(out, level);
                out.push(b'}');
            }
            out.extend_from_slice(b"]}");
            drop(guard);
        }
        // The app's, from an older store: `[{"host","zoom"}]`.
        "zoom.import" => {
            let levels: Vec<(String, f64)> = payload
                .get("levels")
                .and_then(Value::as_array)
                .unwrap_or_default()
                .iter()
                .filter_map(|entry| {
                    let site = host(text(entry, "host")?).into_owned();
                    let level = entry
                        .get("zoom")?
                        .as_f64()
                        .filter(|level| level.is_finite())?;
                    (!site.is_empty()).then_some((site, level))
                })
                .collect();
            write().import(levels.iter().map(|(site, level)| (site.as_str(), *level)))?;
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("unknown action {action}"),
            ));
        }
    }
    Ok(())
}

/// Frees a private space's levels: it closed.
pub fn drop_partition(partitions: &Partitions, partition: &str) {
    let prefix = format!("{partition} ");
    partitions
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .retain(|key, _| !key.starts_with(&prefix));
}

#[cfg(test)]
mod tests {
    use crate::handler::Core;

    fn call(core: &Core, action: &str, payload: &str) -> String {
        let message = format!(r#"{{"action":"{action}","payload":{payload}}}"#);
        String::from_utf8(core.handle(message.as_bytes())).unwrap()
    }

    #[test]
    fn the_profile_keeps_levels_but_the_default_and_a_private_space_its_own_until_it_closes() {
        let dir = std::env::temp_dir().join(format!("lilo-zoom-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let core = Core::open(&dir, |_| {}).unwrap();
        call(
            &core,
            "zoom.set",
            r#"{"host":" Example.COM ","zoom":1.5,"default":1}"#,
        );
        call(
            &core,
            "zoom.set",
            r#"{"host":"other.example","zoom":1.1,"default":1.1}"#,
        );
        assert_eq!(core.zoom("example.com", None), Some(1.5));
        assert_eq!(
            core.zoom("other.example", None),
            None,
            "the default is not kept"
        );
        call(
            &core,
            "zoom.set",
            r#"{"host":"example.com","zoom":0.8,"partition":"space"}"#,
        );
        call(
            &core,
            "zoom.set",
            r#"{"host":"private.example","zoom":1,"partition":"space"}"#,
        );
        assert_eq!(core.zoom("EXAMPLE.com", Some("space")), Some(0.8));
        assert_eq!(
            core.zoom("private.example", Some("space")),
            Some(1.0),
            "any level"
        );
        assert_eq!(
            core.zoom("example.com", Some("other")),
            Some(1.5),
            "the profile's under"
        );
        assert_eq!(
            call(&core, "zoom.state", "{}"),
            r#"{"event":"zoomLevelsLoaded","levels":[{"host":"example.com","zoom":1.5}]}"#
        );
        call(&core, "dropPartition", r#"{"partition":"space"}"#);
        assert_eq!(core.zoom("example.com", Some("space")), Some(1.5));
        let older = r#"{"levels":[{"host":"older.example","zoom":1.25}]}"#;
        call(&core, "zoom.import", older);
        assert_eq!(
            core.zoom("older.example", None),
            None,
            "an import fills only a store never written"
        );
        drop(core);

        let core = Core::open(&dir, |_| {}).unwrap();
        assert_eq!(core.zoom("example.com", None), Some(1.5));
        assert_eq!(
            core.zoom("private.example", Some("space")),
            None,
            "a private level never reaches the disk"
        );
        call(&core, "zoom.remove", r#"{"host":"example.com"}"#);
        assert_eq!(core.zoom("example.com", None), None);
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_older_stores_levels_move_in_once() {
        let dir = std::env::temp_dir().join(format!("lilo-zoom-move-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let core = Core::open(&dir, |_| {}).unwrap();
        let older = r#"{"levels":[{"host":"Older.example","zoom":1.25},{"host":"","zoom":2}]}"#;
        assert_eq!(call(&core, "zoom.import", older), "");
        drop(core);
        let core = Core::open(&dir, |_| {}).unwrap();
        assert_eq!(core.zoom("older.example", None), Some(1.25));
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
