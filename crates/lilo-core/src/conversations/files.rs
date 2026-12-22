//! The files of a conversation's project, for `@` in the composer: listed once and kept for a short while, so that
//! typing a query never walks the disk again.
use super::checkpoints::{git, root};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const KEPT: Duration = Duration::from_secs(30);
const MOST: usize = 50_000;
const SHOWN: usize = 20;

#[derive(Debug, Default)]
pub struct Files(Option<(PathBuf, Vec<String>, Instant)>);

fn in_order(needle: &str, text: &str) -> bool {
    let mut left = needle.chars().peekable();
    for c in text.chars() {
        left.next_if_eq(&c);
    }
    left.peek().is_none()
}

/// What git knows of the project, ignored files left out, else a walk that skips hidden folders.
fn list(folder: &Path) -> Vec<String> {
    let known = [
        "ls-files",
        "--cached",
        "--others",
        "--exclude-standard",
        "-z",
    ];
    if let Some(out) = root(folder).and_then(|_| git(folder, None, &known, Duration::from_secs(10)))
    {
        let paths = out.split(|&byte| byte == 0).filter(|path| !path.is_empty());
        let paths = paths.filter_map(|path| String::from_utf8(path.to_vec()).ok());
        return paths.take(MOST).collect();
    }
    let (mut found, mut folders) = (Vec::new(), vec![folder.to_owned()]);
    while let Some(within) = folders.pop() {
        for entry in fs::read_dir(within).into_iter().flatten().flatten() {
            let (path, kind) = (entry.path(), entry.file_type());
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if kind.as_ref().is_ok_and(fs::FileType::is_dir) {
                // An application or a bundle is one thing, not a folder of files.
                let bundle = path
                    .extension()
                    .is_some_and(|end| end == "app" || end == "bundle");
                if !bundle {
                    folders.push(path);
                }
            } else if kind.is_ok_and(|kind| kind.is_file())
                && let Some(path) = path.strip_prefix(folder).ok().and_then(Path::to_str)
            {
                found.push(path.to_owned());
                if found.len() == MOST {
                    return found;
                }
            }
        }
    }
    found
}

impl Files {
    /// The files that match `query`, best first: those whose name starts with it, then holds it, then whose path does,
    /// then those with its letters in order. Reads the disk: never on the main thread.
    pub fn search(&mut self, query: &str, folder: &Path) -> Vec<String> {
        let kept = self.0.as_ref();
        if kept.is_none_or(|(known, _, at)| known != folder || at.elapsed() > KEPT) {
            self.0 = Some((folder.to_owned(), list(folder), Instant::now()));
        }
        let files = self.0.as_ref().map_or(&[][..], |(_, files, _)| files);
        let needle = query.to_lowercase();
        let rank = |path: &String| {
            let lower = path.to_lowercase();
            let name = lower.rsplit('/').next().unwrap_or_default();
            let ranks = [
                name.starts_with(&needle),
                name.contains(&needle),
                lower.contains(&needle),
                in_order(&needle, &lower),
            ];
            ranks.iter().position(|fits| *fits)
        };
        if needle.is_empty() {
            return files.iter().take(SHOWN).cloned().collect();
        }
        let mut ranked: Vec<_> = files
            .iter()
            .filter_map(|path| Some((rank(path)?, path)))
            .collect();
        ranked.sort_by_key(|(rank, path)| (*rank, path.len()));
        ranked
            .into_iter()
            .take(SHOWN)
            .map(|(_, path)| path.clone())
            .collect()
    }
}

#[test]
fn a_file_is_found_by_its_name_then_its_path_then_its_letters() {
    let folder = crate::agents::scratch::Scratch::new();
    for path in [
        "src/window.rs",
        "window/tabs.rs",
        "docs/a_window.md",
        "w/i/n/d.rs",
        ".git-not/x",
    ] {
        folder.write(path, "");
    }
    let mut files = Files::default();
    let found = files.search("Wind", &folder.0);
    assert_eq!(
        found,
        [
            "src/window.rs",
            "docs/a_window.md",
            "window/tabs.rs",
            "w/i/n/d.rs"
        ]
    );
    assert_eq!(files.search("", &folder.0).len(), 4);
    assert!(files.search("zzz", &folder.0).is_empty());
}
