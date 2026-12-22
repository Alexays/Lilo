//! The agent apps Lilo registers its MCP server with, each in its own configuration file.
//! Only Lilo's own entry changes there: every other byte of the file stays as it was.
use super::Failure;
use std::{
    fs,
    io::Read as _,
    ops::Range,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use stitch_sdk::json::{self, Value};

#[cfg(test)]
mod tests;

const UNREADABLE: &str = "Lilo could not read %@: add this server to it yourself: %@";

/// What an app wants under Lilo's name.
#[derive(Clone, Copy, Debug)]
enum Entry {
    /// `{"command": ...}`
    Command,
    /// `{"type": "stdio", "command": ..., "tools": ["*"]}`
    Stdio,
    /// `{"type": "local", "command": [...]}`
    Local,
}

/// How the server is added, with the file it ends up in, from the home.
#[derive(Clone, Copy, Debug)]
enum Config {
    /// `claude mcp add` owns the file, Lilo only reads it.
    Cli(&'static str),
    /// `<key>.lilo` of a file written only when it is strict JSON.
    Json(&'static str, &'static str, Entry),
    /// A `[mcp_servers.lilo]` table.
    Toml(&'static str),
}

#[derive(Debug)]
pub struct Harness {
    pub id: &'static str,
    /// The identifier of its application.
    pub app: Option<&'static str>,
    config: Config,
    /// Its command-line tool, looked up in `~/.local/bin`, `extra` and the Homebrew prefixes.
    binary: Option<&'static str>,
    extra: &'static [&'static str],
    /// What it leaves in the home once installed.
    folders: &'static [&'static str],
    /// The names it gives when it connects, lowercase, and how others start.
    handshakes: &'static [&'static str],
    prefix: Option<&'static str>,
    /// What Settings says once it is connected.
    added: &'static str,
}

/// In the order Settings lists them.
pub static ALL: [Harness; 8] = [
    Harness {
        id: "claudeCode",
        app: None,
        config: Config::Cli(".claude.json"),
        binary: Some("claude"),
        extra: &[".claude/local/claude"],
        folders: &[".claude"],
        handshakes: &["claude-code"],
        prefix: None,
        added: "Added Lilo to Claude Code",
    },
    Harness {
        id: "claudeDesktop",
        app: Some("com.anthropic.claudefordesktop"),
        config: Config::Json(
            "Library/Application Support/Claude/claude_desktop_config.json",
            "mcpServers",
            Entry::Command,
        ),
        binary: None,
        extra: &[],
        folders: &["Library/Application Support/Claude"],
        handshakes: &["claude-ai"],
        prefix: Some("local-agent-mode-"),
        added: "Added Lilo to Claude Desktop: quit and reopen Claude to load it",
    },
    Harness {
        id: "codex",
        app: Some("com.openai.codex"),
        config: Config::Toml(".codex/config.toml"),
        binary: Some("codex"),
        extra: &[],
        folders: &[".codex"],
        handshakes: &["codex", "codex-mcp-client"],
        prefix: None,
        added: "Added Lilo to Codex",
    },
    Harness {
        id: "cursor",
        app: Some("com.todesktop.230313mzl4w4u92"),
        config: Config::Json(".cursor/mcp.json", "mcpServers", Entry::Command),
        binary: None,
        extra: &[],
        folders: &[".cursor"],
        handshakes: &["cursor", "cursor-vscode"],
        prefix: None,
        added: "Added Lilo to Cursor",
    },
    Harness {
        id: "zed",
        app: Some("dev.zed.Zed"),
        config: Config::Json(
            ".config/zed/settings.json",
            "context_servers",
            Entry::Command,
        ),
        binary: Some("zed"),
        extra: &[],
        folders: &[".config/zed"],
        handshakes: &["zed"],
        prefix: None,
        added: "Added Lilo to Zed",
    },
    Harness {
        id: "vscode",
        app: Some("com.microsoft.VSCode"),
        config: Config::Json(".copilot/mcp-config.json", "mcpServers", Entry::Stdio),
        binary: Some("code"),
        extra: &[],
        folders: &[".vscode"],
        handshakes: &["visual studio code", "vscode"],
        prefix: None,
        added: "Added Lilo to VS Code",
    },
    Harness {
        id: "opencode",
        app: None,
        config: Config::Json(".config/opencode/opencode.json", "mcp", Entry::Local),
        binary: Some("opencode"),
        extra: &[".opencode/bin/opencode"],
        folders: &[".config/opencode"],
        handshakes: &["opencode"],
        prefix: None,
        added: "Added Lilo to OpenCode",
    },
    Harness {
        id: "gemini",
        app: None,
        config: Config::Json(".gemini/settings.json", "mcpServers", Entry::Command),
        binary: Some("gemini"),
        extra: &[],
        folders: &[".gemini"],
        handshakes: &["gemini-cli-mcp-client"],
        prefix: None,
        added: "Added Lilo to Gemini CLI",
    },
];

