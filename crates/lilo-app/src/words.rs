//! Text the system draws, in the user's language: the catalogs' `native` part, keyed by the English.
use std::{cell::RefCell, collections::HashMap};
use stitch_sdk::{json, window::WindowApp};

macro_rules! catalogs {
    ($($name:literal)*) => {
        &[$(($name, include_str!(concat!("../../../lilo-ui/src/lib/i18n/locales/", $name, ".json")))),*]
    };
}
const CATALOGS: &[(&str, &str)] = catalogs!["en" "de" "es" "fr" "it" "ja" "ko" "nl" "pl" "pt-BR" "ru" "tr" "uk" "zh-Hans" "zh-Hant"];

thread_local! {
    /// The language spoken and its words. A text that counts has one entry per plural form, `text#form`.
    static WORDS: RefCell<(&'static str, HashMap<String, String>)> = RefCell::default();
}

/// The language to speak: `chosen` in the settings, else the first of the system's there is a catalog for.
fn resolve(chosen: Option<&str>, system: &[String]) -> &'static str {
    let named = |name: &str| {
        let mut known = CATALOGS.iter().map(|(known, _)| *known);
        known.find(|known| *known == name)
    };
    let spoken = |tag: &String| {
        let tag = tag.to_lowercase();
        let mut parts = tag.split('-');
        let primary = parts.next().unwrap_or_default();
        let rest: Vec<_> = parts.collect();
        match primary {
            "zh" => {
                let region = rest.iter().any(|part| ["tw", "hk", "mo"].contains(part));
                let traditional = rest.contains(&"hant") || region && !rest.contains(&"hans");
                named(if traditional { "zh-Hant" } else { "zh-Hans" })
            }
            "pt" => named("pt-BR"),
            _ => named(primary),
        }
    };
    let chosen = chosen.and_then(named);
    chosen
        .or_else(|| system.iter().find_map(spoken))
        .unwrap_or("en")
}

/// Speaks the language `chosen` in the settings, or the system's.
pub(super) fn speak(chosen: Option<&str>) {
    let name = resolve(chosen, &WindowApp::languages());
    let catalog = CATALOGS.iter().find(|(known, _)| *known == name);
    let catalog = catalog.and_then(|(_, text)| json::parse(text).ok());
    let mut words = HashMap::new();
    if let Some(json::Value::Object(native)) = catalog.as_ref().and_then(|c| c.get("native")) {
        for (key, value) in native {
            if let Some(value) = value.as_str() {
                words.insert(key.to_string(), value.to_owned());
            } else if let json::Value::Object(forms) = value {
                for (form, text) in forms {
                    let text = text.as_str().unwrap_or_default().to_owned();
                    words.insert(format!("{key}#{form}"), text);
                }
            }
        }
    }
    WORDS.set((name, words));
}

pub(super) fn say(english: &str) -> String {
    WORDS.with_borrow(|(_, words)| {
        words
            .get(english)
            .map_or_else(|| english.to_owned(), Clone::clone)
    })
}

/// The texts `keys` and the language, as an object for a page: those that count give their plural forms.
pub(super) fn catalog(keys: &[&str]) -> String {
    WORDS.with_borrow(|(language, words)| {
        let mut out = br#"{"language":"#.to_vec();
        json::string(&mut out, if language.is_empty() { "en" } else { language });
        for key in keys {
            out.push(b',');
            json::string(&mut out, key);
            out.push(b':');
            if let Some(text) = words.get(*key) {
                json::string(&mut out, text);
                continue;
            }
            out.push(b'{');
            for form in ["one", "few", "many", "other"] {
                if let Some(text) = words.get(&format!("{key}#{form}")) {
                    if out.last() != Some(&b'{') {
                        out.push(b',');
                    }
                    json::string(&mut out, form);
                    out.push(b':');
                    json::string(&mut out, text);
                }
            }
            out.push(b'}');
        }
        out.push(b'}');
        String::from_utf8(out).unwrap_or_default()
    })
}

/// The plural form of `n`, as CLDR names it.
fn plural(language: &str, n: usize) -> &'static str {
    let few = (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100));
    match language {
        "ja" | "ko" | "zh-Hans" | "zh-Hant" => "other",
        "fr" | "pt-BR" if n < 2 => "one",
        "ru" | "uk" if n % 10 == 1 && n % 100 != 11 => "one",
        "ru" | "uk" | "pl" if few => "few",
        "ru" | "uk" => "many",
        _ if n == 1 => "one",
        "pl" => "many",
        _ => "other",
    }
}

