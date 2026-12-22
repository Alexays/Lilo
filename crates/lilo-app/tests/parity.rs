//! PARITY.md against the interface and the sources: a command, event or setting is `missing` there exactly when no code
//! handles it, and a proof names what it proves.
use lilo_core::handler::ui;
use std::{collections::BTreeMap, fs, path::Path};

/// Where the settings are chosen.
const PANELS: &str = "/components/settings/";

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

/// The interface's files with their path, tests and generated ones aside.
fn interface(dir: &Path, out: &mut Vec<(String, String)>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.to_str().unwrap();
        let source = path
            .extension()
            .is_some_and(|ext| ext == "ts" || ext == "svelte");
        if path.is_dir() {
            interface(&path, out);
        } else if source && !name.contains(".test.") && !name.contains(".gen.") {
            out.push((name.to_owned(), fs::read_to_string(&path).unwrap()));
        }
    }
}

/// The settings the interface writes, each with whether it reads it past the screens that choose it.
fn settings(files: &[(String, String)]) -> BTreeMap<String, bool> {
    // By key, how the interface spells it.
    let mut written = BTreeMap::new();
    for name in files.iter().flat_map(|(_, text)| {
        let calls = text.split("setSetting(").skip(1);
        let calls = calls.chain(text.split("settingsActions.set(").skip(1));
        calls.filter_map(|rest| rest.split([',', ')']).next())
    }) {
        if name.starts_with('"') {
            written.insert(name.trim_matches('"').to_owned(), name.to_owned());
        } else if name.contains('.') {
            let panels = files.iter().filter(|(file, _)| file.contains(PANELS));
            for rest in panels.flat_map(|(_, text)| text.split("key: \"").skip(1)) {
                let key = rest.split('"').next().unwrap();
                written.insert(key.to_owned(), format!("\"{key}\""));
            }
        } else if !["key", "key: string"].contains(&name) {
            let known = format!("const {name} = ");
            let value = files.iter().find_map(|(_, text)| text.split_once(&known));
            let value = value.and_then(|(_, value)| value.split(['"', '`']).nth(1));
            let value = value.unwrap_or_else(|| panic!("which setting is {name}?"));
            // One for each space ends with its id.
            let key = value.split(".${").next().unwrap();
            written.insert(key.to_owned(), name.to_owned());
        }
    }
    let others = files
        .iter()
        .filter(|(file, _)| !file.contains(PANELS) && !file.contains("/Onboarding"));
    let others: String = others.map(|(_, text)| text.as_str()).collect();
    let read = |(key, name): (String, String)| {
        let writes = format!("setSetting({name}");
        let ways = [
            format!("getSetting({name}"),
            format!("[{name}]"),
            format!("settings?.{key}"),
        ];
        let read = ways.iter().any(|way| {
            others.match_indices(way).any(|(at, _)| {
                let line = others[..at].rsplit('\n').next().unwrap();
                !line.contains(&writes)
            })
        });
        (key, read)
    };
    written.into_iter().map(read).collect()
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
    let mut files = Vec::new();
    interface(&root.join("lilo-ui/src"), &mut files);
    let settings = settings(&files);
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
                "Settings" => {
                    all.contains(&format!("\"{name}\"")) || settings.get(name) == Some(&true)
                }
                _ => !matches!(state, "missing" | "dropped"),
            };
            let known = match state {
                "missing" | "dropped" => !handled,
                "untested" => handled,
                "done" => {
                    let text = fs::read_to_string(root.join(proof)).unwrap_or_default();
                    let bridge = matches!(title, "Commands" | "Events" | "Settings");
                    handled && !text.is_empty() && (!bridge || text.contains(name))
                }
                _ => false,
            };
            if !known {
                wrong.push(format!("{title}: {name} is not {state}"));
            }
        }
        let written = match title {
            "Commands" => keys(&protocol, "BridgeCommandPayloadMap"),
            "Events" => keys(&protocol, "BridgeEventPayloadMap"),
            "Settings" => settings.keys().map(String::as_str).collect(),
            _ => continue,
        };
        names.sort_unstable();
        assert_eq!(names, written, "{title}");
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