impl Harness {
    pub fn by_id(id: &str) -> Option<&'static Self> {
        ALL.iter().find(|harness| harness.id == id)
    }

    /// The app behind the name an agent gives when it connects.
    pub fn by_client(name: &str) -> Option<&'static Self> {
        let name = name.to_lowercase();
        ALL.iter().find(|harness| {
            harness.handshakes.contains(&name.as_str())
                || harness.prefix.is_some_and(|start| name.starts_with(start))
        })
    }

    pub const fn path(&self) -> &'static str {
        match self.config {
            Config::Cli(path) | Config::Json(path, _, _) | Config::Toml(path) => path,
        }
    }
}

/// A line of the file as it is (`removed`) or as it will be, numbered from 1.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Line {
    pub number: usize,
    pub removed: bool,
    pub text: String,
}

/// What Connect or Remove does, before it does it.
#[derive(Debug, Default)]
pub struct Preview {
    pub path: String,
    /// What Claude Code's own tool runs.
    pub command: Option<String>,
    pub lines: Vec<Line>,
    /// What to paste by hand where Lilo cannot write the file.
    pub snippet: String,
    pub blocked: Option<Failure>,
}

/// An app that is here or names Lilo.
#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a fact of the client's file"
)]
pub struct Known {
    pub harness: &'static Harness,
    pub configured: bool,
    /// Its entry names a Lilo at another path.
    pub stale: bool,
    /// Lilo cannot write its file.
    pub copy_only: bool,
    /// Its command-line tool is here.
    pub tool: bool,
}

/// The home whose files are edited, the server they start and its name there.
#[derive(Clone, Debug)]
pub struct Registry {
    pub home: PathBuf,
    pub helper: String,
    pub name: &'static str,
}

struct Change {
    file: PathBuf,
    before: Vec<u8>,
    after: Vec<u8>,
}

impl Registry {
    pub fn generic(&self) -> String {
        self.whole("mcpServers", Entry::Command)
    }

    /// A file holding only Lilo's entry.
    fn whole(&self, key: &str, entry: Entry) -> String {
        let member = self.member(entry, ": ", "\n", "  ", Some("    "));
        format!("{{\n  {}: {{\n    {member}\n  }}\n}}", quoted(key))
    }

    /// `"lilo": {...}` with the file's own spacing: on one line without `at`, the indentation of its first line.
    fn member(
        &self,
        entry: Entry,
        colon: &str,
        newline: &str,
        indent: &str,
        at: Option<&str>,
    ) -> String {
        let helper = quoted(&self.helper);
        let fields = match entry {
            Entry::Command => vec![("command", helper)],
            Entry::Stdio => vec![
                ("type", "\"stdio\"".to_owned()),
                ("command", helper),
                ("tools", "[\"*\"]".to_owned()),
            ],
            Entry::Local => vec![
                ("type", "\"local\"".to_owned()),
                ("command", format!("[{helper}]")),
            ],
        };
        let mut body = String::new();
        for (name, value) in &fields {
            if !body.is_empty() {
                body.push_str(if at.is_some() { "," } else { ", " });
            }
            if let Some(at) = at {
                body.push_str(newline);
                body.push_str(at);
                body.push_str(indent);
            }
            body.push_str(&quoted(name));
            body.push_str(colon);
            body.push_str(value);
        }
        if let Some(at) = at {
            body.push_str(newline);
            body.push_str(at);
        }
        format!("\"{}\"{colon}{{{body}}}", self.name)
    }

