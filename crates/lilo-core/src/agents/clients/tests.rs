use super::*;
use crate::agents::scratch::Scratch;

const HELPER: &str = "/Applications/Example.app/Contents/MacOS/lilo-mcp";

fn registry(home: &Scratch) -> Registry {
    Registry {
        home: home.0.clone(),
        helper: HELPER.to_owned(),
        name: "lilo",
    }
}

fn harness(id: &str) -> &'static Harness {
    Harness::by_id(id).unwrap()
}

fn configured(registry: &Registry) -> Vec<&'static str> {
    let known = registry
        .known()
        .into_iter()
        .filter(|known| known.configured);
    known.map(|known| known.harness.id).collect()
}

fn told(lines: &[Line]) -> Vec<String> {
    let tell = |line: &Line| {
        let sign = if line.removed { '-' } else { '+' };
        format!("{sign}{} {}", line.number, line.text)
    };
    lines.iter().map(tell).collect()
}

/// A program that notes what it is asked in `claude-args.txt`.
fn fake_claude(home: &Scratch) {
    let log = home.0.join("claude-args.txt");
    let script = format!("#!/bin/sh\necho \"$@\" >> '{}'\n", log.display());
    home.program(".local/bin/claude", &script);
}

#[test]
fn every_app_gets_the_entry_its_own_docs_show() {
    let home = Scratch::new();
    let registry = registry(&home);
    let file = |key: &str, fields: &str| {
        format!("{{\n  \"{key}\": {{\n    \"lilo\": {{\n{fields}\n    }}\n  }}\n}}\n")
    };
    let command = format!("      \"command\": \"{HELPER}\"");
    let stdio = format!("      \"type\": \"stdio\",\n{command},\n      \"tools\": [\"*\"]");
    let local = format!("      \"type\": \"local\",\n      \"command\": [\"{HELPER}\"]");
    for (id, golden) in [
        ("claudeDesktop", file("mcpServers", &command)),
        ("cursor", file("mcpServers", &command)),
        (
            "codex",
            format!("[mcp_servers.lilo]\ncommand = \"{HELPER}\"\n"),
        ),
        ("zed", file("context_servers", &command)),
        ("vscode", file("mcpServers", &stdio)),
        ("opencode", file("mcp", &local)),
        ("gemini", file("mcpServers", &command)),
    ] {
        assert!(!registry.connect(harness(id)).unwrap().is_empty());
        assert_eq!(home.read(harness(id).path()), golden, "{id}");
        assert_eq!(registry.snippet(harness(id)).trim_end(), golden.trim_end());
    }
    assert_eq!(registry.generic() + "\n", file("mcpServers", &command));
    assert_eq!(configured(&registry).len(), 7);
}

/// Connect changes only Lilo's lines, as the preview said, and Remove gives back every byte.
#[test]
fn a_file_comes_back_byte_for_byte() {
    let json = [
        "{\n  \"theme\": \"dark\",\n  \"mcpServers\": {\n    \"files\": {\n      \"command\": \"npx\",\n      \"args\": [\"-y\", \"~\\/notes\"],\n      \"env\": {\"TOKEN\": \"example-token\", \"N\": 1.50}\n    }\n  },\n  \"window\": {\"size\": [800, 600], \"nested\": {\"a\": {\"b\": null}}}\n}\n",
        "{\r\n\t\"mcpServers\": {\r\n\t\t\"other\": {\"command\": \"/bin/other\"}\r\n\t}\r\n}",
        r#"{"mcpServers":{"a":{"command":"/bin/a"},"b":{"command":"/bin/b"}}}"#,
        "{\n  \"mcpServers\": {}\n}\n",
    ];
    let toml = [
        "# settings\nmodel = \"o3\"\n\n[mcp_servers.other]\ncommand = \"/bin/other\"\nenv = { KEY = \"example\" }\n",
        "model = \"o3\"\r\n\r\n[mcp_servers.other]\r\ncommand = \"/bin/other\"",
        "model = \"o3\"\n\n\n",
        "",
    ];
    let home = Scratch::new();
    let registry = registry(&home);
    for (id, seeds) in [("cursor", json), ("codex", toml)] {
        let (harness, path) = (harness(id), harness(id).path());
        for seed in seeds {
            home.write(path, seed);
            let preview = registry.preview(harness, false);
            registry.connect(harness).unwrap();
            let connected = home.read(path);
            assert!(connected.contains(HELPER), "{connected}");
            assert_eq!(preview.lines, diff(seed, &connected));
            let taken = preview.lines.iter().filter(|line| line.removed).count();
            assert!(taken <= 1, "a neighbour's comma at most: {seed}");
            assert!(registry.preview(harness, false).lines.is_empty());
            assert_eq!(configured(&registry), [id]);
            registry.remove(harness).unwrap();
            assert_eq!(home.read(path), seed, "{id}");
        }
    }
}

