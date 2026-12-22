//! What git knows of a folder. Every call blocks: none runs on the main thread but the reads of `.git`.
use lilo_core::conversations::checkpoints;
use std::{
    fs,
    io::Read as _,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

/// What a repository without a commit is compared with.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
/// Past it a diff is no longer read by anyone, nor by the page.
const LARGEST: usize = 12 << 20;
/// What the untracked files of one read may hold, together and each.
const UNTRACKED: u64 = 8 << 20;
const UNTRACKED_FILE: u64 = 1 << 20;

/// A diff as git prints it, for the page to read.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Diff {
    pub patch: Vec<u8>,
    /// The commit it starts from, and the branch it was found by when comparing with one.
    pub target: String,
    pub base: String,
    /// Files git does not know, with their text unless they are large or binary.
    pub untracked: Vec<(String, Option<Vec<u8>>)>,
    pub too_large: bool,
}

/// Git's output, or None when it fails or takes longer than any answer is worth.
pub fn run(args: &[&str], folder: &Path) -> Option<Vec<u8>> {
    // The folder is any the terminal enters: its configuration must not make git run a program.
    let mut command = Command::new("git");
    for set in [
        "core.quotePath=false",
        "core.fsmonitor=false",
        "core.untrackedCache=false",
    ] {
        command.args(["-c", set]);
    }
    let usual = "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin";
    let path = std::env::var("PATH").unwrap_or_default();
    command.args(args).current_dir(folder);
    command.env("PATH", format!("{path}:{usual}"));
    // Reading takes no lock, so it never fails a command the user runs meanwhile.
    command
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0");
    command.stdin(Stdio::null()).stderr(Stdio::null());
    let mut child = command.stdout(Stdio::piped()).spawn().ok()?;
    let mut out = child.stdout.take()?;
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = out.read_to_end(&mut bytes).is_ok();
        let _ = send.send(read.then_some(bytes));
    });
    let read = receive.recv_timeout(Duration::from_secs(10));
    if read.is_err() {
        let _ = child.kill();
    }
    let ended = child.wait().is_ok_and(|status| status.success());
    read.ok().flatten().filter(|_| ended)
}

fn line(args: &[&str], folder: &Path) -> Option<String> {
    let out = String::from_utf8(run(args, folder)?).ok()?;
    Some(out.trim().to_owned()).filter(|line| !line.is_empty())
}

/// The root of the repository `folder` is in.
pub fn root(folder: &Path) -> Option<&Path> {
    folder.ancestors().find(|at| at.join(".git").exists())
}

/// Where a repository keeps its HEAD, then its branches: they differ in a linked worktree only.
fn stores(root: &Path) -> (PathBuf, PathBuf) {
    let own = root.join(".git");
    let Some(link) = fs::read_to_string(&own).ok() else {
        return (own.clone(), own);
    };
    let link = link.strip_prefix("gitdir: ").unwrap_or_default();
    let own = root.join(link.trim());
    let common = fs::read_to_string(own.join("commondir"));
    let common = common.map_or_else(|_| own.clone(), |common| own.join(common.trim()));
    (own, common)
}

/// The branch of the repository at `root`, or its commit when it is on none.
pub fn branch(root: &Path) -> Option<String> {
    let head = fs::read_to_string(stores(root).0.join("HEAD")).ok()?;
    let head = head.trim();
    let named = head.strip_prefix("ref: refs/heads/");
    Some(
        named
            .unwrap_or_else(|| head.get(..7).unwrap_or(head))
            .to_owned(),
    )
}

/// The main checkout of the repository at `root`: every worktree is of one project.
pub fn project(root: &Path) -> PathBuf {
    let common = stores(root).1;
    let common = common.canonicalize().unwrap_or(common);
    // A submodule's store is inside its parent's, and is a project of its own.
    let main = common.file_name().is_some_and(|name| name == ".git");
    let main = common.parent().filter(|_| main).unwrap_or(root);
    main.canonicalize().unwrap_or_else(|_| main.to_owned())
}

/// The other checkouts of the repository, the main one first.
pub fn worktrees(root: &Path) -> Vec<String> {
    let out = run(&["worktree", "list", "--porcelain"], root).unwrap_or_default();
    let out = String::from_utf8_lossy(&out);
    let records = out
        .split("\n\n")
        .filter(|record| !record.contains("\nbare"));
    let paths = records.filter_map(|record| record.lines().next()?.strip_prefix("worktree "));
    paths
        .filter(|path| Path::new(path).is_dir())
        .map(str::to_owned)
        .collect()
}

/// The files git does not know, with their text while it is short enough to count.
fn untracked(root: &Path) -> Vec<(String, Option<Vec<u8>>)> {
    let args = ["ls-files", "--others", "--exclude-standard", "-z"];
    let out = run(&args, root).unwrap_or_default();
    let mut left = UNTRACKED;
    let mut files = Vec::new();
    for path in out.split(|&byte| byte == 0) {
        let path = String::from_utf8_lossy(path);
        // Another repository inside shows as its folder.
        if path.is_empty() || path.ends_with('/') {
            continue;
        }
        let file = root.join(&*path);
        let size = fs::symlink_metadata(&file).map_or(u64::MAX, |meta| meta.len());
        let text = (size <= UNTRACKED_FILE && size <= left)
            .then(|| fs::read(&file).ok())
            .flatten()
            .filter(|text| !text.iter().take(8000).any(|&byte| byte == 0));
        left -= text.as_ref().map_or(0, |_| size);
        files.push((path.into_owned(), text));
    }
    files
}