    fn add_command(&self) -> String {
        format!(
            "claude mcp add --scope user {} -- {}",
            self.name, self.helper
        )
    }

    /// What the user pastes into the app's file themselves.
    pub fn snippet(&self, harness: &Harness) -> String {
        match harness.config {
            Config::Cli(_) => self.add_command(),
            Config::Json(_, key, entry) => self.whole(key, entry),
            Config::Toml(_) => self.table("\n") + "\n",
        }
    }

    pub fn preview(&self, harness: &Harness, remove: bool) -> Preview {
        let mut preview = Preview {
            path: format!("~/{}", harness.path()),
            ..Preview::default()
        };
        if !remove {
            preview.snippet = self.snippet(harness);
        }
        if matches!(harness.config, Config::Cli(_)) {
            preview.command = Some(if remove {
                format!("claude mcp remove --scope user {}", self.name)
            } else {
                self.add_command()
            });
            return preview;
        }
        match self.edit(harness, remove) {
            Ok(Some(change)) => {
                let text = |bytes| String::from_utf8_lossy(bytes).into_owned();
                preview.lines = diff(&text(&change.before), &text(&change.after));
            }
            Ok(None) => {}
            Err(error) => preview.blocked = Some(error),
        }
        preview
    }

    /// Writes the app's configuration and gives what Settings says then.
    pub fn connect(&self, harness: &Harness) -> Result<&'static str, Failure> {
        if matches!(harness.config, Config::Cli(_)) {
            let claude = self.claude(harness).ok_or_else(|| {
                Failure::new(
                    "Claude Code is not installed. Once it is, run: %@",
                    &[&self.add_command()],
                )
            })?;
            // `add` refuses a name already taken.
            self.forget(&claude);
            let added = run(
                &claude,
                &[
                    "mcp",
                    "add",
                    "--scope",
                    "user",
                    self.name,
                    "--",
                    &self.helper,
                ],
                Duration::from_secs(15),
            );
            if !matches!(added, Some((true, _))) {
                let said = added.map(|(_, output)| output).unwrap_or_default();
                return Err(Failure::new(
                    "Claude Code refused the server: %@",
                    &[said.trim()],
                ));
            }
        } else if let Some(change) = self.edit(harness, false)? {
            write(&change)?;
        }
        Ok(harness.added)
    }

    /// Takes Lilo out of the app's configuration, whose other servers and keys stay.
    pub fn remove(&self, harness: &Harness) -> Result<(), Failure> {
        if matches!(harness.config, Config::Cli(_)) {
            if let Some(claude) = self.claude(harness) {
                self.forget(&claude);
            }
        } else if let Some(change) = self.edit(harness, true)? {
            write(&change)?;
        }
        Ok(())
    }

    fn forget(&self, claude: &str) {
        let arguments = ["mcp", "remove", "--scope", "user", self.name];
        run(claude, &arguments, Duration::from_secs(15));
    }

    /// Points the files at this Lilo again when the one they name is gone.
    pub fn repair(&self) -> Vec<&'static str> {
        let mut repaired = Vec::new();
        for harness in &ALL {
            let moved = self
                .server(harness)
                .is_some_and(|command| command != self.helper && !Path::new(&command).exists());
            if moved
                && let Ok(Some(change)) = self.edit(harness, false)
                && write(&change).is_ok()
            {
                repaired.push(harness.id);
            }
        }
        repaired
    }

    /// The apps that are here or name Lilo.
    pub fn known(&self) -> Vec<Known> {
        let known = |harness: &'static Harness| {
            let (configured, installed) = (self.configured(harness), self.installed(harness));
            if !configured && !installed {
                return None;
            }
            let server = self.server(harness);
            Some(Known {
                harness,
                configured,
                stale: server.is_some_and(|command| command != self.helper),
                copy_only: !configured && self.preview(harness, false).blocked.is_some(),
                tool: installed && harness.binary.is_some(),
            })
        };
        ALL.iter().filter_map(known).collect()
    }

    fn installed(&self, harness: &Harness) -> bool {
        let found = |folder: &&str| self.home.join(folder).exists();
        harness.folders.iter().any(found) || self.binary(harness).is_some()
    }

    fn configured(&self, harness: &Harness) -> bool {
        match harness.config {
            Config::Toml(path) => {
                fs::read(self.home.join(path)).is_ok_and(|text| self.own_table(&text).is_some())
            }
            Config::Cli(path) => self.entry(path, "mcpServers", |_| ()).is_some(),
            Config::Json(path, key, _) => self.entry(path, key, |_| ()).is_some(),
        }
    }

    /// The program the app's file starts for Lilo; none for Claude Code, whose own tool edits its file.
    fn server(&self, harness: &Harness) -> Option<String> {
        match harness.config {
            Config::Cli(_) => None,
            Config::Json(path, key, _) => self.entry(path, key, |server| {
                let command = server.get("command")?;
                let command = command.as_array().and_then(<[_]>::first).unwrap_or(command);
                command.as_str().map(str::to_owned)
            })?,
            Config::Toml(path) => {
                let text = fs::read(self.home.join(path)).ok()?;
                let table = std::str::from_utf8(&text[self.own_table(&text)?]).ok()?;
                let line = table.lines().find(|line| line.starts_with("command"))?;
                line.split('"').nth(1).map(str::to_owned)
            }
        }
    }

    /// Reads Lilo's entry among the servers under `key`.
    fn entry<R>(&self, path: &str, key: &str, read: impl FnOnce(&Value<'_>) -> R) -> Option<R> {
        let text = fs::read(self.home.join(path)).ok()?;
        let config = json::parse(&text).ok()?;
        let server = config.get(key)?.get(self.name)?;
        server.as_object().is_some().then(|| read(server))
    }

    /// Where its installers put it: an app opened from the desktop has no terminal PATH.
    fn binary(&self, harness: &Harness) -> Option<String> {
        let name = harness.binary?;
        let local = format!(".local/bin/{name}");
        let own = std::iter::once(local.as_str()).chain(harness.extra.iter().copied());
        let shared = ["/opt/homebrew/bin", "/usr/local/bin"].map(|dir| Path::new(dir).join(name));
        own.map(|path| self.home.join(path))
            .chain(shared)
            .find(|path| executable(path))
            .and_then(|path| path.to_str().map(str::to_owned))
    }

    fn claude(&self, harness: &Harness) -> Option<String> {
        self.binary(harness).or_else(|| {
            let find = format!("command -v {}", harness.binary?);
            let shell = run("/bin/zsh", &["-lc", &find], Duration::from_secs(5));
            let found = shell.filter(|(ok, _)| *ok)?.1.trim().to_owned();
            (!found.is_empty()).then_some(found)
        })
    }

    /// The app's file as it is and as Connect or Remove leaves it, none when nothing changes. The preview shows what
    /// this makes, so it is what gets written.
    fn edit(&self, harness: &Harness, remove: bool) -> Result<Option<Change>, Failure> {
        let file = self.home.join(harness.path());
        let unreadable = || {
            Failure::new(
                UNREADABLE,
                &[&file.to_string_lossy(), &self.snippet(harness)],
            )
        };
        let before = match fs::read(&file) {
            Ok(before) => before,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(_) if remove => return Ok(None),
            Err(_) => return Err(unreadable()),
        };
        if std::str::from_utf8(&before).is_err() {
            return if remove { Ok(None) } else { Err(unreadable()) };
        }
        let after = match harness.config {
            Config::Cli(_) => None,
            Config::Json(_, key, entry) => match self.edit_json(&before, key, entry, remove) {
                Ok(after) => after,
                Err(()) if remove => None,
                Err(()) => return Err(unreadable()),
            },
            Config::Toml(_) => self.edit_toml(&before, remove),
        };
        let after = after.filter(|after| *after != before);
        Ok(after.map(|after| Change {
            file,
            before,
            after,
        }))
    }

    /// The table Codex reads.
    fn table(&self, newline: &str) -> String {
        format!(
            "[mcp_servers.{}]{newline}command = {}",
            self.name,
            quoted(&self.helper)
        )
    }

    /// Connect then Remove gives the file back byte for byte, comments included.
    fn edit_toml(&self, text: &[u8], remove: bool) -> Option<Vec<u8>> {
        let newline = line_ending(text);
        let table = self.table(newline);
        let Some(range) = self.own_table(text) else {
            if remove {
                return None;
            }
            let mut out = text.to_vec();
            if !text.is_empty() {
                out.extend_from_slice(newline.as_bytes());
                // A file with no final newline gets none, so that Remove can give it back as it was.
                if text.last() != Some(&b'\n') {
                    out.extend_from_slice(newline.as_bytes());
                    out.extend_from_slice(table.as_bytes());
                    return Some(out);
                }
            }
            out.extend_from_slice(table.as_bytes());
            out.extend_from_slice(newline.as_bytes());
            return Some(out);
        };
        let ends_line = text[range.clone()].last() == Some(&b'\n');
        if !remove {
            let end = if ends_line { newline } else { "" };
            return Some(
                [
                    &text[..range.start],
                    table.as_bytes(),
                    end.as_bytes(),
                    &text[range.end..],
                ]
                .concat(),
            );
        }
        let mut start = range.start;
        // At the end of the file, the blank line Connect put before the table goes too.
        if range.end == text.len() {
            for _ in 0..if ends_line { 1 } else { 2 } {
                if text[..start].ends_with(newline.as_bytes()) {
                    start -= newline.len();
                }
            }
        }
        Some([&text[..start], &text[range.end..]].concat())
    }

    /// Lilo's table and its sub-tables, through the end of the last line that is not blank.
    fn own_table(&self, text: &[u8]) -> Option<Range<usize>> {
        let header = format!("[mcp_servers.{}]", self.name);
        let own = format!("[mcp_servers.{}.", self.name);
        let mut lines = std::iter::once(0).chain(
            text.iter()
                .enumerate()
                .filter(|(_, byte)| **byte == b'\n')
                .map(|(at, _)| at + 1),
        );
        let start = lines.find(|&at| text[at..].starts_with(header.as_bytes()))?;
        let mut end = lines
            .find(|&at| text.get(at) == Some(&b'[') && !text[at..].starts_with(own.as_bytes()))
            .unwrap_or(text.len());
        while end > start && matches!(text[end - 1], b'\n' | b'\r') {
            end -= 1;
        }
        end += usize::from(text.get(end) == Some(&b'\r'));
        end += usize::from(text.get(end) == Some(&b'\n'));
        Some(start..end)
    }

    /// Edits `key.lilo` in the text itself, laid out as its neighbours. Refuses a file that is no strict JSON object, or
    /// whose servers are none: rewriting it could lose them.
    fn edit_json(
        &self,
        text: &[u8],
        key: &str,
        entry: Entry,
        remove: bool,
    ) -> Result<Option<Vec<u8>>, ()> {
        let newline = line_ending(text);
        if text.trim_ascii().is_empty() {
            return Ok((!remove).then(|| (self.whole(key, entry) + newline).into_bytes()));
        }
        if !matches!(json::parse(text), Ok(Value::Object(_))) {
            return Err(());
        }
        let root = Object::read(text, skip_space(text, 0));
        let text_of = |range: Range<usize>| String::from_utf8_lossy(&text[range]).into_owned();
        let colon = root
            .members
            .first()
            .map_or_else(|| ": ".to_owned(), |m| text_of(m.key_end..m.value.start));
        let indent = indent_unit(text);
        let lilo = |at: Option<&str>| self.member(entry, &colon, newline, &indent, at);
        let Some(servers) = root.members.iter().rev().find(|m| m.key == key) else {
            if remove {
                return Ok(None);
            }
            let block = |at: Option<&str>| {
                let key = quoted(key);
                at.map_or_else(
                    || format!("{key}{colon}{{{}}}", lilo(None)),
                    |at| {
                        let inner = format!("{at}{indent}");
                        let member = lilo(Some(&inner));
                        format!("{key}{colon}{{{newline}{inner}{member}{newline}{at}}}")
                    },
                )
            };
            return Ok(Some(root.insert(text, newline, &indent, block)));
        };
        if text[servers.value.start] != b'{' {
            return Err(());
        }
        let object = Object::read(text, servers.value.start);
        let Some(at) = object.members.iter().position(|m| m.key == self.name) else {
            return Ok((!remove).then(|| object.insert(text, newline, &indent, lilo)));
        };
        let member = &object.members[at];
        let (range, entry) = if !remove {
            let entry = lilo(line_indent(text, member.start).as_deref());
            (member.start..member.value.end, entry)
        } else if object.members.len() == 1 {
            (object.open + 1..object.close, String::new())
        } else if at > 0 {
            (
                object.members[at - 1].value.end..member.value.end,
                String::new(),
            )
        } else {
            (member.start..object.members[1].start, String::new())
        };
        Ok(Some(
            [&text[..range.start], entry.as_bytes(), &text[range.end..]].concat(),
        ))
    }
}

