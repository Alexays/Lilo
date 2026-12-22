//! What scripts (AppleScript) read and do in a window, by the keys of Lilo/Resources/Lilo.sdef.
use super::{Field, Host, Id, Result, history, links, page, parse_id};
use lilo_core::handler::{agents::shown, tabs::format_id};
use stitch_sdk::{
    Navigate,
    window::{ScriptCall, ScriptValue, ScriptVerb},
};

type Answer = std::result::Result<ScriptValue, String>;

const TABS: &str = "scriptTabs";

fn tab(id: Id) -> ScriptValue {
    ScriptValue::Item {
        list: TABS.into(),
        id: format_id(id),
    }
}

/// The answers of a window that hides its tabs or has none: on a private space, a Little one, DevTools.
pub(super) fn nothing(call: &ScriptCall<'_>) -> Answer {
    match call.verb {
        ScriptVerb::Get(TABS) => Ok(ScriptValue::Items(Vec::new())),
        ScriptVerb::Get("scriptActiveTab") => Ok(ScriptValue::None),
        ScriptVerb::Get("scriptActiveTabIndex") => Ok(ScriptValue::Number(0.)),
        ScriptVerb::Get("scriptSpaceName" | "scriptProfileName") => {
            Ok(ScriptValue::Text(String::new()))
        }
        _ => Err("This window has no tabs for scripts.".into()),
    }
}

/// The address a script gives a tab.
fn address(value: &ScriptValue) -> Result<&str> {
    match value {
        ScriptValue::Text(url) if links::opens(url) => Ok(url),
        _ => Err("Lilo only opens http, https and file URLs.".into()),
    }
}

impl Host {
    /// A private space and a locked folder show nothing of theirs.
    pub(super) fn script(&self, call: &ScriptCall<'_>) -> Answer {
        let public = !self.closed.get() && self.private_space().is_none();
        let Some(space) = self.space().filter(|_| public) else {
            return nothing(call);
        };
        let of = match call.item {
            None => None,
            Some(item) => {
                let open = |&id: &Id| {
                    self.core().with_tabs(|tabs| {
                        let node = tabs.node(id).filter(|node| node.space == space);
                        node.is_some_and(|node| node.open_tab() && !tabs.locked(id))
                    })
                };
                let known = parse_id(item).filter(open);
                Some(known.ok_or("This tab is no longer in the window.")?)
            }
        };
        let answer = match (&call.verb, of) {
            (ScriptVerb::Get(key), None) => return self.read_window(space, key),
            (ScriptVerb::Get(key), Some(id)) => return self.read_tab(id, key),
            (verb, None) => self.script_window(space, verb),
            (verb, Some(id)) => self.script_tab(id, verb),
        };
        let settled = self.app.settle();
        let answer = answer.and_then(|value| settled.map(|()| value));
        answer.map_err(|error| error.to_string())
    }

    fn script_tabs(&self, space: Id) -> Vec<Id> {
        self.core()
            .with_tabs(|tabs| super::tabs::open_tabs(tabs, space))
    }

    fn read_window(&self, space: Id, key: &str) -> Answer {
        let home = &self.app.profiles.home;
        Ok(match key {
            TABS => {
                let tabs = self.script_tabs(space).into_iter();
                ScriptValue::Items(tabs.map(format_id).collect())
            }
            "scriptActiveTab" => {
                let active = self.active();
                let active = active.filter(|id| self.script_tabs(space).contains(id));
                active.map_or(ScriptValue::None, tab)
            }
            "scriptActiveTabIndex" => {
                let active = self.active();
                let tabs = self.script_tabs(space);
                let at = tabs.iter().position(|&id| Some(id) == active);
                ScriptValue::Number(at.map_or(0., |at| at as f64 + 1.))
            }
            "scriptSpaceName" => {
                let index = home.index();
                let name = index.space(space).map(|space| space.props.name.to_string());
                drop(index);
                ScriptValue::Text(name.unwrap_or_default())
            }
            "scriptProfileName" => {
                let own = self.core().profile_id();
                let mut profiles = home.named_profiles().into_iter();
                let name = profiles.find(|&(id, _)| id == own).map(|(_, name)| name);
                ScriptValue::Text(name.unwrap_or_default())
            }
            _ => return Err(format!("A window has no {key}.")),
        })
    }

