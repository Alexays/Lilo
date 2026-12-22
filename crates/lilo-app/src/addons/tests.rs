use super::{Addon, Arc, Catalog, Listed, Path, PathBuf, Value, json, put, string};
use lilo_core::handler::{app::AppCore, tabs::format_id};

pub(super) const PROFILE: super::Id = 1;
const KNOWN: &str = "abcdefghijklmnopabcdefghijklmnop";

pub(super) fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lilo-addons-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub(super) fn extension(dir: &Path, name: &str, more: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::create_dir_all(&path).unwrap();
    let manifest = format!(r#"{{"manifest_version":3,"name":"{name}","version":"1.0"{more}}}"#);
    std::fs::write(path.join("manifest.json"), manifest).unwrap();
    path
}

pub(super) fn keep(home: &AppCore, key: &str, value: &str) {
    let mut payload = Value::Object(Vec::new());
    for (field, text) in [
        ("owner", &*format_id(PROFILE)),
        ("key", key),
        ("value", value),
    ] {
        put(&mut payload, field, Some(string(text)));
    }
    home.handle(format!(r#"{{"action":"state.set","payload":{payload}}}"#).as_bytes());
}

/// The loads it asks for, as the engine takes them.
fn wanted(catalog: &Catalog, private: bool) -> Value<'static> {
    let wanted = String::from_utf8(catalog.wanted(private, false)).unwrap();
    json::parse(&wanted).unwrap().into_owned()
}

#[test]
fn the_records_of_earlier_versions_are_read_as_they_are() {
    let dir = folder("records");
    let home = Arc::new(AppCore::open(&dir).unwrap());
    let store = home.profile_dir(PROFILE).join("Extensions");
    let path = extension(&store, KNOWN, "");
    // The folder was copied: the record still names the one it came from.
    let inside = path.strip_prefix(&dir).unwrap();
    let record = format!(
        r#"{{"name":"Notes","version":"1.0","path":"/elsewhere/{}","enabled":true,"installDate":7}}"#,
        inside.display()
    );
    keep(&home, &format!("extension {KNOWN}"), &record);
    let access = r#"{"hosts":["a.example"],"allowsPrivateAccess":true,"gapPermissions":["x"]}"#;
    keep(&home, &format!("access {KNOWN}"), access);
    let gone = r#"{"name":"Gone","version":"2","path":"/nowhere/gone","enabled":true}"#;
    keep(&home, "extension gone", gone);

    let mut catalog = Catalog::open(&home, PROFILE);
    for private in [false, true] {
        let loads = wanted(&catalog, private);
        let [load] = loads.as_array().unwrap() else {
            panic!("{loads}");
        };
        assert_eq!(load.get("id").unwrap().as_str(), Some(KNOWN));
        assert_eq!(load.get("path").unwrap().as_str(), path.to_str());
        assert_eq!(load.get("incognito"), Some(&Value::Bool(true)));
        let access = load.get("access").unwrap().to_string();
        assert_eq!(access, r#"{"mode":"sites","sites":["*://a.example/*"]}"#);
    }
    let rows = catalog.rows(None, 0, -1);
    let row = |id: &str| &rows.iter().find(|(known, _)| known == id).unwrap().1;
    assert_eq!(
        row("gone").get("runtimeStatus").unwrap().as_str(),
        Some("failed")
    );
    assert_eq!(row("gone").get("name").unwrap().as_str(), Some("Gone"));
    assert_eq!(row(KNOWN).get("isUnpacked"), Some(&Value::Bool(false)));

    catalog.edit(KNOWN, |addon| {
        put(
            &mut addon.access,
            "allowsPrivateAccess",
            Some(Value::Bool(false)),
        );
    });
    let again = Catalog::open(&home, PROFILE);
    let known = again.get(KNOWN).unwrap();
    assert!(
        known.access.get("gapPermissions").is_some(),
        "unknown fields stay"
    );
    assert!(wanted(&again, true).as_array().unwrap().is_empty());

    catalog.remove(KNOWN).unwrap();
    assert!(!path.exists(), "Lilo's copy goes with its extension");
    assert!(Catalog::open(&home, PROFILE).get(KNOWN).is_none());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_folder_keeps_its_id_and_stays_after_its_removal() {
    let dir = folder("unpacked");
    let home = Arc::new(AppCore::open(&dir).unwrap());
    let path = extension(&dir, "Mine", "");
    let mut catalog = Catalog::open(&home, PROFILE);
    assert_eq!(catalog.add(&path).unwrap(), "unpacked-1");
    assert_eq!(catalog.add(&path).unwrap(), "unpacked-1");
    let mut again = Catalog::open(&home, PROFILE);
    assert_eq!(again.items.len(), 1);
    assert!(again.items[0].enabled());
    again.remove("unpacked-1").unwrap();
    assert!(path.exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_window_hears_only_the_rows_that_changed() {
    let row = |version: &str| {
        let mut row = Value::Object(Vec::new());
        put(&mut row, "version", Some(string(version)));
        put(&mut row, "isEnabled", Some(Value::Bool(true)));
        put(
            &mut row,
            "iconDataURL",
            Some(string("data:image/png;base64,AA==")),
        );
        row
    };
    let rows = |b: &str| vec![("a".into(), row("1")), ("b".into(), row(b))];
    let listed = Listed::default();
    let update = |rows, private| {
        let event = listed.update(rows, private, Some(3), Value::Null, true)?;
        let event = json::parse(str::from_utf8(&event).unwrap()).unwrap();
        assert_eq!(
            event.get("event").unwrap().as_str(),
            Some("extensionsChanged")
        );
        Some(event.get("extensions").unwrap().clone().into_owned())
    };
    let first = update(rows("1"), None).unwrap();
    assert_eq!(first.as_array().unwrap().len(), 2);
    assert!(update(rows("1"), None).is_none());
    let next = update(rows("2"), None).unwrap();
    assert_eq!(next.to_string(), r#"[{"version":"2","isEnabled":true}]"#);
    let private = update(rows("2"), Some(9)).expect("the space decides which rows show");
    assert!(private.as_array().unwrap().is_empty());
    let removed = update(vec![("a".into(), row("1"))], Some(9)).unwrap();
    assert!(removed.as_array().unwrap().is_empty());
}

#[test]
fn a_tab_shows_its_own_button_over_the_one_of_every_tab() {
    let args = json::parse(r#"[{"text":"3","tabId":5}]"#).unwrap();
    let args = args.as_array().unwrap();
    let (tab, field, value) = super::calls::button("action.setBadgeText", args).unwrap();
    assert_eq!(
        (tab, field, value.clone()),
        (5, "badgeText", Some(string("3")))
    );
    let color = json::parse(r#"[{"color":[255,0,0,255]}]"#).unwrap();
    let color = super::calls::button("action.setBadgeBackgroundColor", color.as_array().unwrap());
    assert_eq!(
        color,
        Some((-1, "badgeColor", Some(string("rgba(255, 0, 0, 1)"))))
    );

    let mut addon = Addon::new("a".into(), Value::Object(Vec::new()), Value::Null);
    let shown = |tab, value: &str| super::Shown {
        profile: 7,
        tab,
        field: "badgeText",
        value: string(value),
    };
    addon.shown = vec![shown(5, "3"), shown(-1, "all")];
    let badge = |profile, tab| {
        let row = addon.row(true, profile, tab, Path::new("/store"));
        row.get("badgeText")
            .map(|text| text.as_str().unwrap().to_owned())
    };
    assert_eq!(badge(7, 5).as_deref(), Some("3"));
    assert_eq!(badge(7, 6).as_deref(), Some("all"));
    assert_eq!(badge(8, 5), None, "another session");
}