struct Member {
    key: String,
    start: usize,
    key_end: usize,
    value: Range<usize>,
}

/// The members of an object in a text known to be strict JSON.
struct Object {
    open: usize,
    close: usize,
    members: Vec<Member>,
}

impl Object {
    fn read(text: &[u8], open: usize) -> Self {
        let mut members = Vec::new();
        let mut at = skip_space(text, open + 1);
        while at < text.len() && text[at] != b'}' {
            let key_end = value_end(text, at);
            let key = json::parse(&text[at..key_end]).ok();
            let start = skip_space(text, skip_space(text, key_end) + 1);
            let end = value_end(text, start);
            members.push(Member {
                key: key
                    .and_then(|k| Some(k.as_str()?.to_owned()))
                    .unwrap_or_default(),
                start: at,
                key_end,
                value: start..end,
            });
            at = skip_space(text, end);
            if text.get(at) == Some(&b',') {
                at = skip_space(text, at + 1);
            }
        }
        Self {
            open,
            close: at,
            members,
        }
    }

    /// Adds a last member: on its own line as its siblings, or beside them when they share one.
    fn insert(
        &self,
        text: &[u8],
        newline: &str,
        indent: &str,
        member: impl Fn(Option<&str>) -> String,
    ) -> Vec<u8> {
        let Some(last) = self.members.last() else {
            let line = text[..self.open].iter().rposition(|&b| b == b'\n');
            let line = &text[line.map_or(0, |at| at + 1)..];
            let spaces = line.iter().take_while(|b| matches!(b, b' ' | b'\t'));
            let outer: String = spaces.map(|&b| char::from(b)).collect();
            let at = format!("{outer}{indent}");
            let body = format!("{newline}{at}{}{newline}{outer}", member(Some(&at)));
            return [&text[..=self.open], body.as_bytes(), &text[self.close..]].concat();
        };
        let added = line_indent(text, last.start).map_or_else(
            || format!(", {}", member(None)),
            |at| format!(",{newline}{at}{}", member(Some(&at))),
        );
        let end = last.value.end;
        [&text[..end], added.as_bytes(), &text[end..]].concat()
    }
}

