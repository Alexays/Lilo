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
    released, steps,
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
use stitch_sdk::{
    json::{self, Value},
    window::Secrets,
};

const WAIT: Duration = Duration::from_secs(12);
const RUN: Duration = Duration::from_mins(5);
const STEPS: [&str; 4] = ["open", "reopen", "kill", "recover"];

fn main() -> Result<()> {
    let path = |name| env::var_os(name).map(PathBuf::from);
    if let Some(root) = path("LILO_FOLDER_ROOT") {
        let report = path("LILO_FOLDER_REPORT").ok_or("no report")?;
        let step = env::var_os("LILO_FOLDER_STEP").unwrap_or_default();
        if step == "take" {
            return steps::take_over(&root);
        }
        return steps::run(&root, &report, &step.to_string_lossy());
    }
    // Without them no page loads, and what a page would lose goes unseen.
    if !path("LILO_HELPERS").is_some_and(|dir| dir.join("stitch-helper").is_file()) {
        return Err("LILO_HELPERS does not hold Stitch's programs".into());
    }
    if let Some(copy) = path("LILO_FOLDER_COPY") {
        let real = path("LILO_FOLDER_REAL").ok_or("LILO_FOLDER_REAL names the folder copied")?;
        isolated(&real, &copy)?;
        let moved = repoint(&copy, &real)?;
        writeln!(
            io::stdout(),
            "{moved} extension records re-pointed to the copy"
        )?;
        if copy.join("global.db").exists() {
            return Err(
                "a folder of 0.21.0: open it first, the check counts lilo-core's stores".into(),
            );
        }
        // They are sealed under a key of the Keychain, which the run is kept from. WebKit's own stand in for them.
        let sealed = files(&copy)
            .into_iter()
            .filter(|file| fs::remove_file(file).is_ok())
            .count();
        writeln!(
            io::stdout(),
            "{sealed} profiles have sign-ins in Stitch already, which Lilo opens with its key and this check cannot"
        )?;
        let (mut areas, mut items, since) = (0, 0, Instant::now());
        for store in fs::read_dir(steps::webkit(&copy).join("WebsiteDataStore"))
            .into_iter()
            .flatten()
        {
            lilo_store::import::webkit::local_storage(&store?.path(), |area| {
                areas += 1;
                items += area.items.len();
            });
        }
        writeln!(
            io::stdout(),
            "localStorage of WebKit: {areas} areas, {items} items read in {} ms",
            since.elapsed().as_millis()
        )?;
        let mut before = Census::take(&copy, &copy.with_file_name("census"))?;
        before.webkit_cookies(&steps::webkit(&copy));
        before.webkit_extensions(&steps::webkit(&copy))?;
        let still = storage_of_still_extensions(&copy, &before)?;
        writeln!(
            io::stdout(),
            "extension storage: all {still} items the same while no extension runs code"
        )?;
        return check(&copy, &before, true);
    }
    if let Some(made) = path("LILO_FOLDER_MAKE") {
        return fixture::create(&made, fixture::now()?, false);
    }
    let run = env::temp_dir().join(format!("lilo-folder-{}", std::process::id()));
    fs::create_dir(&run)?;
    let root = run.join("Lilo-Copy");
    let checked = both(&run, &root);
    fs::remove_dir_all(run)?;
    checked
}

