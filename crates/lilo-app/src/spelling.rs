//! What the Edit menu checks and substitutes as the user types in pages. Stitch forgets it with the launch, so the
//! settings keep it.
use lilo_store::settings::Settings;
use stitch_sdk::window::{Substitutions, WindowApp};

/// Each choice, by its command in the menus and its setting.
fn choices() -> [(&'static str, bool); 6] {
    let on = WindowApp::substitutions();
    [
        ("checkSpellingWhileTyping", WindowApp::checks_spelling()),
        ("checkGrammar", WindowApp::checks_grammar()),
        ("correctSpelling", on.correction),
        ("smartQuotes", on.quotes),
        ("smartDashes", on.dashes),
        ("textReplacement", on.replacement),
    ]
}

fn apply(
    [
        (_, checks),
        (_, grammar),
        (_, correction),
        (_, quotes),
        (_, dashes),
        (_, replacement),
    ]: [(&str, bool); 6],
) {
    WindowApp::set_checks_spelling(checks);
    WindowApp::set_checks_grammar(grammar);
    WindowApp::set_substitutions(Substitutions {
        correction,
        quotes,
        dashes,
        replacement,
    });
}

/// Starts from what System Settings has, but for what the user chose in Lilo.
pub(super) fn start(settings: &Settings) {
    WindowApp::set_substitutions(WindowApp::system_substitutions());
    let mut choices = choices();
    for (name, on) in &mut choices {
        settings.get(name, |kept| {
            if let Some(kept) = kept {
                *on = kept == "true";
            }
        });
    }
    apply(choices);
}

/// Whether the choice of `command` is on; none for another command.
pub(super) fn on(command: &str) -> Option<bool> {
    let mut choices = choices().into_iter();
    choices.find(|(name, _)| *name == command).map(|(_, on)| on)
}

/// Turns the choice of `command` over; false for another command.
pub(super) fn toggle(settings: &Settings, command: &str) -> bool {
    let mut choices = choices();
    let Some((name, on)) = choices.iter_mut().find(|(name, _)| *name == command) else {
        return false;
    };
    *on = !*on;
    settings.set(name, Some(if *on { "true" } else { "false" }));
    apply(choices);
    true
}

#[test]
fn a_choice_is_kept_for_the_next_launch_and_the_others_follow_the_system() {
    let (dir, shortcuts) = crate::shortcuts::tests::open("spelling");
    let settings = &shortcuts.settings;
    start(settings);
    let system = WindowApp::system_substitutions();
    assert_eq!(WindowApp::substitutions(), system);
    assert_eq!(on("checkSpellingWhileTyping"), Some(true));
    for (name, before) in choices() {
        assert!(toggle(settings, name));
        assert_eq!(on(name), Some(!before), "{name}");
    }
    assert!(!toggle(settings, "newTab") && on("newTab").is_none());
    assert!(toggle(settings, "smartDashes"));

    // Another launch has Stitch's own state.
    WindowApp::set_checks_spelling(true);
    WindowApp::set_checks_grammar(false);
    WindowApp::set_substitutions(Substitutions::default());
    start(settings);
    assert!(!WindowApp::checks_spelling() && WindowApp::checks_grammar());
    let kept = Substitutions {
        correction: !system.correction,
        quotes: !system.quotes,
        dashes: system.dashes,
        replacement: !system.replacement,
    };
    assert_eq!(WindowApp::substitutions(), kept);
    drop(shortcuts);
    std::fs::remove_dir_all(dir).unwrap();
}
