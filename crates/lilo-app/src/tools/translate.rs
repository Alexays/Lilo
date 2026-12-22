//! The page in the user's language: the system translates its texts on the device, a few at a time.
use crate::{Host, Result};
use stitch_sdk::{
    ViewHandle,
    json::{self, Value},
    window::{Translator, WindowApp},
};

/// Texts sent at once: the first of a long page show without waiting for the last.
const CHUNK: usize = 64;
/// Texts that tell the page's language.
const SAMPLE: usize = 200;

/// A page being translated, until it goes or gets its own text back.
struct Translation {
    view: ViewHandle,
    /// Which one of the page's translations it is.
    run: String,
    from: String,
    to: String,
}

fn strings(list: &Value<'_>) -> Vec<String> {
    let list = list.as_array().unwrap_or_default().iter();
    list.map(|text| text.as_str().unwrap_or_default().to_owned())
        .collect()
}

/// Whether two BCP 47 tags name one language, whatever their region or script.
fn same(a: &str, b: &str) -> bool {
    let primary = |tag: &str| tag.split('-').next().map(str::to_lowercase);
    primary(a) == primary(b)
}

impl Translation {
    /// Calls the page's part of this translation: null once it is over.
    fn call(&self, script: &str) -> String {
        let run = &self.run;
        format!("globalThis.liloTranslation?.run === {run} ? liloTranslation.{script} : null")
    }
}

impl Host {
    /// Translates the page, or gives it its own text back.
    pub(super) fn toggle_translation(&self) -> Result<()> {
        if let Some(view) = self.navigation_target() {
            view.evaluate(include_str!("translate.js"), move |answer| {
                let Ok(answer) = answer else { return };
                WindowApp::post(move || start(view, &answer).unwrap_or_else(Self::alert));
            })?;
        }
        Ok(())
    }
}

fn start(view: ViewHandle, answer: &str) -> Result<()> {
    let answer = json::parse(answer)?;
    let run = answer.get("run").and_then(Value::as_f64);
    let (Some(run), Some(texts)) = (run, answer.get("texts").map(strings)) else {
        return Ok(());
    };
    let sample = texts[..texts.len().min(SAMPLE)].join("\n");
    let page = Translation {
        view,
        run: run.to_string(),
        from: Translator::detect(&sample).unwrap_or_default(),
        to: Translator::preferred_language().unwrap_or_else(|| "en".into()),
    };
    if page.from.is_empty() || same(&page.from, &page.to) {
        view.evaluate(&page.call("stop()"), |_| {})?;
        return Ok(());
    }
    translate(page, texts, 0);
    Ok(())
}

/// Translates `texts` from `at` on, then waits for those the page adds.
/// A page gone meanwhile fails the call, and its translation ends with it.
fn translate(page: Translation, texts: Vec<String>, at: usize) {
    let Some(chunk) = texts.get(at..).and_then(|left| left.chunks(CHUNK).next()) else {
        let (view, script) = (page.view, page.call("next()"));
        let _ = view.evaluate(&script, move |added| {
            WindowApp::post(move || {
                let added = added.ok();
                let added = added.as_deref().and_then(|added| json::parse(added).ok());
                let added = added.as_ref().map(strings).unwrap_or_default();
                if !added.is_empty() {
                    translate(page, added, 0);
                }
            });
        });
        return;
    };
    let chunk = chunk.to_vec();
    let (from, to) = (page.from.clone(), page.to.clone());
    Translator::translate(&chunk, &from, &to, move |translated| {
        let Ok(translated) = translated else {
            // Without its language, or refused: a page half translated reads worse than its own text.
            let _ = page.view.evaluate(&page.call("stop()"), |_| {});
            return;
        };
        let mut put = format!("put({at},[").into_bytes();
        for (at, text) in translated.iter().enumerate() {
            if at > 0 {
                put.push(b',');
            }
            json::string(&mut put, text);
        }
        put.extend_from_slice(b"])");
        let script = page.call(&String::from_utf8_lossy(&put));
        let _ = page.view.evaluate(&script, move |written| {
            if written.as_deref() == Ok("true") {
                WindowApp::post(move || translate(page, texts, at + CHUNK));
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_language_is_the_same_in_every_region_and_script() {
        assert!(same("en", "en-GB") && same("zh-Hans", "zh-Hant-TW") && same("PT", "pt-BR"));
        assert!(!same("fr", "en-FR"));
    }
}
