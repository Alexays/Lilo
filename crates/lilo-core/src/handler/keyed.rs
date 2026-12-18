//! Values kept per owner, as `"<owner> <key>"` to the value's JSON: the settings a profile's extensions control and
//! their user scripts, by extension id, and the app's state, by profile id. An owner holds no space. Each action is the
//! store's name, a dot, then its verb.

use std::io;

use lilo_store::settings::Settings;
use stitch_sdk::json::{self, Value};

use super::text;

pub(super) fn run(
    settings: &Settings,
    action: &str,
    payload: &Value<'_>,
    out: &mut Vec<u8>,
) -> io::Result<()> {
    let owner = text(payload, "owner").unwrap_or_default();
    let prefix = format!("{owner} ");
    match action.split_once('.').map_or("", |(_, verb)| verb) {
        // `{"<owner> <key>":<value>}`, an `owner`'s alone when one is given (and narrowed by `prefix` when given).
        "list" => {
            let filter = text(payload, "prefix").unwrap_or_default();
            let key_prefix = if owner.is_empty() {
                String::new()
            } else {
                format!("{prefix}{filter}")
            };
            out.push(b'{');
            settings.each(|key, value| {
                if !key_prefix.is_empty() && !key.starts_with(&key_prefix) {
                    return;
                }
                if out.len() > 1 {
                    out.push(b',');
                }
                json::string(out, key);
                out.push(b':');
                out.extend_from_slice(value.as_bytes());
            });
            out.push(b'}');
        }
        // `{"owner","key","value"}`, the value as JSON; none removes it.
        "set" => {
            let value = text(payload, "value");
            if owner.is_empty() || owner.contains(' ') {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "no owner"));
            }
            if value.is_some_and(|value| json::parse(value).is_err()) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "a value not JSON",
                ));
            }
            settings.set(
                &format!("{prefix}{}", text(payload, "key").unwrap_or_default()),
                value,
            );
        }
        "removeAll" => {
            let mut keys = Vec::new();
            settings.each(|key, _| {
                if key.starts_with(&prefix) {
                    keys.push(key.to_owned());
                }
            });
            for key in keys {
                settings.set(&key, None);
            }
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

#[cfg(test)]
mod tests {
    use crate::handler::Core;

    fn call(core: &Core, action: &str, payload: &str) -> String {
        let message = format!(r#"{{"action":"{action}","payload":{payload}}}"#);
        String::from_utf8(core.handle(message.as_bytes())).unwrap()
    }

    #[test]
    fn values_survive_a_reopen_and_go_with_their_owner() {
        let dir =
            std::env::temp_dir().join(format!("lilo-extension-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let core = Core::open(&dir, |_| {}).unwrap();
        let set = |payload| call(&core, "extensionSettings.set", payload);
        set(r#"{"owner":"a","key":"proxy","value":"{\"mode\":\"direct\"}"}"#);
        set(r#"{"owner":"a","key":"instanceID","value":"\"id\""}"#);
        set(r#"{"owner":"b","key":"proxy","value":"[1,2]"}"#);
        set(r#"{"owner":"b","key":"gone","value":"1"}"#);
        set(r#"{"owner":"b","key":"gone"}"#);
        assert!(set(r#"{"owner":"b","key":"bad","value":"{"}"#).starts_with(r#"{"error""#));
        drop(core);

        let core = Core::open(&dir, |_| {}).unwrap();
        assert_eq!(
            call(&core, "extensionSettings.list", "{}"),
            r#"{"a instanceID":"id","a proxy":{"mode":"direct"},"b proxy":[1,2]}"#
        );
        assert_eq!(
            call(&core, "extensionSettings.list", r#"{"owner":"b"}"#),
            r#"{"b proxy":[1,2]}"#
        );
        assert_eq!(
            call(
                &core,
                "extensionSettings.list",
                r#"{"owner":"a","prefix":"pro"}"#
            ),
            r#"{"a proxy":{"mode":"direct"}}"#
        );
        call(&core, "extensionSettings.removeAll", r#"{"owner":"a"}"#);
        assert_eq!(
            call(&core, "extensionSettings.list", "{}"),
            r#"{"b proxy":[1,2]}"#
        );
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