fn quoted(text: &str) -> String {
    let mut out = Vec::new();
    json::string(&mut out, text);
    String::from_utf8_lossy(&out).into_owned()
}

fn line_ending(text: &[u8]) -> &'static str {
    let first = text.iter().position(|&b| b == b'\n');
    if first.is_some_and(|at| at > 0 && text[at - 1] == b'\r') {
        "\r\n"
    } else {
        "\n"
    }
}

/// The spaces before `at` on its line, none for a member that shares its line.
fn line_indent(text: &[u8], at: usize) -> Option<String> {
    let line = text[..at].iter().rposition(|&b| b == b'\n');
    let before = &text[line.map_or(0, |at| at + 1)..at];
    let blank = before.iter().all(|b| matches!(b, b' ' | b'\t'));
    blank.then(|| String::from_utf8_lossy(before).into_owned())
}

/// One level of the file's indentation: the first indented line's.
fn indent_unit(text: &[u8]) -> String {
    for line in text.split(|&b| b == b'\n').skip(1) {
        let spaces = line.iter().take_while(|b| matches!(b, b' ' | b'\t'));
        let spaces: String = spaces.map(|&b| char::from(b)).collect();
        if !spaces.is_empty() {
            return spaces;
        }
    }
    "  ".to_owned()
}