/// The lines the working tree adds and removes, as the terminal's row shows them.
pub fn count(root: &Path) -> Option<(usize, usize)> {
    let args = [
        "diff",
        "--numstat",
        "--no-ext-diff",
        "--no-textconv",
        "HEAD",
    ];
    let out = String::from_utf8_lossy(&run(&args, root)?).into_owned();
    let (mut added, mut removed) = (0, 0);
    for row in out.lines() {
        let mut fields = row.split('\t').map(|n| n.parse::<usize>().unwrap_or(0));
        added += fields.next().unwrap_or(0);
        removed += fields.next().unwrap_or(0);
    }
    let texts = untracked(root).into_iter().filter_map(|(_, text)| text);
    added += texts
        .map(|text| text.split_inclusive(|&byte| byte == b'\n').count())
        .sum::<usize>();
    Some((added, removed))
}

/// The branch others leave from: the remote's, else a usual name.
fn default_branch(root: &Path) -> Option<String> {
    let remote = [
        "symbolic-ref",
        "--quiet",
        "--short",
        "refs/remotes/origin/HEAD",
    ];
    line(&remote, root).or_else(|| {
        let names = ["main", "master", "origin/main", "origin/master"];
        let known = |name: &&&str| {
            let commit = format!("{name}^{{commit}}");
            line(&["rev-parse", "--verify", "--quiet", &commit], root).is_some()
        };
        names.iter().find(known).map(|&name| name.to_owned())
    })
}

/// What the working tree is compared with.
#[derive(Clone, Copy, Debug)]
pub enum Against<'a> {
    Head,
    /// Where its branch left the default one.
    Branch,
    /// A conversation's checkpoint, which holds the files git does not know too.
    Tree(&'a str),
}

pub fn diff(root: &Path, against: Against<'_>) -> Option<Diff> {
    let mut diff = Diff::default();
    let mut now = None;
    match against {
        Against::Branch => {
            diff.base = default_branch(root)?;
            diff.target = line(&["merge-base", &diff.base, "HEAD"], root)?;
        }
        Against::Head => {
            let head = line(&["rev-parse", "--verify", "--quiet", "HEAD"], root);
            diff.target = head.unwrap_or_else(|| EMPTY_TREE.to_owned());
        }
        Against::Tree(tree) => {
            tree.clone_into(&mut diff.target);
            now = Some(checkpoints::snapshot(root)?);
        }
    }
    let mut args = vec!["diff", "--no-color", "--no-ext-diff", "--no-textconv", "-M"];
    args.extend([
        "--src-prefix=a/",
        "--dst-prefix=b/",
        "--unified=3",
        &diff.target,
    ]);
    args.extend(now.as_deref());
    let patch = run(&args, root)?;
    if patch.len() > LARGEST {
        diff.too_large = true;
        return Some(diff);
    }
    diff.patch = patch;
    if now.is_none() {
        diff.untracked = untracked(root);
    }
    Some(diff)
}

/// The bytes of a file as it is, or as it was at `target`.
pub fn version(root: &Path, path: &str, target: Option<&str>) -> Option<Vec<u8>> {
    if let Some(target) = target {
        return run(&["show", &format!("{target}:{path}")], root);
    }
    let file = root.join(path).canonicalize().ok()?;
    let inside = file.starts_with(root.canonicalize().ok()?);
    fs::read(inside.then_some(file)?).ok()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A repository of two files, one changed since its commit, with an untracked one.
    pub fn repository(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("lilo-git-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src")).unwrap();
        let root = root.canonicalize().unwrap();
        fs::write(root.join("src/one.txt"), "one\ntwo\nthree\n").unwrap();
        fs::write(root.join("two.txt"), "kept\n").unwrap();
        let author = ["-c", "user.name=Test", "-c", "user.email=test@example.com"];
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["add", "."],
            &[
                &author[..],
                &["-c", "commit.gpgsign=false", "commit", "-qm", "first"],
            ]
            .concat(),
        ] {
            run(args, &root).unwrap();
        }
        fs::write(root.join("src/one.txt"), "one\n2\n3\nfour\n").unwrap();
        fs::write(root.join("new.txt"), "a\nb").unwrap();
        root
    }

    #[test]
    fn a_repository_tells_its_branch_and_its_changes() {
        let root = repository("changes");
        let inside = root.join("src");
        assert_eq!(super::root(&inside), Some(&*root));
        assert_eq!(branch(&root).as_deref(), Some("main"));
        assert_eq!(count(&root), Some((5, 2)));
        let diff = diff(&root, Against::Head).unwrap();
        assert!(String::from_utf8_lossy(&diff.patch).contains("+four"));
        assert_eq!(
            diff.untracked,
            [("new.txt".to_owned(), Some(b"a\nb".to_vec()))]
        );
        let old = version(&root, "src/one.txt", Some(&diff.target));
        assert_eq!(old.as_deref(), Some(&b"one\ntwo\nthree\n"[..]));
        assert_eq!(version(&root, "../../etc/hosts", None), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_worktree_is_of_its_main_project_and_compares_with_its_branch() {
        let root = repository("worktree");
        let linked = root.with_extension("linked");
        let path = linked.to_str().unwrap();
        run(&["worktree", "add", "-q", "-b", "topic", path], &root).unwrap();
        assert_eq!(branch(&linked).as_deref(), Some("topic"));
        assert_eq!(project(&linked), root);
        assert_eq!(worktrees(&linked).len(), 2);
        fs::write(linked.join("two.txt"), "other\n").unwrap();
        let diff = diff(&linked, Against::Branch).unwrap();
        assert_eq!(diff.base, "main");
        assert!(String::from_utf8_lossy(&diff.patch).contains("+other"));
        for dir in [linked, root] {
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn a_folder_outside_a_repository_has_no_changes() {
        let dir = std::env::temp_dir().join(format!("lilo-git-none-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(count(&dir), None);
        fs::remove_dir_all(dir).unwrap();
    }
}
