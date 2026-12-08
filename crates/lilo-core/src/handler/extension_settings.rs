//! The settings a profile's extensions control, kept as `"<extensionId> <key>"` to the value's JSON. An extension id
//! holds no space.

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
    let extension = text(payload, "extensionId").unwrap_or_default();
    match action {
        // `{"<extensionId> <key>":<value>}`.
        "extensionSettings.list" => {
            out.push(b'{');
            settings.each(|key, value| {
                if out.len() > 1 {
                    out.push(b',');
                }
                json::string(out, key);
                out.push(b':');
                out.extend_from_slice(value.as_bytes());
            });
            out.push(b'}');
        }
        // `{"extensionId","key","value"}`, the value as JSON; none removes the setting.
        "extensionSettings.set" => {
            let value = text(payload, "value");
            if extension.is_empty() || extension.contains(' ') {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "no extension"));
            }
            if value.is_some_and(|value| json::parse(value).is_err()) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "a value not JSON",
                ));
            }
            let key = format!("{extension} {}", text(payload, "key").unwrap_or_default());
            settings.set(&key, value);
        }
        "extensionSettings.removeAll" => {
            let prefix = format!("{extension} ");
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
        // The app's, from an older store: `[{"extensionId","key","value"}]`.
        "extensionSettings.import" => {
            let entries: Vec<(String, &str)> = payload
                .get("settings")
                .and_then(Value::as_array)
                .unwrap_or_default()
                .iter()
                .filter_map(|entry| {
                    let extension = text(entry, "extensionId").filter(|id| !id.contains(' '))?;
                    let value = text(entry, "value").filter(|value| json::parse(value).is_ok())?;
                    Some((format!("{extension} {}", text(entry, "key")?), value))
                })
                .collect();
            settings.import(entries.iter().map(|(key, value)| (key.as_str(), *value)))?;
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
    fn values_survive_a_reopen_and_go_with_their_extension() {
        let dir =
            std::env::temp_dir().join(format!("lilo-extension-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let core = Core::open(&dir, |_| {}).unwrap();
        let set = |payload| call(&core, "extensionSettings.set", payload);
        set(r#"{"extensionId":"a","key":"proxy","value":"{\"mode\":\"direct\"}"}"#);
        set(r#"{"extensionId":"a","key":"instanceID","value":"\"id\""}"#);
        set(r#"{"extensionId":"b","key":"proxy","value":"[1,2]"}"#);
        set(r#"{"extensionId":"b","key":"gone","value":"1"}"#);
        set(r#"{"extensionId":"b","key":"gone"}"#);
        assert!(set(r#"{"extensionId":"b","key":"bad","value":"{"}"#).starts_with(r#"{"error""#));
        drop(core);

        let core = Core::open(&dir, |_| {}).unwrap();
        assert_eq!(
            call(&core, "extensionSettings.list", "{}"),
            r#"{"a instanceID":"id","a proxy":{"mode":"direct"},"b proxy":[1,2]}"#
        );
        call(
            &core,
            "extensionSettings.removeAll",
            r#"{"extensionId":"a"}"#,
        );
        let older = r#"{"settings":[{"extensionId":"c","key":"k","value":"1"}]}"#;
        call(&core, "extensionSettings.import", older);
        assert_eq!(
            call(&core, "extensionSettings.list", "{}"),
            r#"{"b proxy":[1,2]}"#,
            "an import fills only a store never written"
        );
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
