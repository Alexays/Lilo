//! What a conversation shows: the agent's `session/update`s and Lilo's own entries (`lilo_*`), which the interface
//! replays. Each is saved whole in a file of its own.
use crate::{
    agents::value::{self, Json, string},
    object,
};
use stitch_sdk::json::Value;

/// The latest of these takes the place of the one before.
const USAGE: &str = "usage_update";
const COMMANDS: &str = "available_commands_update";

#[derive(Debug, Default)]
pub struct Thread {
    pub entries: Vec<Json>,
    /// The project's files when each prompt was sent, as git trees.
    pub checkpoints: Vec<Option<String>>,
    usage: Option<usize>,
    commands: Option<usize>,
}

pub fn kind(entry: &Json) -> &str {
    string(entry, "sessionUpdate").unwrap_or_default()
}

/// The text an entry carries, when that is what it does.
pub fn content(entry: &Json) -> Option<&str> {
    let content = entry.get("content")?;
    string(content, "text").filter(|_| string(content, "type") == Some("text"))
}

/// The call that started the sub-agent an entry comes from, which the interface draws apart.
pub fn parent_tool(entry: &Json) -> Option<&str> {
    string(entry.get("_meta")?.get("claudeCode")?, "parentToolUseId")
}

pub fn changes_files(entry: &Json) -> bool {
    matches!(string(entry, "kind"), Some("edit" | "delete" | "move"))
}

/// The plan's limits, which the interface shows from the last usage that has them.
fn limits(usage: &Json) -> Option<&Json> {
    let limit = usage.get("_meta")?.get("_claude/rateLimit")?;
    limit.get("unifiedWindows")
}

impl Thread {
    /// Adds an entry, the chunks of one text joined as the interface joins them.
    pub fn push(&mut self, entry: Json) {
        let kind = kind(&entry);
        let place = match kind {
            USAGE => &mut self.usage,
            COMMANDS => &mut self.commands,
            _ => {
                if matches!(kind, "agent_message_chunk" | "agent_thought_chunk")
                    && let Some(last) = self.entries.last_mut()
                    && let Some(more) = content(&entry)
                    && continues(last, &entry)
                {
                    let Json::Object(fields) = last else { return };
                    let content = fields.iter_mut().find(|(key, _)| key == "content");
                    if let Some((_, Json::Object(content))) = content
                        && let Some((_, Value::String(text))) =
                            content.iter_mut().find(|(key, _)| key == "text")
                    {
                        text.to_mut().push_str(more);
                    }
                    return;
                }
                self.entries.push(entry);
                return;
            }
        };
        match *place {
            Some(at)
                if kind == COMMANDS
                    || limits(&entry).is_some()
                    || limits(&self.entries[at]).is_none() =>
            {
                self.entries[at] = entry;
            }
            _ => {
                *place = Some(self.entries.len());
                self.entries.push(entry);
            }
        }
    }

    /// The agent changed: its commands follow in the thread, so that a replay ends with them.
    pub const fn forget_commands(&mut self) {
        self.commands = None;
    }

