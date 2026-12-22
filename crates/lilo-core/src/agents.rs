//! What other programs do in Lilo when the user lets them: local agents drive it over MCP, and the user's own agents
//! hold conversations in it. Nothing here runs while both are off.
#[cfg(unix)]
pub mod bridge;
pub mod clients;
pub mod log;
pub mod page;
pub mod permissions;
#[cfg(test)]
pub(crate) mod scratch;
pub mod server;
pub mod sha256;
pub mod tools;
pub mod value;
use crate::object;
use value::Json;

/// A reason the user reads: a key of the native strings, with what fills its `%@`s.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Failure {
    pub key: &'static str,
    pub args: Vec<String>,
}

impl Failure {
    pub fn new(key: &'static str, args: &[&str]) -> Self {
        let args = args.iter().map(|arg| (*arg).to_owned()).collect();
        Self { key, args }
    }

    pub fn say(&self, say: impl Fn(&str) -> String) -> String {
        let said = say(self.key);
        let mut parts = said.split("%@");
        let mut out = parts.next().unwrap_or_default().to_owned();
        let mut args = self.args.iter();
        for part in parts {
            out.push_str(args.next().map_or("", String::as_str));
            out.push_str(part);
        }
        out
    }
}

/// A tool call that did not work, as its agent reads it: `code` names what the agent can do about it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolError {
    pub message: String,
    pub code: Option<&'static str>,
    /// What the user answered, when they were asked.
    pub consent: Option<&'static str>,
}

impl ToolError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            ..Self::default()
        }
    }

    pub fn coded(message: impl Into<String>, code: &'static str) -> Self {
        Self {
            code: Some(code),
            ..Self::new(message)
        }
    }
}

/// What a tool answers.
pub type Answer = Result<Vec<Content>, ToolError>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    Text(String),
    /// Base64, with its type.
    Image(String, &'static str),
}

impl Content {
    pub fn text(text: impl Into<String>) -> Answer {
        Ok(vec![Self::Text(text.into())])
    }

    fn json(self) -> Json {
        match self {
            Self::Text(text) => object! { "type" => "text", "text" => text },
            Self::Image(data, mime) => {
                object! { "type" => "image", "data" => data, "mimeType" => mime }
            }
        }
    }
}

/// Handshake names as people know them: "claude-code" is Claude Code, "gemini-cli-mcp-client" Gemini CLI.
pub fn display_name(client: &str) -> String {
    let name = client.to_lowercase();
    // The Claude app's agent mode names itself after the MCP server it connects to.
    if name.starts_with("local-agent-mode-") {
        return "Claude".to_owned();
    }
    match name.as_str() {
        "claude-code" => return "Claude Code".to_owned(),
        "claude-ai" => return "Claude".to_owned(),
        "codex" | "codex-mcp-client" => return "Codex".to_owned(),
        "cursor" | "cursor-vscode" => return "Cursor".to_owned(),
        _ => {}
    }
    // A name the agent styled itself ("Test Agent") stays as it is.
    if name != client || !name.contains(['-', '_', '.']) {
        return client.to_owned();
    }
    let mut out = String::new();
    for word in name.split(['-', '_', '.', ' ']) {
        if matches!(word, "" | "mcp" | "client") {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        match word {
            "ai" | "cli" | "ide" => out.push_str(&word.to_uppercase()),
            "vscode" => out.push_str("VS Code"),
            _ => {
                let mut letters = word.chars();
                out.extend(letters.next().into_iter().flat_map(char::to_uppercase));
                out.push_str(letters.as_str());
            }
        }
    }
    if out.is_empty() {
        client.to_owned()
    } else {
        out
    }
}

#[test]
fn handshake_names_read_as_people_know_the_agents() {
    for (name, read) in [
        ("local-agent-mode-lilo", "Claude"),
        ("claude-code", "Claude Code"),
        ("gemini-cli-mcp-client", "Gemini CLI"),
        ("my_agent", "My Agent"),
        ("Test Agent", "Test Agent"),
        ("goose", "goose"),
    ] {
        assert_eq!(display_name(name), read);
    }
}

#[test]
fn a_failure_fills_its_words_in_order() {
    let failure = Failure::new("%@ then %@", &["one", "two %@"]);
    assert_eq!(failure.say(str::to_owned), "one then two %@");
}
