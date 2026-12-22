//! The project's files at a point of a conversation, as a git tree written through an index of its own: files git does
//! not know included, ignored ones left out, neither the user's index nor their files touched to take it. Every call
//! blocks: none runs on the main thread.
use std::{
    env, fs,
    io::Read as _,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

/// Git's output, none when it fails or outlives `limit`.
pub fn git(folder: &Path, index: Option<&Path>, args: &[&str], limit: Duration) -> Option<Vec<u8>> {
    let mut command = Command::new("git");
    // The folder is the agent's to change: its configuration must not make git run a program.
    for set in [
        "core.quotePath=false",
        "core.fsmonitor=false",
        "core.untrackedCache=false",
    ] {
        command.args(["-c", set]);
    }
    let path = env::var("PATH").unwrap_or_default();
    command
        .args(args)
        .current_dir(folder)
        .env(
            "PATH",
            format!("/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:{path}"),
        )
        // Reading takes no lock, so it never fails a command the user runs meanwhile.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(index) = index {
        command.env("GIT_INDEX_FILE", index);
    }
    let mut child = command.spawn().ok()?;
    let mut out = child.stdout.take()?;
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = send.send(out.read_to_end(&mut bytes).is_ok().then_some(bytes));
    });
    let read = receive.recv_timeout(limit);
    if read.is_err() {
        let _ = child.kill();
    }
    let ended = child.wait().is_ok_and(|status| status.success());
    read.ok().flatten().filter(|_| ended)
}

const LIMIT: Duration = Duration::from_secs(10);

/// The root of the repository `folder` is in, found without running git.
pub fn root(folder: &Path) -> Option<&Path> {
    folder.ancestors().find(|at| at.join(".git").exists())
}

/// Where the repository at `root` keeps its HEAD and index: a linked worktree or a submodule names it in a file.
fn store(root: &Path) -> PathBuf {
    let own = root.join(".git");
    let link = fs::read_to_string(&own).unwrap_or_default();
    match link.strip_prefix("gitdir: ") {
        Some(link) => root.join(link.trim()),
        None => own,
    }
}

/// The branch checked out in the repository of `folder`, or its commit when it is on none.
pub fn branch(folder: &Path) -> Option<String> {
    let head = fs::read_to_string(store(root(folder)?).join("HEAD")).ok()?;
    let head = head.trim();
    let named = head.strip_prefix("ref: refs/heads/");
    Some(
        named
            .unwrap_or_else(|| head.get(..7).unwrap_or(head))
            .to_owned(),
    )
}

/// The main checkout of the repository of `folder`: every worktree is of one project.
pub fn project(folder: &Path) -> Option<PathBuf> {
    let root = root(folder)?;
    let own = store(root);
    let common = fs::read_to_string(own.join("commondir"));
    let common = common.map_or_else(|_| own.clone(), |common| own.join(common.trim()));
    let common = common.canonicalize().unwrap_or(common);
    // A submodule's store is inside its parent's, and is a project of its own.
    let main = common.file_name().is_some_and(|name| name == ".git");
    let main = common.parent().filter(|_| main).unwrap_or(root);
    Some(main.canonicalize().unwrap_or_else(|_| main.to_owned()))
}

/// Runs `work` with an index of its own, gone after.
fn with_index<T>(work: impl FnOnce(&Path) -> T) -> T {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let index = env::temp_dir().join(format!("lilo-checkpoint-{}-{number}", std::process::id()));
    let result = work(&index);
    let _ = fs::remove_file(&index);
    result
}

/// The tree of every file in the repository of `folder`, none outside of one.
pub fn snapshot(folder: &Path) -> Option<String> {
    let root = root(folder)?;
    with_index(|index| {
        // From the user's index, only the files changed since are read: never the whole project.
        let _ = fs::copy(store(root).join("index"), index);
        git(root, Some(index), &["add", "-A"], LIMIT)?;
        let tree = String::from_utf8(git(root, Some(index), &["write-tree"], LIMIT)?).ok()?;
        Some(tree.trim().to_owned())
    })
}

/// Puts every file back as it was in `tree`, and removes those made since.
pub fn restore(tree: &str, folder: &Path) -> bool {
    let (Some(root), Some(current)) = (root(folder), snapshot(folder)) else {
        return false;
    };
    let made = [
        "diff",
        "--name-only",
        "-z",
        "--diff-filter=A",
        tree,
        &current,
    ];
    let made = git(root, None, &made, LIMIT).unwrap_or_default();
    for path in made
        .split(|&byte| byte == 0)
        .filter(|path| !path.is_empty())
    {
        if let Ok(path) = std::str::from_utf8(path) {
            let _ = fs::remove_file(root.join(path));
        }
    }
    with_index(|index| {
        let put = |args: &[&str]| git(root, Some(index), args, LIMIT).is_some();
        put(&["read-tree", tree]) && put(&["checkout-index", "-a", "-f"])
    })
}