/// Checks a made-up folder of this Lilo, then the same data as Lilo 0.21.0 keeps it.
fn both(run: &Path, root: &Path) -> Result<()> {
    let mut out = io::stdout();
    let scratch = run.join("census");
    let now = fixture::now()?;
    fixture::create(root, now, false)?;
    let mut before = Census::take(root, &scratch)?;
    before.webkit_cookies(&steps::webkit(root));
    before.webkit_extensions(&steps::webkit(root))?;
    reasons::catches(&before)?;
    writeln!(out, "a folder of this Lilo")?;
    check(root, &before, false)?;

    fs::remove_dir_all(root)?;
    fixture::create(root, now, true)?;
    let mut before = Census::take(root, &scratch)?;
    before.webkit_cookies(&steps::webkit(root));
    before.webkit_extensions(&steps::webkit(root))?;
    released::release(root, now)?;
    writeln!(out, "\na folder of Lilo 0.21.0")?;
    let kills = interrupted(run, root, &before)?;
    writeln!(
        out,
        "taken over whole after a kill at each of {kills} moments"
    )?;
    // The copies 0.21.0 changed stay, with all that is known of them, until the store can be reached.
    step(root, "offline", &run.join("report"), false)?;
    for profile in fs::read_dir(root.join("Profiles"))? {
        let copy = profile?.path().join("Extensions").join(fixture::NOTES);
        if !copy.join("_lilo").exists() {
            return Err("an extension went while the store was out of reach".into());
        }
    }
    if Census::take(root, &scratch)?.rows("extensions") != before.rows("extensions") {
        return Err("the record of an extension changed while the store was out of reach".into());
    }
    // Killed with the cookies brought in but not on disk yet: the open that follows has to bring them all again.
    step(root, "cut", &run.join("report"), false)?;
    if !files(root).is_empty() {
        return Err("the kill came after the cookies were on disk".into());
    }
    // An extension's storage is on disk at once. Without its file, the launch is one killed just before that.
    for profile in fs::read_dir(root.join("Profiles"))? {
        let kept = profile?
            .path()
            .join("Stitch/extensions")
            .join(fixture::NOTES);
        fs::remove_file(kept.join("storage-local.v2.json"))?;
    }
    check(root, &before, false)
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let to = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &to)?;
        } else {
            fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}

/// Opens a throwaway copy whose extensions have no code left, so that only Lilo and the engine can change what they
/// stored. Returns how many items they have.
fn storage_of_still_extensions(root: &Path, before: &Census) -> Result<usize> {
    // The records of the extensions name the folder, so the copy takes its place.
    let kept = root.with_file_name("kept");
    fs::rename(root, &kept)?;
    copy(&kept, root)?;
    for profile in fs::read_dir(root.join("Profiles"))? {
        let folder = profile?.path().join("Extensions");
        for extension in fs::read_dir(folder).into_iter().flatten() {
            let file = extension?.path().join("manifest.json");
            let text = fs::read(&file)?;
            let Value::Object(mut fields) = json::parse(&text)? else {
                return Err("a manifest is no object".into());
            };
            let named = ["manifest_version", "name", "version", "key", "permissions"];
            fields.retain(|(name, _)| named.contains(&&**name) || name == "default_locale");
            fs::write(&file, Value::Object(fields).to_string())?;
        }
    }
    step(root, "open", &root.with_file_name("report"), true)?;
    let after = Census::take(root, &root.with_file_name("census"))?;
    let (had, has) = (
        before.rows("extension storage"),
        after.rows("extension storage"),
    );
    let same = had.iter().filter(|(key, row)| has.get(*key) == Some(row));
    let same = same.count();
    if same != had.len() || has.len() != had.len() {
        let (had, has) = (had.len(), has.len());
        return Err(format!("extension storage: {had} items, {has} after, {same} the same").into());
    }
    fs::remove_dir_all(root)?;
    fs::rename(&kept, root)?;
    Ok(same)
}

