//! What completes a command typed after `>`: the shells' history, then the programs of the login shell's PATH.
use super::{session::User, theme};
use std::{
    collections::HashSet,
    fs,
    io::{Read as _, Seek as _, SeekFrom},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex, PoisonError, mpsc},
    thread,
    time::{Duration, Instant, SystemTime},
};

const SHOWN: usize = 8;
/// The end of a history file is all that is read of a long one.
const TAIL: u64 = 1 << 20;
const KEPT: usize = 5000;
const USUAL: &str =
    "/opt/homebrew/bin:/opt/homebrew/sbin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";

type Stamps = Vec<Option<SystemTime>>;

#[derive(Debug, Default)]
pub struct Completions {
    files: Vec<PathBuf>,
    shell: PathBuf,
    /// The newest first, each once.
    history: Vec<String>,
    history_at: Stamps,
    /// The folders of PATH once the shell told them, and when it is asked again if it did not.
    path: Arc<Mutex<Option<Vec<PathBuf>>>>,
    ask_at: Option<Instant>,
    programs: Vec<String>,
    programs_at: Stamps,
}

fn stamps(paths: &[PathBuf]) -> Stamps {
    let changed = |path: &PathBuf| fs::metadata(path).and_then(|meta| meta.modified()).ok();
    paths.iter().map(changed).collect()
}

/// The commands of a history file in its order, those of several lines left out. zsh writes some bytes as two, and can
/// put `: time:duration;` first.
fn commands(bytes: &[u8], zsh: bool) -> Vec<String> {
    let mut text = Vec::with_capacity(bytes.len());
    let mut coded = false;
    for &byte in bytes {
        if zsh && byte == 0x83 {
            coded = true;
        } else {
            text.push(if coded { byte ^ 0x20 } else { byte });
            coded = false;
        }
    }
    let mut commands = Vec::new();
    let mut inside = false;
    for line in text.split(|&byte| byte == b'\n') {
        let goes_on = line.last() == Some(&b'\\');
        let whole = !inside && !goes_on;
        inside = goes_on;
        let Some(line) = str::from_utf8(line).ok().filter(|_| whole) else {
            continue;
        };
        let dated = line.strip_prefix('#');
        if !zsh && dated.is_some_and(|date| date.bytes().all(|byte| byte.is_ascii_digit())) {
            continue;
        }
        let timed = line.strip_prefix(": ").filter(|_| zsh);
        let timed = timed.and_then(|line| line.split_once(';'));
        let command = timed.map_or(line, |(_, command)| command).trim();
        if !command.is_empty() {
            commands.push(command.to_owned());
        }
    }
    commands
}

/// The end of the file, from the first line that starts a command.
fn tail(path: &Path) -> Option<Vec<u8>> {
    let mut file = fs::File::open(path).ok()?;
    let from = file.metadata().ok()?.len().saturating_sub(TAIL);
    file.seek(SeekFrom::Start(from)).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    if from > 0 {
        let ends = |at: &usize| *at > 0 && bytes[*at] == b'\n' && bytes[at - 1] != b'\\';
        let start = (0..bytes.len()).find(ends).map_or(bytes.len(), |at| at + 1);
        bytes.drain(..start);
    }
    Some(bytes)
}

