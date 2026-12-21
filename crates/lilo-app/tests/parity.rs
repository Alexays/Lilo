//! PARITY.md against the interface's protocol and the sources: a command or event is `missing` there exactly when no
//! code handles it, and a proof names what it proves.
use lilo_core::handler::ui;
use std::{fs, path::Path};

fn sources(dir: &Path, out: &mut String) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push_str(&fs::read_to_string(path).unwrap());
        }
    }
}

/// The keys of an interface of protocol.ts, which indents its members by one tab.
fn keys<'a>(protocol: &'a str, interface: &str) -> Vec<&'a str> {
    let body = protocol
        .split_once(&format!("interface {interface} {{\n"))
        .and_then(|(_, rest)| rest.split_once("\n}"))
        .unwrap()
        .0;
    let mut keys: Vec<_> = body
        .lines()
        .filter_map(|line| line.strip_prefix('\t')?.split_once(':'))
        .map(|(key, _)| key.trim_matches(['"', '?']))
        .filter(|key| key.starts_with(char::is_alphabetic))
        .collect();
    keys.sort_unstable();
    keys.dedup();
    keys
}

#[test]
fn the_list_says_what_the_app_handles() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let read = |path: &str| fs::read_to_string(root.join(path)).unwrap();
    let (list, protocol) = (
        read("PARITY.md"),
        read("lilo-ui/src/lib/bridge/protocol.ts"),
    );
    let mut app = String::new();
    sources(&root.join("crates/lilo-app/src"), &mut app);
    let mut all = app.clone();
    sources(&root.join("crates/lilo-core/src"), &mut all);
    let all = all.replace('\\', "");
    let mut wrong = Vec::new();
    for section in list.split("\n## ").skip(1) {
        let (title, table) = section.split_once('\n').unwrap();
        let mut names = Vec::new();
        for row in table.lines().filter(|l| l.starts_with("| ")).skip(2) {
            let cells: Vec<_> = row.split('|').map(str::trim).collect();
            let &[_, name, state, proof, _] = cells.as_slice() else {
                panic!("malformed row: {row}");
            };
            names.push(name);
            let handled = match title {
                "Commands" => app.contains(&format!("\"{name}\"")) || ui::handles(name, true),
                "Events" => all.contains(&format!("\"{name}\"")),
                _ => state != "missing",
            };
            let known = match state {
                "missing" | "dropped" => !handled,
                "untested" => handled,
                "done" => {
                    let text = fs::read_to_string(root.join(proof)).unwrap_or_default();
                    let bridge = matches!(title, "Commands" | "Events");
                    handled && !text.is_empty() && (!bridge || text.contains(name))
                }
                _ => false,
            };
            if !known {
                wrong.push(format!("{title}: {name} is not {state}"));
            }
        }
        let interface = match title {
            "Commands" => "BridgeCommandPayloadMap",
            "Events" => "BridgeEventPayloadMap",
            _ => continue,
        };
        names.sort_unstable();
        assert_eq!(names, keys(&protocol, interface), "{title}");
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