/// Kills the take-over of a fresh copy a little later each time, until one ends by itself. The next must complete each,
/// with nothing lost and nothing twice. Returns how many were killed.
fn interrupted(run: &Path, released: &Path, before: &Census) -> Result<usize> {
    let report = run.join("report");
    // The records of the extensions name the folder, so each copy takes its place.
    let kept = run.join("kept");
    fs::rename(released, &kept)?;
    let mut kills = 0;
    let mut partial = 0;
    loop {
        let _ = fs::remove_dir_all(released);
        copy(&kept, released)?;
        let mut child = start(released, "take", &report, false)?;
        std::thread::sleep(Duration::from_millis(kills as u64));
        let ended = child.try_wait()?;
        child.kill()?;
        child.wait()?;
        if ended.is_some_and(|status| !status.success()) {
            return Err("the take-over failed".into());
        }
        let whole = released::taken(released)?;
        partial += usize::from(!whole && released.join("settings.log").exists());
        if !start(released, "take", &report, false)?.wait()?.success() {
            return Err(format!("the take-over killed after {kills} ms does not complete").into());
        }
        if !released::taken(released)? {
            return Err("the take-over left databases".into());
        }
        let mut after = Census::take(released, &run.join("census"))?;
        // This step opens no session.
        for kind in [
            "cookies",
            "extension files",
            "extension storage",
            "extension data",
        ] {
            after.0.insert(kind, before.rows(kind).clone());
        }
        let found = reasons::compare(before, &after, &Done::default());
        if let Some((what, _)) = found.first_key_value() {
            let count = found.len();
            return Err(
                format!("killed after {kills} ms: {count} differences, first {what:?}").into(),
            );
        }
        if ended.is_some() {
            break;
        }
        kills += 1;
    }
    if partial == 0 {
        return Err("no kill fell in the middle of a take-over".into());
    }
    fs::remove_dir_all(released)?;
    fs::rename(&kept, released)?;
    Ok(kills)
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
        (
            env::var_os("LILO_FOLDER_WEBKIT")
                .is_some_and(|dir| fs::read_dir(dir).is_err_and(|e| e.kind() == refused)),
            "WebKit's stores",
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
    let killed = matches!(step, "kill" | "cut" | "offline");
    let failed = loop {
        if let Some(status) = child.try_wait()? {
            break !status.success() || killed;
        }
        let until = match step {
            "kill" => "kept",
            "cut" | "offline" => "waits",
            _ => "",
        };
        if killed && !lines(report, until).is_empty() {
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

/// The files Stitch keeps the cookies of each profile in.
fn files(root: &Path) -> Vec<PathBuf> {
    let profiles = fs::read_dir(root.join("Profiles")).into_iter().flatten();
    let files = profiles
        .flatten()
        .map(|entry| entry.path().join("Stitch/cookies"));
    files.filter(|file| file.exists()).collect()
}

fn check(root: &Path, before: &Census, quiet: bool) -> Result<()> {
    let mut out = io::stdout();
    let (scratch, report) = (root.with_file_name("census"), root.with_file_name("report"));
    let salt = RandomState::new();
    let mut done = Done::default();
    let mut taken = Vec::new();
    let mut unexplained = 0;
    let mut told = Vec::new();
    for name in STEPS {
        step(root, name, &report, quiet)?;
        done.origins.extend(lines(&report, "origin"));
        done.shown.extend(lines(&report, "shown"));
        let mut after = Census::take(root, &scratch)?;
        for told in lines(&report, "cookies") {
            let (profile, answer) = told.split_once(' ').ok_or("no cookies told")?;
            after.told_cookies(profile, answer)?;
        }
        for kept in lines(&report, "kept") {
            if !after.rows("tabs").contains_key(&kept) {
                unexplained += 1;
                told.push(format!("{name}: a tab saved before the kill is lost"));
            }
        }
        for tab in lines(&report, "stack") {
            let kept = after.rows("tab histories").get(&tab);
            if kept.is_none_or(|history| history["restores"] != "yes") {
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
        for ((kind, what, why), count) in reasons::compare(before, &after, &done) {
            // The made-up extension only reads.
            let why = why.filter(|_| quiet || kind != "extension storage");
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
        for census in [before].into_iter().chain(&taken) {
            let count = census.rows(kind).len();
            write!(out, " {count:>6} {:016x} ", census.digest(kind, &salt))?;
        }
        writeln!(out)?;
    }
    for line in told {
        writeln!(out, "{line}")?;
    }
    let restorable = |census: &Census| {
        let rows = census.rows("tab histories").values();
        rows.filter(|row| row["restores"] == "yes").count()
    };
    writeln!(
        out,
        "tab histories that can be restored: {} before, {:?} after",
        restorable(before),
        taken.iter().map(restorable).collect::<Vec<_>>()
    )?;
    let screens = fs::read_dir(root.join("Terminals")).into_iter().flatten();
    writeln!(
        out,
        "apart, kept but not shown: the screens of {} closed terminals, compressed in a way Stitch cannot read yet",
        screens
            .flatten()
            .filter(|entry| entry.path().extension().is_some_and(|e| e == "snapshot"))
            .count()
    )?;
    if unexplained > 0 {
        return Err(format!("{unexplained} differences are not explained").into());
    }
    writeln!(out, "nothing is lost")?;
    Ok(())
}