fn skip_space(text: &[u8], from: usize) -> usize {
    let rest = text.get(from..).unwrap_or_default();
    let space = rest
        .iter()
        .position(|b| !matches!(b, b' ' | b'\n' | b'\r' | b'\t'));
    space.map_or(text.len(), |skipped| from + skipped)
}

/// One past the end of the value that starts at `start`.
fn value_end(text: &[u8], start: usize) -> usize {
    let (mut at, mut depth, mut in_string) = (start, 0, false);
    while at < text.len() {
        let byte = text[at];
        at += 1;
        if in_string {
            match byte {
                b'\\' => at += 1,
                b'"' => in_string = false,
                _ => {}
            }
        } else {
            match byte {
                b'"' => in_string = true,
                b'{' | b'[' => depth += 1,
                b'}' | b']' => depth -= 1,
                _ => {}
            }
        }
        let next = text.get(at);
        let ends = matches!(byte, b'"' | b'}' | b']')
            || next.is_none_or(|b| matches!(b, b' ' | b'\n' | b'\r' | b'\t' | b',' | b'}' | b']'));
        if !in_string && depth == 0 && ends {
            break;
        }
    }
    at
}

/// The lines that differ and none around them: a file's other servers can hold secrets.
fn diff(before: &str, after: &str) -> Vec<Line> {
    let split = |text: &str| -> Vec<String> {
        if text.is_empty() {
            return Vec::new();
        }
        let line = |line: &str| line.strip_suffix('\r').unwrap_or(line).to_owned();
        text.split('\n').map(line).collect()
    };
    let (old, new) = (split(before), split(after));
    let same = |(a, b): &(&String, &String)| a == b;
    let head = old.iter().zip(&new).take_while(same).count();
    let rest = old[head..].iter().rev().zip(new[head..].iter().rev());
    let tail = rest.take_while(same).count();
    let (a, b) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);
    let width = b.len() + 1;
    // Past this the whole middle shows as replaced.
    let fits = a.len() * b.len() <= 250_000;
    let mut common = vec![0_u32; if fits { (a.len() + 1) * width } else { 0 }];
    if fits {
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                common[i * width + j] = if a[i] == b[j] {
                    common[(i + 1) * width + j + 1] + 1
                } else {
                    common[(i + 1) * width + j].max(common[i * width + j + 1])
                };
            }
        }
    }
    let mut lines = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if fits && i < a.len() && j < b.len() && a[i] == b[j] {
            (i, j) = (i + 1, j + 1);
            continue;
        }
        let removed = i < a.len()
            && (!fits || j == b.len() || common[(i + 1) * width + j] >= common[i * width + j + 1]);
        let (at, text) = if removed { (&mut i, a) } else { (&mut j, b) };
        lines.push(Line {
            number: head + *at + 1,
            removed,
            text: text[*at].clone(),
        });
        *at += 1;
    }
    lines
}

