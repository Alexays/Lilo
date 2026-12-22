//! The page zoom kept per site: the profile's in lilo-store's zoom store, holding only levels other than the default; a
//! private space's in memory, any level, over the profile's, until it closes. Hosts are trimmed and lowercased. A lookup
//! reads memory under a read lock, with no disk work and no allocation for a lowercase host.

use std::borrow::Cow;
use std::collections::HashMap;
use std::io;
use std::sync::{Mutex, PoisonError};

use lilo_store::tabs::Id;
use stitch_sdk::json::{self, Value};

use super::{Core, text};
use crate::session;

impl Core {
    pub fn zoom(&self, site: &str, partition: Option<&str>) -> Option<f64> {
        let site = host(site);
        if let Some(partition) = partition {
            let levels = self
                .partitions
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if let Some(&v) = levels.get(&format!("{partition} {site}")) {
                return Some(v);
            }
        }
        let levels = self.zoom.read().unwrap_or_else(PoisonError::into_inner);
        hosts(&site).find_map(|name| levels.get(name))
    }

    pub fn zoom_levels(&self) -> Vec<u8> {
        let guard = self.zoom.read().unwrap_or_else(PoisonError::into_inner);
        let mut list: Vec<_> = guard.levels().collect();
        list.sort_unstable_by_key(|(site, _)| *site);
        let mut out = br#"{"event":"zoomLevelsLoaded","levels":["#.to_vec();
        for (site, level) in list {
            if out.last() != Some(&b'[') {
                out.push(b',');
            }
            out.extend_from_slice(br#"{"host":"#);
            json::string(&mut out, site);
            out.extend_from_slice(br#","zoom":"#);
            json::number(&mut out, level);
            out.push(b'}');
        }
        drop(guard);
        out.extend_from_slice(b"]}");
        out
    }

    /// The factor pages of `site` show at.
    pub fn zoom_level(&self, private: Option<Id>, site: &str) -> f64 {
        let level = if private.is_some() {
            let session = self.profile(private);
            session.and_then(|session| {
                hosts(&host(site)).find_map(|name| session::zoom(session.raw(), name))
            })
        } else {
            self.zoom(site, None).map(session::percent)
        };
        let level = level.unwrap_or_else(|| session::default_zoom(&self.settings));
        f64::from(level) / 100.
    }

    /// A private profile's session holds its only copy of the levels.
    pub fn adjust_zoom(
        &self,
        private: Option<Id>,
        site: &str,
        delta: i32,
    ) -> stitch_sdk::Result<f64> {
        let mut regular = private
            .is_none()
            .then(|| self.zoom.write().unwrap_or_else(PoisonError::into_inner));
        let profile = self.profile(private).ok_or(stitch_sdk::Error::Gone)?.raw();
        let level = |name: &str| match &regular {
            Some(zoom) => zoom.get(name).map(session::percent),
            None => session::zoom(profile, name),
        };
        let default = hosts(site)
            .skip(1)
            .find_map(level)
            .unwrap_or_else(|| session::default_zoom(&self.settings));
        let prior = level(site);
        let current = prior.unwrap_or(default);
        let next = if delta == 0 {
            default
        } else {
            current.saturating_add_signed(delta).clamp(25, 500)
        };
        let factor = f64::from(next) / 100.;
        let stored = (next != default).then_some(next);
        if prior != stored {
            session::update_site(profile, site, |p| p.zoom_percent = stored.unwrap_or(0))?;
            if let Some(zoom) = &mut regular {
                zoom.set(site, stored.map(|_| factor));
            }
        }
        drop(regular);
        Ok(factor)
    }
}

/// A private space's levels, by `"<partition> <host>"`.
pub type Partitions = Mutex<HashMap<String, f64>>;

// Stitch PageRules uses the nearest matching host, then the profile default.
fn hosts(site: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(site), |site| {
        site.split_once('.').map(|(_, parent)| parent)
    })
}

fn host(host: &str) -> Cow<'_, str> {
    let host = host.trim();
    if host.bytes().any(|byte| byte.is_ascii_uppercase()) || !host.is_ascii() {
        Cow::Owned(host.to_lowercase())
    } else {
        Cow::Borrowed(host)
    }
}

fn entry<'a>(value: &'a Value<'_>) -> Option<(Cow<'a, str>, f64)> {
    let site = host(text(value, "host")?);
    let level = value.get("zoom")?.as_f64()?;
    (!site.is_empty() && level.is_finite()).then_some((site, level))
}

pub(super) fn run(core: &Core, action: &str, payload: &Value<'_>) -> io::Result<()> {
    let write = || core.zoom.write().unwrap_or_else(PoisonError::into_inner);
    match action {
        // `{"host","zoom","default","partition"}`: the profile keeps no level at the default.
        "zoom.set" => {
            let Some((site, level)) = entry(payload) else {
                return Ok(());
            };
            if let Some(partition) = text(payload, "partition") {
                core.partitions
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(format!("{partition} {site}"), level);
            } else {
                let default = payload.get("default").and_then(Value::as_f64);
                write().set(
                    &site,
                    Some(level).filter(|v| default.is_none_or(|d| (v - d).abs() >= 0.01)),
                );
            }
        }
        // The app's, from an older store: `[{"host","zoom"}]`.
        "zoom.import" => {
            let levels: Vec<_> = payload
                .get("levels")
                .and_then(Value::as_array)
                .unwrap_or_default()
                .iter()
                .filter_map(entry)
                .collect();
            write().import(levels.iter().map(|(site, level)| (site.as_ref(), *level)))?;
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
        std::fs::create_dir(&dir).unwrap();
        let core = Core::open(&dir, |_| {}).unwrap();
        let set = |payload| call(&core, "zoom.set", payload);
        set(r#"{"host":" Example.COM ","zoom":1.5,"default":1}"#);
        set(r#"{"host":"other.example","zoom":1.1,"default":1.1}"#);
        assert_eq!(core.zoom("example.com", None), Some(1.5));
        assert_eq!(
            core.zoom("other.example", None),
            None,
            "the default is not kept"
        );
        set(r#"{"host":"example.com","zoom":0.8,"partition":"space"}"#);
        set(r#"{"host":"private.example","zoom":1,"partition":"space"}"#);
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
            String::from_utf8(core.zoom_levels()).unwrap(),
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
        call(
            &core,
            "zoom.set",
            r#"{"host":"example.com","zoom":1,"default":1}"#,
        );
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