#[test]
fn a_new_entry_follows_the_files_layout() {
    let home = Scratch::new();
    let registry = registry(&home);
    let path = harness("cursor").path();
    for (seed, connected) in [
        (
            "{\r\n\t\"mcpServers\": {\r\n\t\t\"other\": {\"command\": \"/bin/other\"}\r\n\t}\r\n}",
            "{\r\n\t\"mcpServers\": {\r\n\t\t\"other\": {\"command\": \"/bin/other\"},\r\n\t\t\"lilo\": {\r\n\t\t\t\"command\": \"HELPER\"\r\n\t\t}\r\n\t}\r\n}",
        ),
        (
            r#"{"mcpServers":{"a":{"command":"/bin/a"}}}"#,
            r#"{"mcpServers":{"a":{"command":"/bin/a"}, "lilo":{"command":"HELPER"}}}"#,
        ),
        (
            "{\n  \"theme\": \"dark\"\n}\n",
            "{\n  \"theme\": \"dark\",\n  \"mcpServers\": {\n    \"lilo\": {\n      \"command\": \"HELPER\"\n    }\n  }\n}\n",
        ),
    ] {
        home.write(path, seed);
        registry.connect(harness("cursor")).unwrap();
        assert_eq!(home.read(path), connected.replace("HELPER", HELPER));
    }
}

