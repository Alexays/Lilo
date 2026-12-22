//! Proves that lilo-app keeps all a Lilo folder holds: after a first open, a clean reopen, and a kill while it is used.
//! Alone, it checks a made-up folder. scripts/check-folder.sh has it check a copy of a real one, out of reach of the
//! network, the Keychain and the real folder; LILO_FOLDER_MAKE=<folder> only makes the made-up one, for that
//! script. It prints counts and digests, never what the folder holds.
mod folder;
#[path = "restore/probe.rs"]
#[allow(dead_code, reason = "the browser journey uses the rest")]
mod probe;

use folder::{
    census::{Census, KINDS},
    fixture,
    reasons::{self, Done},
    steps,
};
use lilo_app::Result;
use lilo_store::settings::Settings;
use std::{
    env, fs,
    hash::RandomState,
    io::{self, Write},
    net::TcpStream,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use stitch_sdk::{json, window::Secrets};

const WAIT: Duration = Duration::from_secs(12);
const RUN: Duration = Duration::from_mins(5);
const STEPS: [&str; 4] = ["open", "reopen", "kill", "recover"];

fn main() -> Result<()> {
    let path = |name| env::var_os(name).map(PathBuf::from);
    if let Some(root) = path("LILO_FOLDER_ROOT") {
        let report = path("LILO_FOLDER_REPORT").ok_or("no report")?;
        let step = env::var_os("LILO_FOLDER_STEP").unwrap_or_default();
        return steps::run(&root, &report, step == "kill", step == "recover");
    }
    if let Some(copy) = path("LILO_FOLDER_COPY") {
        let real = path("LILO_FOLDER_REAL").ok_or("LILO_FOLDER_REAL names the folder copied")?;
        isolated(&real, &copy)?;
        let moved = repoint(&copy, &real)?;
        writeln!(
            io::stdout(),
            "{moved} extension records re-pointed to the copy"
        )?;
        return check(&copy, true);
    }
    if let Some(made) = path("LILO_FOLDER_MAKE") {
        return fixture::create(&made);
    }
    let run = env::temp_dir().join(format!("lilo-folder-{}", std::process::id()));
    fs::create_dir(&run)?;
    let root = run.join("Lilo-Copy");
    fixture::create(&root)?;
    let checked = Census::take(&root, &run.join("census"))
        .and_then(|census| Ok(reasons::catches(&census)?))
        .and_then(|()| check(&root, false));
    fs::remove_dir_all(run)?;
    checked
}

/// Refuses to go on unless the system itself keeps the run away from all that is the user's.
fn isolated(real: &Path, copy: &Path) -> Result<()> {
    let refused = io::ErrorKind::PermissionDenied;
    let home = env::home_dir().ok_or("no home")?;
    let remote = TcpStream::connect_timeout(&"192.0.2.1:9".parse()?, Duration::from_secs(1));
    for (held, what) in [
        (
            fs::read_dir(real).is_err_and(|e| e.kind() == refused),
            "the real folder",
        ),
        (remote.is_err_and(|e| e.kind() == refused), "the network"),
        (
            Secrets::read("lilo-folder-check", "nothing").is_err(),
            "the Keychain",
        ),
        (
            Command::new("/usr/bin/true")
                .status()
                .is_err_and(|e| e.kind() == refused),
            "other programs",
        ),
        (
            copy.parent().is_some_and(|run| home.starts_with(run)) && !copy.starts_with(real),
            "the home folder",
        ),
    ] {
        if !held {
            return Err(format!("not isolated from {what}: nothing was opened").into());
        }
        writeln!(io::stdout(), "isolated from {what}")?;
    }
    Ok(())
}

/// The records of extensions hold whole paths, which lead to the real folder.
fn repoint(copy: &Path, real: &Path) -> Result<usize> {
    let state = Settings::open(copy, "state")?.0;
    let (from, to) = (real.to_string_lossy(), copy.to_string_lossy());
    let mut moved = Vec::new();
    state.each(|key, value| {
        let next = value.replace(&*from, &to);
        let next = next.replace(&from.replace('/', "\\/"), &to.replace('/', "\\/"));
        if next != value {
            moved.push((key.to_owned(), next));
        }
    });
    for (key, value) in &moved {
        state.set(key, Some(value));
    }
    drop(state);
    lilo_store::drain();
    Ok(moved.len())
}

fn start(root: &Path, step: &str, report: &Path, quiet: bool) -> Result<Child> {
    let output = || {
        if quiet {
            Stdio::null()
        } else {
            Stdio::inherit()
        }
    };
    let home = root.with_file_name("home");
    fs::create_dir_all(&home)?;
    let _ = fs::remove_file(report);
    Ok(Command::new(env::current_exe()?)
        .env("LILO_FOLDER_ROOT", root)
        .env("LILO_FOLDER_REPORT", report)
        .env("LILO_FOLDER_STEP", step)
        .env("HOME", home)
        .stdout(output())
        .stderr(output())
        .spawn()?)
}

fn lines(report: &Path, name: &str) -> Vec<String> {
    let text = fs::read_to_string(report).unwrap_or_default();
    let of = |line: &str| Some(line.strip_prefix(name)?.strip_prefix(' ')?.to_owned());
    text.lines().filter_map(of).collect()
}

fn sum(report: &Path, name: &str) -> usize {
    let lines = lines(report, name);
    lines.iter().filter_map(|n| n.parse::<usize>().ok()).sum()
}

/// Runs a step to its end, or to the kill.
fn step(root: &Path, step: &str, report: &Path, quiet: bool) -> Result<()> {
    let mut child = start(root, step, report, quiet)?;
    let since = Instant::now();
    let failed = loop {
        if let Some(status) = child.try_wait()? {
            break !status.success() || step == "kill";
        }
        if step == "kill" && !lines(report, "kept").is_empty() {
            std::thread::sleep(Duration::from_millis(250));
            child.kill()?;
            child.wait()?;
            break false;
        }
        if since.elapsed() > RUN {
            child.kill()?;
            child.wait()?;
            break true;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    if failed {
        let at = [lines(report, "panic"), lines(report, "stuck")].concat();
        let at = at.join(", ");
        return Err(format!("the step {step} did not end well {at}").into());
    }
    Ok(())
}

fn cookies(root: &Path) -> Vec<u64> {
    let profiles = fs::read_dir(root.join("Profiles")).into_iter().flatten();
    let size = |entry: fs::DirEntry| fs::metadata(entry.path().join("Stitch/cookies")).ok();
    let sizes = profiles.flatten().filter_map(size);
    sizes.map(|file| file.len()).collect()
}

fn check(root: &Path, quiet: bool) -> Result<()> {
    let mut out = io::stdout();
    let (scratch, report) = (root.with_file_name("census"), root.with_file_name("report"));
    let salt = RandomState::new();
    let signed_in = cookies(root);
    let before = Census::take(root, &scratch)?;
    let mut done = Done::default();
    let mut taken = Vec::new();
    let mut unexplained = 0;
    let mut told = Vec::new();
    for name in STEPS {
        step(root, name, &report, quiet)?;
        done.origins.extend(lines(&report, "origin"));
        done.shown.extend(lines(&report, "shown"));
        let after = Census::take(root, &scratch)?;
        for kept in lines(&report, "kept") {
            if !after.rows("tabs").contains_key(&kept) {
                unexplained += 1;
                told.push(format!("{name}: a tab saved before the kill is lost"));
            }
        }
        for tab in lines(&report, "stack") {
            if !after.rows("tab histories").contains_key(&tab) {
                unexplained += 1;
                told.push(format!(
                    "{name}: quitting during a load lost the tab's history"
                ));
            }
        }
        if name != "kill" {
            told.push(format!(
                "{name}: {} spaces shown, {} of {} enabled extensions run, {} alerts, {} for the agents' socket",
                sum(&report, "spaces"),
                sum(&report, "loaded"),
                sum(&report, "enabled"),
                sum(&report, "alerts"),
                sum(&report, "deep"),
            ));
        }
        for ((kind, what, why), count) in reasons::compare(&before, &after, &done) {
            unexplained += usize::from(why.is_none()) * count;
            let why = why.unwrap_or("UNEXPLAINED");
            told.push(format!("{name}: {kind}, {count} {what}: {why}"));
        }
        taken.push(after);
    }

    write!(out, "{:<16}", "kind")?;
    for name in ["before"].into_iter().chain(STEPS) {
        write!(out, " {name:<24}")?;
    }
    writeln!(out)?;
    for kind in KINDS {
        write!(out, "{kind:<16}")?;
        for census in [&before].into_iter().chain(&taken) {
            let count = census.rows(kind).len();
            write!(out, " {count:>6} {:016x} ", census.digest(kind, &salt))?;
        }
        writeln!(out)?;
    }
    for line in told {
        writeln!(out, "{line}")?;
    }
    writeln!(
        out,
        "apart, not carried over: the cookie files, {signed_in:?} bytes before, {:?} after",
        cookies(root)
    )?;
    if unexplained > 0 {
        return Err(format!("{unexplained} differences are not explained").into());
    }
    writeln!(out, "nothing is lost")?;
    Ok(())
}
