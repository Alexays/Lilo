//! What the search engine suggests for the text of the command bar, fetched one query at a time.
use crate::{Host, Result, pages::escaped};
use lilo_core::{chrome, outside::outside};
use std::{
    cell::{Cell, RefCell},
    time::{Duration, Instant},
};
use stitch_sdk::json::{self, Value};

struct Engine {
    name: &'static str,
    /// Where its results open.
    origin: &'static str,
    /// Its suggestions, up to the query and after it.
    address: [&'static str; 2],
}

const ENGINES: [Engine; 4] = [
    Engine {
        name: "google",
        origin: "https://www.google.com",
        address: [
            "https://suggestqueries.google.com/complete/search?q=",
            "&client=firefox",
        ],
    },
    Engine {
        name: "bing",
        origin: "https://www.bing.com",
        address: ["https://api.bing.com/osjson.aspx?query=", ""],
    },
    Engine {
        name: "brave",
        origin: "https://search.brave.com",
        address: ["https://search.brave.com/api/suggest?q=", ""],
    },
    Engine {
        name: "duckduckgo",
        origin: "https://duckduckgo.com",
        address: ["https://duckduckgo.com/ac/?q=", "&type=list"],
    },
];

/// About how long an idle connection lasts.
const WARM: Duration = Duration::from_secs(30);
const LARGEST: usize = 256 * 1024;

#[derive(Default)]
pub(super) struct Suggestions {
    busy: Cell<bool>,
    /// The last query typed during a fetch: cancelling at each key would show nothing until the typing stops.
    queued: RefCell<Option<(String, String)>>,
    warmed: Cell<Option<(&'static str, Instant)>>,
}

/// `[query, [text, ...]]`, or `[{"phrase": text}, ...]`.
fn parse(body: &[u8]) -> Vec<String> {
    let Ok(answer) = json::parse(body) else {
        return Vec::new();
    };
    let rows = answer.as_array().unwrap_or_default();
    let texts = rows.get(1).and_then(Value::as_array).unwrap_or(rows);
    let text = |row: &Value<'_>| {
        let text = row.as_str().or_else(|| row.get("phrase")?.as_str());
        text.map(str::to_owned)
    };
    texts.iter().filter_map(text).collect()
}

fn answer(query: &str, found: &[String]) -> Vec<u8> {
    let mut out = br#"{"event":"searchSuggestions","query":"#.to_vec();
    json::string(&mut out, query);
    out.extend_from_slice(br#","suggestions":["#);
    for (at, text) in found.iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        json::string(&mut out, text);
    }
    out.extend_from_slice(b"]}");
    out
}

impl Host {
    pub(super) fn suggest(&self, query: &str, engine: &str) -> Result<()> {
        let state = &self.tools.suggestions;
        if let Some(engine) = ENGINES.iter().find(|known| known.name == engine) {
            // Typing here most often ends on the engine's results.
            let warmed = state.warmed.get();
            if warmed.is_none_or(|(name, at)| name != engine.name || at.elapsed() >= WARM) {
                state.warmed.set(Some((engine.name, Instant::now())));
                self.session(self.private_space())?
                    .preconnect(&outside().address(engine.origin))?;
            }
        }
        state
            .queued
            .replace(Some((query.to_owned(), engine.to_owned())));
        if state.busy.get() {
            return Ok(());
        }
        self.next_suggestions()
    }

    fn next_suggestions(&self) -> Result<()> {
        let state = &self.tools.suggestions;
        state.busy.set(false);
        let Some((query, engine)) = state.queued.take() else {
            return Ok(());
        };
        let on = |value: Option<&str>| value != Some("false");
        let text = query.trim();
        let engine = ENGINES.iter().find(|known| known.name == engine);
        let engine = engine.filter(|_| !text.is_empty());
        let engine = engine.filter(|_| self.core().settings.get("searchSuggestions", on));
        let Some(Engine {
            address: [head, tail],
            ..
        }) = engine
        else {
            chrome::send(self.id, &answer(&query, &[]));
            return Ok(());
        };
        let address = format!("{head}{}{tail}", escaped(text, b'-'));
        let window = self.id;
        self.session(self.private_space())?.fetch(
            &outside().address(&address),
            LARGEST,
            move |found| {
                super::back(window, move |window| {
                    let found = found.map(|found| parse(&found.body)).unwrap_or_default();
                    chrome::send(window.id, &answer(&query, &found));
                    window.next_suggestions()
                });
            },
        )?;
        state.busy.set(true);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_engine_s_answer_is_read() {
        let found = ["red panda", "red \"fox\""];
        for body in [
            r#"["red",["red panda","red \"fox\""],[],{"k":1}]"#,
            r#"[{"phrase":"red panda"},{"phrase":"red \"fox\""}]"#,
        ] {
            assert_eq!(parse(body.as_bytes()), found, "{body}");
        }
        for body in ["", "<html>", "{}", "[]", r#"["red",[]]"#] {
            assert!(parse(body.as_bytes()).is_empty(), "{body}");
        }
        let event = answer("red", &found.map(str::to_owned));
        assert_eq!(
            std::str::from_utf8(&event).unwrap(),
            r#"{"event":"searchSuggestions","query":"red","suggestions":["red panda","red \"fox\""]}"#
        );
    }
}