    fn read_tab(&self, id: Id, key: &str) -> Answer {
        let text = || self.core().with_tabs(|tabs| shown(tabs, id));
        Ok(match key {
            "uniqueID" => ScriptValue::Text(format_id(id)),
            "scriptURL" => ScriptValue::Text(text().unwrap_or_default().0),
            "scriptTitle" => ScriptValue::Text(text().unwrap_or_default().1),
            "scriptLoading" => {
                let state = page::view(id).and_then(|view| view.state().ok());
                ScriptValue::Bool(state.is_some_and(|state| state.loading()))
            }
            _ => return Err(format!("A tab has no {key}.")),
        })
    }

    fn script_window(&self, space: Id, verb: &ScriptVerb<'_>) -> Result<ScriptValue> {
        match verb {
            ScriptVerb::Set("scriptActiveTabIndex", ScriptValue::Number(index)) => {
                let tabs = self.script_tabs(space);
                let mut places = (1_u32..).zip(tabs);
                let place = places.find(|&(at, _)| (f64::from(at) - index).abs() < 0.5);
                let (_, id) = place.ok_or("No tab has this index.")?;
                self.select(id)?;
                Ok(ScriptValue::None)
            }
            ScriptVerb::Make(TABS, properties) => {
                let url = properties.iter().find(|(key, _)| key == "scriptURL");
                let url = url.map(|(_, url)| address(url)).transpose()?;
                self.new_tab(url.unwrap_or_default(), false)?;
                Ok(self.active().map_or(ScriptValue::None, tab))
            }
            _ => Err("A window cannot do this.".into()),
        }
    }

    fn script_tab(&self, id: Id, verb: &ScriptVerb<'_>) -> Result<ScriptValue> {
        let view = page::view(id);
        match (verb, view) {
            (ScriptVerb::Set("scriptURL", url), _) => {
                let url = address(url)?;
                let own = self.core().with_tabs(|tabs| {
                    let tab = tabs.node(id).and_then(lilo_store::tabs::Node::tab);
                    tab.is_some_and(|tab| tab.get(Field::Kind).is_some_and(|kind| kind != "web"))
                });
                if own {
                    return Err("This tab does not show a web page.".into());
                }
                self.navigate_tab(id, url)?;
            }
            (ScriptVerb::Run("close", _), _) => self.close_tabs([id])?,
            (ScriptVerb::Run("reload", _), Some(view)) => history::reload(view)?,
            (ScriptVerb::Run("go back", _), Some(view)) => view.navigate(Navigate::Go(-1))?,
            (ScriptVerb::Run("go forward", _), Some(view)) => view.navigate(Navigate::Go(1))?,
            // Asleep, or a page of Lilo's own.
            (ScriptVerb::Run("reload" | "go back" | "go forward", _), None) => {}
            _ => return Err("A tab cannot do this.".into()),
        }
        Ok(ScriptValue::None)
    }
}

#[test]
fn a_window_without_tabs_answers_every_key_of_the_dictionary() {
    let dictionary = include_str!("../../../Lilo/Resources/Lilo.sdef");
    let window = dictionary.split("</class-extension>").next().unwrap();
    let mut keys = 0;
    for key in window.split("<cocoa key=\"").skip(1) {
        let key = key.split('"').next().unwrap();
        let verb = ScriptVerb::Get(key);
        let answer = nothing(&ScriptCall { item: None, verb });
        assert!(answer.is_ok(), "{key}");
        keys += 1;
    }
    assert_eq!(keys, 5);
    let close = ScriptVerb::Run("close", Vec::new());
    let item = Some("00000000-0000-0000-0000-000000000001");
    assert!(nothing(&ScriptCall { item, verb: close }).is_err());
}

#[test]
fn a_script_opens_the_addresses_other_apps_do() {
    let text = |url: &str| ScriptValue::Text(url.into());
    for url in ["https://example.com/", "file:///tmp/a.html"] {
        assert_eq!(address(&text(url)).unwrap(), url);
    }
    for refused in [text("javascript:alert(1)"), ScriptValue::None] {
        assert!(address(&refused).is_err());
    }
}
