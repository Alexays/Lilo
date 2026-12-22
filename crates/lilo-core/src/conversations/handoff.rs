//! What an agent that takes a conversation over is told about it: the thread's last turns as one text. It has no memory
//! of them, and the project's files already hold their work.
use super::thread::{content, parent_tool};
use crate::agents::value::{Json, string};
use std::fmt::Write as _;

const TURNS: usize = 8;
const CHARACTERS: usize = 8000;
const TOOLS: usize = 8;

#[derive(Default)]
struct Turn {
    user: String,
    /// Typed in Lilo: the agent's echo of it is not a second prompt.
    local: bool,
    tools: Vec<(String, String)>,
    reply: String,
}

impl Turn {
    const fn answered(&self) -> bool {
        !self.reply.is_empty() || !self.tools.is_empty()
    }

    fn write(&self) -> String {
        let mut out = format!("User: {}", clip(&self.user, 1200));
        if !self.tools.is_empty() {
            out.push_str("\nTool calls:");
            for (_, line) in self.tools.iter().take(TOOLS) {
                let _ = write!(out, "\n- {}", clip(line, 140));
            }
            if self.tools.len() > TOOLS {
                let _ = write!(out, "\n- and {} more", self.tools.len() - TOOLS);
            }
        }
        if !self.reply.is_empty() {
            let _ = write!(out, "\nAgent: {}", clip(&self.reply, 2000));
        }
        out
    }
}

fn clip(text: &str, limit: usize) -> String {
    let text = text.trim();
    match text.char_indices().nth(limit) {
        Some((at, _)) => format!("{}...", text[..at].trim_end()),
        None => text.to_owned(),
    }
}

/// The call's title, with `(failed)` once an update says so. An update keeps the title it does not repeat.
fn tool_line(entry: &Json, before: Option<&str>) -> String {
    const FAILED: &str = " (failed)";
    let title = string(entry, "title").filter(|title| !title.is_empty());
    let known = before.map(|before| before.trim_end_matches(FAILED));
    let title = title
        .or(known)
        .or_else(|| string(entry, "kind"))
        .unwrap_or("tool");
    let failed = match string(entry, "status") {
        Some(status) => status == "failed",
        None => before.is_some_and(|before| before.ends_with(FAILED)),
    };
    format!("{title}{}", if failed { FAILED } else { "" })
}

/// None when no turn got an answer yet.
pub fn summary(log: &[Json], from: Option<&str>) -> Option<String> {
    let mut turns: Vec<Turn> = Vec::new();
    let mut echoed = false;
    let own = log
        .iter()
        .filter(|entry| entry.get("childSession").is_none() && parent_tool(entry).is_none());
    for entry in own {
        let kind = string(entry, "sessionUpdate").unwrap_or_default();
        let continued = std::mem::replace(&mut echoed, kind == "user_message_chunk");
        match (kind, turns.last_mut()) {
            ("lilo_user", _) => turns.push(Turn {
                user: string(entry, "text").unwrap_or_default().to_owned(),
                local: true,
                ..Turn::default()
            }),
            ("user_message_chunk", last) => {
                let Some(text) = content(entry) else { continue };
                match last {
                    Some(last) if continued => last.user.push_str(text),
                    Some(last) if last.local && !last.answered() => {}
                    _ => turns.push(Turn {
                        user: text.to_owned(),
                        ..Turn::default()
                    }),
                }
            }
            ("agent_message_chunk", Some(last)) => {
                let Some(text) = content(entry) else { continue };
                if !last.reply.is_empty() {
                    last.reply.push_str("\n\n");
                }
                last.reply.push_str(text);
            }
            ("tool_call", Some(last)) => {
                let id = string(entry, "toolCallId").unwrap_or_default().to_owned();
                last.tools.push((id, tool_line(entry, None)));
            }
            ("tool_call_update", Some(last)) => {
                let id = string(entry, "toolCallId");
                let mut tools = last.tools.iter_mut();
                if let Some((_, line)) = tools.find(|(known, _)| Some(&**known) == id) {
                    *line = tool_line(entry, Some(line));
                }
            }
            _ => {}
        }
    }
    // A prompt no agent has touched is the one about to be sent.
    turns.pop_if(|last| last.local && !last.answered());
    turns.retain(|turn| !turn.user.is_empty() || turn.answered());
    let mut kept: Vec<String> = Vec::new();
    let mut used = 0;
    for turn in turns.iter().rev().take(TURNS) {
        let text = turn.write();
        let length = text.chars().count();
        if !kept.is_empty() && used + length > CHARACTERS {
            break;
        }
        used += length;
        kept.push(text);
    }
    if kept.is_empty() {
        return None;
    }
    kept.reverse();
    let from = from.map_or_else(String::new, |name| format!(" ({name})"));
    let left = match turns.len() - kept.len() {
        0 => String::new(),
        1 => "(1 earlier turn left out)\n\n".to_owned(),
        many => format!("({many} earlier turns left out)\n\n"),
    };
    Some(format!(
        "Lilo is handing this conversation over to you: until now it was with another agent{from}. Below is a summary of its latest turns, not the full history; the files in the working directory hold the current state of the work. Continue from here. The user's new message follows this summary.\n\n<previous-conversation>\n{left}{}\n</previous-conversation>",
        kept.join("\n\n")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object;

    fn said(kind: &str, text: &str) -> Json {
        object! { "sessionUpdate" => kind, "content" => object! { "type" => "text", "text" => text } }
    }

    #[test]
    fn the_new_agent_reads_the_answered_turns() {
        let call = |kind: &str, status: Option<&str>, title: Option<&str>| {
            object! { "sessionUpdate" => kind, "toolCallId" => "1", "status" => status, "title" => title }
        };
        let mut log = vec![
            object! { "sessionUpdate" => "lilo_user", "text" => "Fix the build" },
            said("user_message_chunk", "Fix the build"),
            call("tool_call", None, Some("make test")),
            call("tool_call_update", Some("failed"), None),
            said("agent_message_chunk", "Done"),
            object! { "sessionUpdate" => "lilo_user", "text" => "And the docs" },
        ];
        let told = summary(&log, Some("Codex")).unwrap();
        assert!(told.contains("with another agent (Codex)."), "{told}");
        let turn = "User: Fix the build\nTool calls:\n- make test (failed)\nAgent: Done\n</prev";
        assert!(told.contains(turn), "{told}");
        assert!(!told.contains("docs"));
        assert!(summary(&log[5..], None).is_none());
        for _ in 0..10 {
            log.push(said("agent_message_chunk", &"x".repeat(3000)));
            log.push(object! { "sessionUpdate" => "lilo_user", "text" => "More" });
        }
        let told = summary(&log, None).unwrap();
        assert!(told.contains("(8 earlier turns left out)") && told.chars().count() < 9000);
    }
}