/// Writes through a link, so that it stays one, and keeps the file's permissions, which can guard keys.
fn write(change: &Change) -> Result<(), Failure> {
    let target = fs::canonicalize(&change.file).unwrap_or_else(|_| change.file.clone());
    let write = || {
        if let Some(folder) = target.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut name = target.as_os_str().to_owned();
        name.push(".lilo");
        let fresh = PathBuf::from(name);
        // Created with the file's permissions before it holds its contents.
        let mode = fs::metadata(&target).map(|known| known.permissions());
        fs::File::create(&fresh)?;
        if let Ok(mode) = mode {
            fs::set_permissions(&fresh, mode)?;
        }
        fs::write(&fresh, &change.after)?;
        fs::rename(&fresh, &target)
    };
    write().map_err(|error| Failure::new("%@", &[&error.to_string()]))
}

#[cfg(unix)]
pub(crate) fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    fs::metadata(path).is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
pub(crate) fn executable(path: &Path) -> bool {
    path.is_file()
}

/// Runs a program with no input: whether it succeeded and what it said, none when it could not start or outlived
/// `limit`.
pub(crate) fn run(program: &str, arguments: &[&str], limit: Duration) -> Option<(bool, String)> {
    let mut child = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let (done, ended) = std::sync::mpsc::channel();
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let collect = move || {
        let mut said = String::new();
        if let Some(out) = out {
            let _ = out.take(64 << 10).read_to_string(&mut said);
        }
        if let Some(err) = err {
            let _ = err.take(64 << 10).read_to_string(&mut said);
        }
        let _ = done.send(said);
    };
    std::thread::spawn(collect);
    let started = Instant::now();
    let said = ended.recv_timeout(limit);
    if said.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().ok()?;
    let said = said.ok()?;
    (started.elapsed() <= limit).then_some((status.success(), said))
}
