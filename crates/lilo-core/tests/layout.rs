#[path = "layout/transitions.rs"]
mod transitions;
use lilo_core::handler::{Core, Opening};
use stitch_sdk::json;

fn set(core: &Core, key: &str, value: &str) -> Vec<u8> {
    let request =
        format!(r#"{{"action":"setSetting","payload":{{"key":"{key}","value":"{value}"}}}}"#);
    core.dispatch(Some(1), json::parse(request.as_bytes()))
}

fn check(bytes: &[u8], position: &str, address: &str) {
    let state = json::parse(bytes).expect("missing layout reply");
    let field = |key| state.get(key).and_then(json::Value::as_str);
    match field("event") {
        Some("initialState") => {
            assert_eq!(field("tabPosition"), Some(position));
            assert_eq!(field("addressPlacement"), Some(address));
        }
        Some("tabLayoutChanged") => {
            assert_eq!(field("position"), Some(position));
            assert_eq!(field("address"), Some(address));
        }
        other => panic!("unexpected event {other:?}"),
    }
}

#[test]
fn moving_tabs_updates_the_chrome_once_and_restores_the_explicit_address() {
    let dir = std::env::temp_dir().join(format!("lilo-layout-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    transitions::exercise(&dir);
    std::fs::remove_dir_all(dir).unwrap();
}
