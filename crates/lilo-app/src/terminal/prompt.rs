//! What a program that waits asks, read from its screen.
use super::super::addons::{list, object, string};
use stitch_sdk::json::Value;

const SHOWN: usize = 8;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Prompt {
    pub lines: Vec<String>,
    pub question: String,
    /// The keys and labels of a menu numbered from 1.
    pub choices: Vec<(String, String)>,
}

/// The number and label of a menu's line, the cursor's sign allowed before them.
fn choice(line: &str) -> Option<(usize, &str)> {
    let item = line.trim_start_matches(['\u{203a}', '\u{276f}', '>', '\u{25b6}', ' ']);
    let number = item.chars().next()?.to_digit(10)?;
    let label = item[1..].strip_prefix(['.', ')'])?.trim();
    (!label.is_empty()).then_some((number as usize, label))
}

impl Prompt {
    pub fn read(screen: &[String]) -> Self {
        // Boxes and rules carry no words.
        let frame = |c: char| c.is_whitespace() || c == '|' || matches!(c, '\u{2500}'..='\u{257f}');
        let lines = screen.iter().map(|line| line.trim_matches(frame));
        let lines: Vec<&str> = lines.filter(|line| !line.is_empty()).collect();
        let mut choices = Vec::new();
        let (mut first, mut last) = (0, 0);
        for (at, line) in lines.iter().enumerate() {
            let Some((number, label)) = choice(line) else {
                continue;
            };
            if number == 1 {
                choices.clear();
                first = at;
            }
            if number == choices.len() + 1 {
                choices.push((number.to_string(), label.to_owned()));
                last = at;
            }
        }
        let shown = lines[lines.len().saturating_sub(SHOWN)..].iter();
        let mut prompt = Self {
            lines: shown.map(|&line| line.to_owned()).collect(),
            ..Self::default()
        };
        // A numbered list higher up is prose: a menu has a hint or two under it at most.
        if choices.len() >= 2 && lines.len() - 1 - last <= 3 {
            let before = &lines[..first];
            let question = before.iter().rfind(|line| line.ends_with('?'));
            let question = question
                .or_else(|| before.last())
                .copied()
                .unwrap_or_default();
            question.clone_into(&mut prompt.question);
            prompt.choices = choices;
        }
        prompt
    }

    /// As the `tabPreviewReady` event tells it.
    pub fn fields(self) -> Vec<(&'static str, Value<'static>)> {
        let choices = self.choices.iter();
        let choices = choices
            .map(|(key, label)| object(vec![("key", string(key)), ("label", string(label))]));
        vec![
            ("lines", list(&self.lines)),
            ("question", string(&self.question)),
            ("choices", Value::Array(choices.collect())),
        ]
    }
}

#[test]
fn a_menu_at_the_bottom_is_what_is_asked() {
    let screen = |text: &str| text.lines().map(str::to_owned).collect::<Vec<_>>();
    let asked = Prompt::read(&screen(
        "Steps:\n1. Read\n2. Write\n\u{256d}\u{2500}\u{2500}\u{256e}\n\u{2502} Run this command?  \u{2502}\n\u{2502} make test \u{2502}\n\u{2502} \u{276f} 1. Yes \u{2502}\n\u{2502}   2. No \u{2502}\n\u{2570}\u{2500}\u{2500}\u{256f}\nEsc to cancel\n\n",
    ));
    assert_eq!(asked.question, "Run this command?");
    let choices = [("1", "Yes"), ("2", "No")];
    assert_eq!(
        asked.choices,
        choices.map(|(key, label)| (key.into(), label.into()))
    );
    assert_eq!(
        asked.lines.last().map(String::as_str),
        Some("Esc to cancel")
    );
    let prose = Prompt::read(&screen("1. a\n2. b\nx\nx\nx\nx"));
    assert!(prose.choices.is_empty() && prose.lines.len() == 6);
    assert_eq!(Prompt::read(&[]), Prompt::default());
}