#[test]
fn a_file_lilo_cannot_parse_is_never_rewritten() {
    let home = Scratch::new();
    let registry = registry(&home);
    for (id, seed) in [
        (
            "zed",
            "// my editor\n{\n  \"theme\": \"One Dark\", // next\n}",
        ),
        ("cursor", r#"{"mcpServers": ["not", "an", "object"]}"#),
    ] {
        let harness = harness(id);
        home.write(harness.path(), seed);
        let preview = registry.preview(harness, false);
        assert!(preview.blocked.is_some() && preview.lines.is_empty());
        assert!(preview.snippet.contains(HELPER));
        assert!(registry.connect(harness).is_err());
        assert_eq!(home.read(harness.path()), seed);
        assert!(registry.preview(harness, true).blocked.is_none());
    }
    // The machine's own programs can be listed too.
    let listed = registry.known();
    let mut listed = listed
        .iter()
        .filter(|known| ["zed", "cursor"].contains(&known.harness.id));
    assert!(listed.clone().count() == 2 && listed.all(|known| known.copy_only));
    let codex = home.0.join(".codex/config.toml");
    fs::create_dir_all(codex.parent().unwrap()).unwrap();
    fs::write(&codex, [0x5B, 0xFF, 0xFE, 0x5D]).unwrap();
    assert!(registry.connect(harness("codex")).is_err());
    assert_eq!(fs::read(&codex).unwrap(), [0x5B, 0xFF, 0xFE, 0x5D]);
}

#[test]
fn a_linked_file_stays_a_link_with_its_permissions() {
    use std::os::unix::fs::PermissionsExt as _;
    let home = Scratch::new();
    home.write(
        "dotfiles/mcp.json",
        r#"{"mcpServers": {"other": {"command": "/bin/other"}}}"#,
    );
    let target = home.0.join("dotfiles/mcp.json");
    fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
    fs::create_dir_all(home.0.join(".cursor")).unwrap();
    let link = home.0.join(".cursor/mcp.json");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    registry(&home).connect(harness("cursor")).unwrap();
    assert_eq!(fs::read_link(&link).unwrap(), target);
    assert!(home.read("dotfiles/mcp.json").contains(HELPER));
    let mode = fs::metadata(&target).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn a_moved_lilo_is_found_again_and_other_servers_stay() {
    let home = Scratch::new();
    let registry = registry(&home);
    let gone = "/gone/Example.app/Contents/MacOS/lilo-mcp";
    home.write(
        harness("opencode").path(),
        &format!(r#"{{"mcp": {{"lilo": {{"type": "local", "command": ["{gone}"]}}}}}}"#),
    );
    home.write(
        harness("codex").path(),
        &format!("# mine\n\n[mcp_servers.lilo]\ncommand = \"{gone}\"\n\n[mcp_servers.lilo.env]\nA = \"1\"\n\n[mcp_servers.other]\ncommand = \"/bin/other\"\n"),
    );
    // Another program that exists is the user's own choice.
    home.write(
        harness("cursor").path(),
        r#"{"mcpServers": {"lilo": {"command": "/bin/sh"}}}"#,
    );
    let preview = registry.preview(harness("codex"), false);
    let told = told(&preview.lines);
    assert!(told.contains(&format!("-4 command = \"{gone}\"")));
    assert!(told.contains(&format!("+4 command = \"{HELPER}\"")));
    assert_eq!(registry.repair(), ["codex", "opencode"]);
    assert_eq!(
        home.read(harness("codex").path()),
        format!(
            "# mine\n\n[mcp_servers.lilo]\ncommand = \"{HELPER}\"\n\n[mcp_servers.other]\ncommand = \"/bin/other\"\n"
        )
    );
    assert!(home.read(harness("opencode").path()).contains(HELPER));
    let known = registry.known();
    let stale: Vec<_> = known.iter().filter(|known| known.stale).collect();
    assert_eq!(stale.len(), 1);
    assert_eq!(stale[0].harness.id, "cursor");
}

#[test]
fn claude_code_edits_its_own_file() {
    let home = Scratch::new();
    let registry = registry(&home);
    fake_claude(&home);
    let harness = harness("claudeCode");
    let add = format!("mcp add --scope user lilo -- {HELPER}");
    assert_eq!(
        registry.preview(harness, false).command,
        Some(format!("claude {add}"))
    );
    assert_eq!(registry.connect(harness), Ok("Added Lilo to Claude Code"));
    assert_eq!(
        home.read("claude-args.txt"),
        format!("mcp remove --scope user lilo\n{add}\n")
    );
    registry.remove(harness).unwrap();
    assert!(
        home.read("claude-args.txt")
            .ends_with(&format!("{add}\nmcp remove --scope user lilo\n"))
    );
}

#[test]
fn a_preview_shows_only_the_lines_that_change() {
    let home = Scratch::new();
    let registry = registry(&home);
    home.write(".cursor/mcp.json", "{\n  \"mcpServers\": {\n    \"other\": {\n      \"command\": \"/bin/other\",\n      \"env\": {\n        \"KEY\": \"secret\"\n      }\n    }\n  }\n}\n");
    let preview = registry.preview(harness("cursor"), false);
    assert_eq!(
        told(&preview.lines),
        [
            "+8     },",
            "+9     \"lilo\": {",
            &format!("+10       \"command\": \"{HELPER}\"")
        ]
    );
    assert_eq!(
        told(&diff("a\nb\nc\nd", "a\nB\nc\nd\ne")),
        ["-2 b", "+2 B", "+5 e"]
    );
}

#[test]
fn an_agent_is_known_by_the_name_it_gives() {
    let id = |name| Harness::by_client(name).map(|harness| harness.id);
    assert_eq!(id("claude-ai"), Some("claudeDesktop"));
    assert_eq!(id("local-agent-mode-lilo"), Some("claudeDesktop"));
    assert_eq!(id("Codex-MCP-Client"), Some("codex"));
    assert_eq!(id("goose"), None);
}
