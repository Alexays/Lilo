//! What Shortcuts and a Focus ask, from the request on: the system, which carries it, is not started.
use super::{Browser, Result, Value, WindowApp, json, loaded};
use lilo_core::handler::tabs::format_id;
use stitch_sdk::window::{Intent, IntentValue, ScriptCall, ScriptValue, ScriptVerb};

fn text(value: &str) -> IntentValue {
    IntentValue::Text(value.into())
}

pub fn exercise(b: &Browser, app: &WindowApp, url: &str) -> Result<()> {
    let ask = |id: &str, given: Option<(&str, &str)>| {
        let arguments = given.map(|(name, value)| (name.to_owned(), text(value)));
        b.intent(&Intent {
            id: id.into(),
            arguments: arguments.into_iter().collect(),
        })
    };
    let offered = || match ask("space", None) {
        Ok(IntentValue::Choices(spaces)) => spaces,
        other => panic!("{other:?}"),
    };
    let named = |name: &str| {
        let mut spaces = offered().into_iter();
        let space = spaces.find(|(_, title)| title.ends_with(name));
        space.unwrap_or_else(|| panic!("no {name}")).0
    };
    let shown = || {
        let verb = ScriptVerb::Get("scriptSpaceName");
        match b.script(&ScriptCall { item: None, verb }) {
            Ok(ScriptValue::Text(name)) => name,
            other => panic!("{other:?}"),
        }
    };
    let first = b.active().unwrap();
    let home = shown();
    for name in ["Focused", "Opened"] {
        let space = format!(r#"{{"name":"{name}","icon":"🌱"}}"#);
        b.command("createSpace", &json::parse(&space)?)?;
    }
    let (focused, opened) = (named("🌱 Focused"), named("🌱 Opened"));

    ask("openSpace", Some(("space", &focused)))?;
    assert_eq!(shown(), "Focused");
    ask("focus", Some(("space", &opened)))?;
    assert_eq!(shown(), "Opened");
    ask("focus", None)?;
    assert_eq!(shown(), "Opened", "the end of a Focus changes nothing");
    assert!(ask("openSpace", Some(("space", "gone"))).is_err());

    let page = format!("{url}intent");
    ask("openURLInLilo", Some(("url", &page)))?;
    loaded(b, app, "/intent", "Loaded");
    assert_eq!(shown(), "Opened");
    assert_eq!(ask("getCurrentTab", None)?, text(&page));

    let before = offered();
    b.choose("newPrivateSpace");
    assert_eq!(offered(), before, "a private space is not offered");
    assert_eq!(ask("getCurrentTab", None)?, IntentValue::None);
    ask("openSpace", Some(("space", &opened)))?;
    assert_eq!(shown(), "Opened");

    // What the build makes known to the system is what is answered here.
    let data = json::parse(include_str!("../../intents.json"))?;
    let ids = |key| {
        let list = data.get(key).and_then(Value::as_array).unwrap();
        let ids = list.iter().map(|one| one.get("id").and_then(Value::as_str));
        ids.collect::<Option<Vec<_>>>().unwrap()
    };
    assert_eq!(ids("lists"), ["space"]);
    assert_eq!(
        ids("actions"),
        ["openURLInLilo", "openSpace", "getCurrentTab"]
    );
    assert!(data.get("focus").is_some());
    assert!(ask("unknown", None).is_err());

    let back = format!(r#"{{"id":"{}"}}"#, format_id(first));
    b.command("switchToRecentTab", &json::parse(&back)?)?;
    assert_eq!((b.active(), shown()), (Some(first), home));
    for space in [focused, opened] {
        b.command(
            "deleteSpace",
            &json::parse(&format!(r#"{{"id":"{space}"}}"#))?,
        )?;
    }
    Ok(())
}
