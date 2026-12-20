use lilo_core::handler::Core;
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
    let open = || Core::open(&dir, |_| {}).unwrap();
    let core = open();
    core.restore_window(1).unwrap();
    check(&set(&core, "tabPosition", "right"), "right", "page");
    assert!(set(&core, "tabPosition", "right").is_empty());
    assert!(set(&core, "tabPosition", "invalid").is_empty());
    check(&set(&core, "tabPosition", "top"), "top", "tabs");
    check(&set(&core, "tabPosition", "bottom"), "bottom", "page");
    // Selecting the current default pins it across later edge changes without repainting.
    assert!(set(&core, "addressPlacement", "page").is_empty());
    check(&set(&core, "tabPosition", "left"), "left", "page");
    check(&set(&core, "addressPlacement", "hidden"), "left", "hidden");
    assert!(set(&core, "addressPlacement", "invalid").is_empty());
    drop(core);
    lilo_store::drain();
    let core = open();
    check(core.restore_window(1).unwrap().as_bytes(), "left", "hidden");
    drop(core);
    lilo_store::drain();
    std::fs::remove_dir_all(dir).unwrap();
}