/// A text with `%d` for `n`, in its plural form.
pub(super) fn say_count(english: &str, n: usize) -> String {
    let text = WORDS.with_borrow(|(language, words)| {
        let form = |form| words.get(&format!("{english}#{form}")).cloned();
        form(plural(language, n)).or_else(|| form("other"))
    });
    text.as_deref()
        .unwrap_or(english)
        .replace("%d", &n.to_string())
}

#[test]
fn a_count_takes_its_plural_form() {
    let count = |n| say_count("Pin %d Tabs", n);
    speak(Some("en"));
    assert_eq!(
        (count(1), count(2)),
        ("Pin 1 Tab".into(), "Pin 2 Tabs".into())
    );
    speak(Some("ru"));
    let ends = |n: usize, end: &str| assert!(count(n).ends_with(end), "{}", count(n));
    ends(21, "у");
    ends(3, "и");
    ends(12, "к");
    speak(Some("ja"));
    assert!(count(1).contains('1'));
}

#[test]
fn the_language_follows_the_setting_then_the_system() {
    let system = |tags: &[&str]| tags.iter().map(|&tag| tag.to_owned()).collect::<Vec<_>>();
    assert_eq!(resolve(Some("fr"), &system(&["de-DE"])), "fr");
    assert_eq!(resolve(Some("system"), &system(&["sv-SE", "de-DE"])), "de");
    for (tag, name) in [
        ("en-GB", "en"),
        ("pt-PT", "pt-BR"),
        ("zh-CN", "zh-Hans"),
        ("zh-TW", "zh-Hant"),
        ("zh-Hant-CN", "zh-Hant"),
        ("zh-Hans-HK", "zh-Hans"),
        ("sv", "en"),
    ] {
        assert_eq!(resolve(None, &system(&[tag])), name, "{tag}");
    }
    for (name, text) in CATALOGS {
        assert!(json::parse(text).unwrap().get("native").is_some(), "{name}");
    }
}

/// The texts written in the sources, those of the menus included; one put together or chosen elsewhere is not seen.
#[test]
fn every_text_has_its_words_in_every_catalog() {
    fn texts(dir: &std::path::Path, out: &mut std::collections::BTreeSet<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                texts(&path, out);
                continue;
            }
            if path.extension().is_none_or(|kind| kind != "rs") || path.ends_with("tests.rs") {
                continue;
            }
            let source = std::fs::read_to_string(path).unwrap();
            let source = source.split("\n#[test]").next().unwrap();
            // A call or an entry, and how many texts come before the one shown.
            for (before, at) in [
                ("say(", 0),
                ("say_count(", 0),
                (".add(", 0),
                ("Failure::new(", 0),
                ("Item(", 1),
                ("Keys(", 1),
                ("Digits(", 1),
                ("Menu(", 0),
                ("Filled(", 0),
            ] {
                for call in source.split(before).skip(1) {
                    if let Some(call) = call.trim_start().strip_prefix('"') {
                        let text = call.replace("\\\"", "\u{1}");
                        let text = text.split('"').nth(at * 2).unwrap();
                        let text = text.replace('\u{1}', "\"").replace("\\n", "\n");
                        let text = text.replace("\\u{2019}", "\u{2019}");
                        out.insert(text.replace("\\u{2026}", "\u{2026}"));
                    }
                }
            }
        }
    }
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut written = std::collections::BTreeSet::new();
    for name in ["src", "../lilo-core/src"] {
        texts(&crates.join(name), &mut written);
    }
    for known in ["Quit Lilo?", "New Tab", "%@ and %d more", "History"] {
        assert!(written.contains(known), "{known} is not found");
    }
    assert_eq!(CATALOGS.len(), 15);
    for (name, text) in CATALOGS {
        let catalog = json::parse(text).unwrap();
        let native = catalog.get("native").unwrap();
        // "%@" alone holds what a program said.
        let missing: Vec<_> = written
            .iter()
            .filter(|text| *text != "%@" && native.get(text).is_none())
            .collect();
        assert!(missing.is_empty(), "{name}: {missing:?}");
    }
}