    pub fn write(&self) -> Vec<u8> {
        let mut out = Vec::from(*br#"{"checkpoints":"#);
        let trees = self.checkpoints.iter();
        let trees: Vec<_> = trees.map(|tree| tree.as_deref().unwrap_or("")).collect();
        value::write(&mut out, &value::ToJson::json(trees));
        out.extend_from_slice(br#","log":["#);
        for (at, entry) in self.entries.iter().enumerate() {
            if at > 0 {
                out.push(b',');
            }
            value::write(&mut out, entry);
        }
        out.extend_from_slice(b"]}");
        out
    }

    /// The thread a past run saved, as it reads now that its agent is gone.
    pub fn read(text: &[u8]) -> Option<Self> {
        let saved = value::read(text)?;
        let trees = saved.get("checkpoints").and_then(Value::as_array);
        let tree = |tree: &Json| {
            tree.as_str()
                .filter(|tree| !tree.is_empty())
                .map(str::to_owned)
        };
        let mut thread = Self {
            entries: saved.get("log")?.as_array()?.to_vec(),
            checkpoints: trees.unwrap_or_default().iter().map(tree).collect(),
            ..Self::default()
        };
        let last = |wanted: &str| {
            thread
                .entries
                .iter()
                .rposition(|entry| kind(entry) == wanted)
        };
        let (prompt, end) = (last("lilo_user"), last("lilo_turn_end"));
        thread.usage = last(USAGE);
        thread.commands = last(COMMANDS).filter(|at| Some(*at) > last("lilo_agent"));
        let own =
            |entry: &&Json| kind(entry) == "state_update" && entry.get("childSession").is_none();
        let working = thread.entries.iter().rfind(own).is_some_and(|state| {
            let background = state.get("background").and_then(Value::as_array);
            background.is_some_and(|work| !work.is_empty())
        });
        // A prompt the last run left in the middle was stopped, not left without an answer.
        if prompt.is_some() && end < prompt {
            thread
                .push(object! { "sessionUpdate" => "lilo_turn_end", "stopReason" => "cancelled" });
        }
        if working {
            thread.push(resting());
        }
        Some(thread)
    }
}

/// Nothing runs in the background any more.
pub fn resting() -> Json {
    object! { "sessionUpdate" => "state_update", "state" => "idle", "background" => Vec::<Json>::new() }
}

fn continues(last: &Json, entry: &Json) -> bool {
    content(last).is_some()
        && kind(last) == kind(entry)
        && string(last, "messageId") == string(entry, "messageId")
        && string(last, "childSession") == string(entry, "childSession")
        && parent_tool(last) == parent_tool(entry)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(id: &str, text: &str) -> Json {
        object! { "sessionUpdate" => "agent_message_chunk", "messageId" => id,
        "content" => object! { "type" => "text", "text" => text } }
    }

    #[test]
    fn chunks_join_and_the_latest_usage_stays() {
        let mut thread = Thread::default();
        thread.push(chunk("a", "Hel"));
        thread.push(chunk("a", "lo"));
        thread.push(chunk("b", "Bye"));
        let usage = |used: i64| object! { "sessionUpdate" => USAGE, "used" => used };
        let mut limited = usage(1);
        let windows = object! { "unifiedWindows" => vec!["five hours"] };
        value::set(
            &mut limited,
            "_meta",
            object! { "_claude/rateLimit" => windows },
        );
        thread.push(limited);
        thread.push(usage(2));
        thread.push(usage(3));
        let texts: Vec<_> = thread.entries.iter().filter_map(content).collect();
        assert_eq!(texts, ["Hello", "Bye"]);
        let used: Vec<_> = thread
            .entries
            .iter()
            .filter_map(|e| e.get("used")?.as_i64())
            .collect();
        assert_eq!(used, [1, 3]);
    }

    #[test]
    fn a_thread_saved_in_the_middle_of_a_turn_reads_as_stopped() {
        let saved = br#"{"log":[{"sessionUpdate":"lilo_user","text":"Go"},{"sessionUpdate":"state_update","state":"running","background":[{"id":"1"}]}],"checkpoints":["","abc"]}"#;
        let thread = Thread::read(saved).unwrap();
        let kinds: Vec<_> = thread.entries.iter().map(kind).collect();
        assert_eq!(
            kinds,
            ["lilo_user", "state_update", "lilo_turn_end", "state_update"]
        );
        assert_eq!(thread.checkpoints, [None, Some("abc".to_owned())]);
        let again = Thread::read(&thread.write()).unwrap();
        assert_eq!(again.entries, thread.entries);
        assert_eq!(again.checkpoints, thread.checkpoints);
        assert!(Thread::read(b"{}").is_none());
    }
}