/// `path` with its `.` and `..` resolved, without following links.
pub fn plain(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            part => out.push(part),
        }
    }
    out
}

/// Puts one file of the project back as it was in `tree`, or removes it when it did not exist then.
pub fn restore_file(path: &str, tree: &str, folder: &Path) -> bool {
    let Some(root) = root(folder) else {
        return false;
    };
    let file = plain(&folder.join(path));
    let inside = file.strip_prefix(root).ok().and_then(Path::to_str);
    let Some(inside) = inside.filter(|inside| !inside.is_empty()) else {
        return false;
    };
    // Only a listing that worked and is empty says the file did not exist: a failed git removes nothing.
    match git(root, None, &["ls-tree", tree, "--", inside], LIMIT) {
        None => false,
        Some(entry) if entry.is_empty() => fs::remove_file(&file).is_ok(),
        Some(_) => {
            let blob = format!("{tree}:{inside}");
            git(root, None, &["cat-file", "blob", &blob], LIMIT)
                .is_some_and(|content| fs::write(&file, content).is_ok())
        }
    }
}

/// Lines added and removed in the project since `tree`, files made since included.
pub fn count(tree: &str, folder: &Path) -> Option<(i64, i64)> {
    let (root, current) = (root(folder)?, snapshot(folder)?);
    let lines = git(root, None, &["diff", "--numstat", tree, &current], LIMIT)?;
    let mut total = (0, 0);
    for line in String::from_utf8_lossy(&lines).lines() {
        // A binary file has "-" for both: it changes no line.
        let mut counts = line.split('\t').map(|n| n.parse::<i64>().unwrap_or(0));
        total.0 += counts.next().unwrap_or(0);
        total.1 += counts.next().unwrap_or(0);
    }
    Some(total)
}

/// A worktree of the repository of `project` on a branch of its own, so that agents never edit each other's files.
pub fn add_worktree(project: &Path, folder: &Path, name: &str) -> Option<PathBuf> {
    let path = folder.join(name);
    let (branch, to) = (format!("lilo/{name}"), path.to_string_lossy());
    let add = ["worktree", "add", "-b", &branch, &to];
    if git(project, None, &add, Duration::from_mins(2)).is_some() {
        return Some(path);
    }
    // Forced twice: a checkout that failed midway leaves its worktree locked.
    let _ = git(
        project,
        None,
        &["worktree", "remove", "--force", "--force", &to],
        LIMIT,
    );
    let _ = fs::remove_dir_all(&path);
    let _ = git(project, None, &["worktree", "prune"], LIMIT);
    let _ = git(project, None, &["branch", "-D", &branch], LIMIT);
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::scratch::Scratch;

    #[test]
    fn a_checkpoint_brings_files_back_and_leaves_the_users_index() {
        let scratch = Scratch::new();
        let folder = scratch.0.canonicalize().unwrap();
        let run = |args: &[&str]| git(&folder, None, args, LIMIT).unwrap();
        run(&["init", "-q", "-b", "main"]);
        scratch.write("kept.txt", "one\n");
        scratch.write("sub/gone.txt", "two\n");
        run(&["add", "kept.txt"]);
        let staged = run(&["status", "--porcelain"]);
        let tree = snapshot(&folder.join("sub")).unwrap();
        assert_eq!(run(&["status", "--porcelain"]), staged);
        assert_eq!(branch(&folder).as_deref(), Some("main"));

        scratch.write("kept.txt", "one\nmore\n");
        scratch.write("made.txt", "three\n");
        fs::remove_file(folder.join("sub/gone.txt")).unwrap();
        assert_eq!(count(&tree, &folder), Some((2, 1)));
        assert!(!restore_file("../outside.txt", &tree, &folder));
        assert!(!restore_file("made.txt", "0000000", &folder));
        assert!(folder.join("made.txt").exists());
        assert!(restore_file("sub/../made.txt", &tree, &folder));
        assert!(!folder.join("made.txt").exists());
        assert!(restore_file("kept.txt", &tree, &folder));
        assert_eq!(scratch.read("kept.txt"), "one\n");

        scratch.write("made.txt", "three\n");
        assert!(restore(&tree, &folder));
        assert_eq!(scratch.read("sub/gone.txt"), "two\n");
        assert!(!folder.join("made.txt").exists());
        assert!(snapshot(Path::new("/")).is_none());
    }
}