/// The PATH a login shell sets, where package managers add themselves. None when it takes too long to say.
fn login_path(shell: &Path) -> Option<String> {
    let mut command = Command::new(shell);
    command.args(["-l", "-c", r#"printf %s "$PATH""#]);
    command.stdin(Stdio::null()).stderr(Stdio::null());
    let mut child = command.stdout(Stdio::piped()).spawn().ok()?;
    let mut out = child.stdout.take()?;
    let (send, receive) = mpsc::channel();
    // What the user's profile leaves running can hold the pipe: one read has the whole answer.
    thread::spawn(move || {
        let mut bytes = vec![0; 64 * 1024];
        let len = out.read(&mut bytes).unwrap_or(0);
        let _ = send.send(String::from_utf8_lossy(&bytes[..len]).into_owned());
    });
    let path = receive.recv_timeout(Duration::from_secs(3)).ok();
    if path.is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
    path
}

/// The programs in `folders`, in order.
fn programs(folders: &[PathBuf]) -> Vec<String> {
    let mut names = HashSet::new();
    for entry in folders
        .iter()
        .filter_map(|folder| fs::read_dir(folder).ok())
        .flatten()
        .flatten()
    {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !name.starts_with('.') && entry.file_type().is_ok_and(|kind| !kind.is_dir()) {
            names.insert(name);
        }
    }
    let mut names: Vec<_> = names.into_iter().collect();
    names.sort_unstable();
    names
}

impl Completions {
    /// Those of the user's shells.
    pub fn new(user: &User) -> Self {
        let home = &user.home;
        let zsh = std::env::var_os("ZDOTDIR").filter(|_| *home == theme::home());
        let zsh = zsh.map_or_else(|| home.clone(), PathBuf::from);
        Self {
            files: vec![zsh.join(".zsh_history"), home.join(".bash_history")],
            shell: user.shell.clone(),
            ..Self::default()
        }
    }

    /// The commands that start with `query`, each with whether it comes from the history. The last ones run for none.
    pub fn find(&mut self, query: &str) -> Vec<(String, bool)> {
        self.read_history();
        let starts = |command: &&String| command.starts_with(query);
        let past = self.history.iter().filter(starts).take(SHOWN);
        let mut found: Vec<_> = past.map(|command| (command.clone(), true)).collect();
        if query.is_empty() || query.contains(' ') || found.len() == SHOWN {
            return found;
        }
        self.read_programs();
        let first = self.programs.partition_point(|name| name.as_str() < query);
        for name in self.programs[first..].iter().take_while(starts) {
            if found.len() == SHOWN {
                break;
            }
            if !found.iter().any(|(known, _)| known == name) {
                found.push((name.clone(), false));
            }
        }
        found
    }

    fn read_history(&mut self) {
        let now = stamps(&self.files);
        if now == self.history_at {
            return;
        }
        self.history_at = now;
        self.history.clear();
        let mut seen = HashSet::new();
        for file in &self.files {
            let zsh = file.ends_with(".zsh_history");
            let bytes = tail(file).unwrap_or_default();
            for command in commands(&bytes, zsh).into_iter().rev() {
                if self.history.len() < KEPT && seen.insert(command.clone()) {
                    self.history.push(command);
                }
            }
        }
    }

    fn read_programs(&mut self) {
        let path = self
            .path
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let Some(folders) = path else {
            // The history alone completes until the shell answers.
            if self.ask_at.is_none_or(|at| at <= Instant::now()) {
                self.ask_at = Some(Instant::now() + Duration::from_mins(1));
                self.ask_path();
            }
            return;
        };
        let now = stamps(&folders);
        if now != self.programs_at {
            self.programs_at = now;
            self.programs = programs(&folders);
        }
    }

    fn ask_path(&self) {
        let (told, shell) = (Arc::clone(&self.path), self.shell.clone());
        thread::spawn(move || {
            let Some(path) = login_path(&shell) else {
                return;
            };
            let own = std::env::var("PATH").unwrap_or_default();
            let mut seen = HashSet::new();
            let all = [&*path, &own, USUAL].join(":");
            let folders = all.split(':').filter(|folder| !folder.is_empty());
            let folders = folders.filter(|folder| seen.insert(*folder));
            let folders = folders.map(PathBuf::from).collect();
            *told.lock().unwrap_or_else(PoisonError::into_inner) = Some(folders);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_history_gives_whole_commands_as_typed() {
        let mut bytes = b": 1700000000:0;make test\nfor x in 1; do\\\necho $x\ndone\nls ".to_vec();
        // The second byte of an accented letter, as zsh writes it.
        bytes.extend([0xc3, 0x83, 0xa9 ^ 0x20, b'\n']);
        assert_eq!(commands(&bytes, true), ["make test", "done", "ls \u{e9}"]);
        assert_eq!(commands(b"#1700000000\ncargo run\n", false), ["cargo run"]);
    }

    #[test]
    fn the_history_completes_first_then_the_programs() {
        let dir = std::env::temp_dir().join(format!("lilo-complete-{}", std::process::id()));
        let bin = dir.join("bin");
        fs::create_dir_all(bin.join("makedir")).unwrap();
        for name in ["make", "makeinfo", ".hidden", "other"] {
            fs::write(bin.join(name), "").unwrap();
        }
        let history = dir.join(".zsh_history");
        fs::write(&history, "make test\nls\nmake test\nmake\n").unwrap();
        let mut completions = Completions {
            files: vec![history.clone()],
            path: Arc::new(Mutex::new(Some(vec![bin]))),
            ..Completions::default()
        };
        let found = |found: Vec<(String, bool)>| -> Vec<String> {
            let shown = |(command, past): (String, bool)| {
                if past { command } else { format!("+{command}") }
            };
            found.into_iter().map(shown).collect()
        };
        assert_eq!(
            found(completions.find("make")),
            ["make", "make test", "+makeinfo"]
        );
        assert_eq!(found(completions.find("make t")), ["make test"]);
        assert_eq!(found(completions.find("")), ["make", "make test", "ls"]);
        let long = format!("{}\nlast\n", "x".repeat(1 << 20));
        fs::write(&history, long).unwrap();
        completions.history_at.clear();
        assert_eq!(found(completions.find("")), ["last"]);
        fs::remove_dir_all(dir).unwrap();
    }
}
