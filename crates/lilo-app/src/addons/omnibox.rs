//! The address bar's session with the extension whose keyword it starts with.
use super::{Host, Result, event, string};
use lilo_core::extensions;
use stitch_sdk::json::Value;

pub(super) struct Session {
    pub window: u64,
    name: String,
    profile: u64,
    extension: String,
    /// The input the extension was last asked about.
    request: i32,
}

impl Session {
    /// The event showing what `extension` suggests; none for an input the user typed past.
    pub fn suggestions(
        &self,
        profile: u64,
        extension: &str,
        args: &[Value<'_>],
        default: Option<&str>,
    ) -> Option<Vec<u8>> {
        let asked = args.first().and_then(Value::as_i64);
        if (self.profile, &*self.extension) != (profile, extension)
            || asked != Some(self.request.into())
        {
            return None;
        }
        let suggestions = args.get(1).cloned().map(Value::into_owned);
        Some(event(
            "omniboxSuggestions",
            vec![
                ("sessionId", string(&self.name)),
                ("extensionId", string(extension)),
                (
                    "suggestions",
                    suggestions.unwrap_or(Value::Array(Vec::new())),
                ),
                ("defaultSuggestion", string(default.unwrap_or_default())),
            ],
        ))
    }
}

/// The keyword an input starts with, and what follows it.
fn keyword(query: &str) -> Option<(&str, &str)> {
    let (keyword, rest) = query.trim_start().split_once(' ')?;
    (!keyword.is_empty()).then_some((keyword, rest))
}

impl Host {
    pub(super) fn omnibox(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let text = |key| payload.get(key).and_then(Value::as_str);
        let sessions = &self.app.addons.omnibox;
        let name = text("sessionId").unwrap_or_default();
        let current = |session: &Session| session.window == self.id && session.name == name;
        if action == "omniboxInputCancelled" {
            if let Some(ended) = sessions.borrow_mut().take_if(|session| current(session)) {
                extensions::send_event(
                    ended.profile,
                    &ended.extension,
                    "omnibox.onInputCancelled",
                    "[]",
                );
            }
            return Ok(());
        }
        let Some((keyword, rest)) = keyword(text("query").unwrap_or_default()) else {
            return Ok(());
        };
        let profile = self.session(self.private_space())?.raw();
        let owner = {
            let owner = self.profile();
            let catalog = owner.addons.borrow();
            let mut running = catalog.items.iter().filter(|item| {
                extensions::stitch_id(profile, &item.id).is_some_and(|id| !id.is_empty())
            });
            let owner = running.find(|item| {
                let manifest = item.manifest.as_ref();
                manifest.is_some_and(|m| m.keyword.eq_ignore_ascii_case(keyword))
            });
            owner.map(|item| item.id.clone())
        };
        let Some(owner) = owner else { return Ok(()) };
        let tell = |event: &str, args: Vec<Value<'static>>| {
            let args = Value::Array(args).to_string();
            extensions::send_event(profile, &owner, &format!("omnibox.{event}"), &args);
        };
        match action {
            "omniboxInputStarted" | "omniboxInputChanged" => {
                let mut sessions = sessions.borrow_mut();
                let known = sessions
                    .as_mut()
                    .filter(|session| session.extension == owner && current(session));
                let request = if let Some(session) = known {
                    session.request += 1;
                    session.request
                } else {
                    *sessions = Some(Session {
                        window: self.id,
                        name: name.to_owned(),
                        profile,
                        extension: owner.clone(),
                        request: 0,
                    });
                    tell("onInputStarted", Vec::new());
                    0
                };
                drop(sessions);
                if action == "omniboxInputChanged" {
                    tell("onInputChanged", vec![Value::Int(request), string(rest)]);
                }
            }
            "omniboxInputEntered" => {
                let disposition = text("disposition").unwrap_or("currentTab");
                let entered = text("text").unwrap_or(rest);
                tell("onInputEntered", vec![string(entered), string(disposition)]);
                sessions.borrow_mut().take_if(|session| current(session));
            }
            "omniboxDeleteSuggestion" => {
                tell(
                    "onDeleteSuggestion",
                    vec![string(text("text").unwrap_or_default())],
                );
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stitch_sdk::json;

    #[test]
    fn a_keyword_takes_a_space_after_it() {
        assert_eq!(keyword("docs"), None);
        assert_eq!(keyword(" docs tab api"), Some(("docs", "tab api")));
        assert_eq!(keyword("docs "), Some(("docs", "")));
    }

    #[test]
    fn omnibox_suggestions_answer_the_last_input_of_their_session() {
        let session = Session {
            window: 1,
            name: "s".into(),
            profile: 7,
            extension: "a".into(),
            request: 3,
        };
        let args = |request| {
            let args = format!(r#"[{request},[{{"content":"x","description":"X"}}]]"#);
            json::parse(&args).map(Value::into_owned).unwrap()
        };
        let suggest = |profile, extension, request| {
            let args = args(request);
            let args = args.as_array().unwrap();
            session.suggestions(profile, extension, args, Some("first"))
        };
        let event = String::from_utf8(suggest(7, "a", 3).unwrap()).unwrap();
        assert_eq!(
            event,
            r#"{"event":"omniboxSuggestions","sessionId":"s","extensionId":"a","suggestions":[{"content":"x","description":"X"}],"defaultSuggestion":"first"}"#
        );
        assert!(suggest(7, "a", 2).is_none(), "typed past");
        assert!(suggest(7, "b", 3).is_none(), "another extension");
        assert!(suggest(8, "a", 3).is_none(), "another session");
    }
}
