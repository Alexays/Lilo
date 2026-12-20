//! Another Lilo's folder copied into this one before any of its stores opens: how a Nightly takes the installed Lilo's
//! spaces, tabs, bookmarks, history, settings and extensions. The source is only ever read, never opened by a store or
//! SQLite; this build's own readers then open the copies, in whatever older format they hold, legacy databases included.
//! Engine session data stays with the source profile.

use std::io;
use std::path::{Path, PathBuf};

use lilo_store::settings::Settings;
use lilo_store::sqlite::Db;
use stitch_sdk::json::{self, Value};

/// Marks a folder that took a copy: `lilo.copyIn` copies nothing more until `lilo.copyInAgain` removes it.
const MARKER: &str = "copied-from-lilo";

pub(super) fn run(action: &str, payload: &Value<'_>, out: &mut Vec<u8>) -> io::Result<()> {
    let path = |key: &str| {
        payload
            .get(key)
            .and_then(Value::as_str)
            .map(|path| PathBuf::from(path.trim_end_matches('/')))
            .filter(|path| path.is_absolute())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, format!("missing {key}")))
    };
    let target = path("target")?;
    if action == "lilo.copyInAgain" {
        out.extend_from_slice(b"{}");
        return remove(&target.join(MARKER));
    }
    copy_in(&path("source")?, &target, out)
}

fn copy_in(source: &Path, target: &Path, out: &mut Vec<u8>) -> io::Result<()> {
    if target.join(MARKER).exists() {
        out.extend_from_slice(br#"{"skipped":true}"#);
        return Ok(());
    }
    let canonical = source.canonicalize().ok();
    if canonical.is_some() && canonical == target.canonicalize().ok() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "source is the target",
        ));
    }
    std::fs::create_dir_all(target)?;
    std::fs::write(target.join(MARKER), b"")?;
    if !source.is_dir() {
        out.extend_from_slice(br#"{"found":false}"#);
        return Ok(());
    }
    // The stores at the root; the agent's socket, conversations and terminals stay.
    replace_files(source, target)?;
    let (mut profiles, mut extensions) = (0, 0);
    for entry in std::fs::read_dir(source.join("Profiles"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let id = entry.file_name().to_string_lossy().into_owned();
        if id.is_empty()
            || !id
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
            || !entry.file_type()?.is_dir()
        {
            continue;
        }
        let (from, to) = (entry.path(), target.join("Profiles").join(&id));
        replace_files(&from, &to)?;
        // The engine's session (cookies, caches) is left out: it is the source build's own.
        match std::fs::remove_dir_all(to.join("states")) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        copy_tree(&from.join("states"), &to.join("states"))?;
        extensions += copy_tree(&from.join("Extensions"), &to.join("Extensions"))?;
        profiles += 1;
    }
    // The extensions load from their copies here, whichever spelling of the source their path has.
    let mut prefixes = vec![source.to_path_buf()];
    prefixes.extend(canonical.filter(|path| path != source));
    let prefixes: Vec<String> = prefixes
        .iter()
        .map(|path| format!("{}/", path.to_string_lossy()))
        .collect();
    let to = format!("{}/", target.to_string_lossy());
    if target.join("state.log").exists() || target.join("state").exists() {
        repath_state(&Settings::open(target, "state")?.0, &prefixes, &to);
    }
    if target.join("global.db").exists() {
        repath_legacy(&Db::open(&target.join("global.db"), false)?, &prefixes, &to)?;
    }
    out.extend_from_slice(
        format!(r#"{{"found":true,"profiles":{profiles},"extensions":{extensions}}}"#).as_bytes(),
    );
    Ok(())
}

/// Replaces the files directly in `to` with those directly in `from`: folders, links and sockets are left out, and an
/// SQLite `-shm`, which SQLite makes again from its WAL.
fn replace_files(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(to)? {
        let entry = entry?;
        if entry.file_type()?.is_file() && entry.file_name() != MARKER {
            std::fs::remove_file(entry.path())?;
        }
    }
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if entry.file_type()?.is_file()
            && name != MARKER
            && name != "cookies-from-lilo"
            && !name.to_string_lossy().ends_with("-shm")
        {
            std::fs::copy(entry.path(), to.join(name))?;
        }
    }
    Ok(())
}

/// Copies the folder `from` into `to`, its files replacing those there; links are left out, so nothing outside `from`
/// is read. Replies how many entries `from` holds.
fn copy_tree(from: &Path, to: &Path) -> io::Result<usize> {
    let Ok(entries) = std::fs::read_dir(from) else {
        return Ok(0);
    };
    std::fs::create_dir_all(to)?;
    let mut count = 0;
    for entry in entries {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), target)?;
        } else {
            continue;
        }
        count += 1;
    }
    Ok(count)
}

/// The `<profile> extension <id>` entries of the app's state whose path is in the source.
fn repath_state(state: &Settings, prefixes: &[String], to: &str) {
    let mut moved = Vec::new();
    state.each(|key, value| {
        if !key.contains(" extension ") {
            return;
        }
        let Ok(parsed) = json::parse(value.as_bytes()) else {
            return;
        };
        let Some(path) = parsed.get("path").and_then(Value::as_str) else {
            return;
        };
        let Some(rest) = prefixes
            .iter()
            .find_map(|prefix| path.strip_prefix(prefix.as_str()))
        else {
            return;
        };
        let quoted = |text: &str| {
            let mut out = Vec::new();
            json::string(&mut out, text);
            String::from_utf8_lossy(&out).into_owned()
        };
        moved.push((
            key.to_owned(),
            value.replacen(&quoted(path), &quoted(&format!("{to}{rest}")), 1),
        ));
    });
    for (key, value) in moved {
        state.set(&key, Some(&value));
    }
}

/// The same in a legacy `global.db`'s installed extensions, which its move-in reads.
fn repath_legacy(db: &Db, prefixes: &[String], to: &str) -> io::Result<()> {
    if !db.has_table("installed_extensions")?
        || !db
            .columns("installed_extensions")?
            .iter()
            .any(|name| name == "path")
    {
        return Ok(());
    }
    let quote = |text: &str| format!("'{}'", text.replace('\'', "''"));
    for prefix in prefixes {
        let (from, to) = (quote(prefix), quote(to));
        db.exec(&format!(
            "UPDATE installed_extensions SET path = {to} || substr(path, length({from}) + 1)
             WHERE substr(path, 1, length({from})) = {from}"
        ))?;
    }
    Ok(())
}

fn remove(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::SystemTime;

    use super::*;
    use crate::handler::Core;
    use crate::handler::app::AppCore;

    fn call(handle: impl Fn(&[u8]) -> Vec<u8>, message: &str) -> String {
        String::from_utf8(handle(message.as_bytes())).unwrap()
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lilo-copy-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Every file under `dir` with its bytes and modification time.
    fn snapshot(dir: &Path, files: &mut BTreeMap<PathBuf, (Vec<u8>, SystemTime)>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                snapshot(&path, files);
            } else {
                let modified = entry.metadata().unwrap().modified().unwrap();
                files.insert(path.clone(), (std::fs::read(&path).unwrap(), modified));
            }
        }
    }

    const PROFILE: &str = "8B1C1D3E-0000-4000-8000-000000000002";
    const LEGACY: &str = "8B1C1D3E-0000-4000-8000-000000000003";
    const SPACE: &str = "8B1C1D3E-0000-4000-8000-0000000000AA";
    const PAGE: &str = r#"{"url":"https://a.example/","title":"A","visitCount":2,"lastVisitTime":1749996800500,"visits":[{"time":1749996800500}]}"#;

    /// A Lilo folder as an older build left it: its stores, an extension, the engine's session, and a profile still in
    /// a legacy database, held open so its rows are in the WAL, with a column and a table this build does not know.
    fn older_lilo(source: &Path) -> Db {
        let app = AppCore::open(source).unwrap();
        call(
            |message| app.handle(message),
            &format!(
                r#"{{"action":"createSpace","id":"{SPACE}","profileId":"{PROFILE}","payload":{{"name":"Work"}}}}"#
            ),
        );
        let extension = source.join("Profiles").join(PROFILE).join("Extensions/ext");
        std::fs::create_dir_all(&extension).unwrap();
        std::fs::write(extension.join("manifest.json"), b"{}").unwrap();
        drop(app);
        Settings::open(source, "state").unwrap().0.set(
            &format!("{PROFILE} extension ext"),
            Some(&format!(
                r#"{{"name":"Ext","path":"{}","enabled":true}}"#,
                extension.display()
            )),
        );
        Settings::open(source, "settings")
            .unwrap()
            .0
            .set("searchEngine", Some("duckduckgo"));
        let profile = source.join("Profiles").join(PROFILE);
        let core = Core::open(&profile, |_| {}).unwrap();
        call(
            |message| core.handle(message),
            &format!(r#"{{"action":"import","payload":{{"pages":[{PAGE}]}}}}"#),
        );
        drop(core);
        std::fs::create_dir_all(profile.join("Stitch")).unwrap();
        std::fs::write(profile.join("Stitch/Cookies"), b"session").unwrap();
        let legacy = source.join("Profiles").join(LEGACY);
        std::fs::create_dir_all(&legacy).unwrap();
        let db = Db::open(&legacy.join("lilo.db"), true).unwrap();
        db.exec(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE history (id TEXT PRIMARY KEY, url TEXT, title TEXT, visitCount INTEGER, lastVisitedAt DATETIME,
               openedFrom TEXT, host TEXT, laterColumn TEXT);
             INSERT INTO history VALUES ('p', 'https://b.example/', 'B', 1, '2025-06-15 14:13:20.500', NULL, 'b.example', 'x');
             CREATE TABLE laterTable (anything TEXT);",
        )
        .unwrap();
        db
    }

    #[test]
    fn an_older_lilo_is_copied_in_read_only_once_and_again_on_request() {
        let source = folder("source");
        let target = folder("target");
        let legacy = older_lilo(&source);
        let mut before = BTreeMap::new();
        std::fs::write(
            source
                .join("Profiles")
                .join(PROFILE)
                .join("cookies-from-lilo"),
            b"obsolete",
        )
        .unwrap();
        snapshot(&source, &mut before);
        assert!(before.keys().any(|path| path.ends_with("lilo.db-wal")));
        let copy = |action: &str| {
            let message = format!(
                r#"{{"action":"{action}","payload":{{"source":"{}/","target":"{}"}}}}"#,
                source.display(),
                target.display()
            );
            String::from_utf8(crate::handler::import(message.as_bytes())).unwrap()
        };
        assert_eq!(
            copy("lilo.copyIn"),
            r#"{"found":true,"profiles":2,"extensions":1}"#
        );
        assert_eq!(copy("lilo.copyIn"), r#"{"skipped":true}"#);
        let profile = target.join("Profiles").join(PROFILE);
        assert!(
            !profile.join("Stitch").exists(),
            "the engine's session stays"
        );
        assert!(!profile.join("cookies-from-lilo").exists());
        assert!(
            !target
                .join("Profiles")
                .join(LEGACY)
                .join("lilo.db-shm")
                .exists()
        );

        let read = || {
            let app = AppCore::open(&target).unwrap();
            let spaces = call(|message| app.handle(message), r#"{"action":"spaces.list"}"#);
            let state = call(|message| app.handle(message), r#"{"action":"state.list"}"#);
            let core = Core::open(&profile, |_| {}).unwrap();
            let page = call(
                |message| core.handle(message),
                r#"{"action":"entry","payload":{"url":"https://a.example/"}}"#,
            );
            let core = Core::open(&target.join("Profiles").join(LEGACY), |_| {}).unwrap();
            call(
                |message| core.handle(message),
                r#"{"action":"legacy.moveIn","payload":{"spaces":[]}}"#,
            );
            let moved = call(
                |message| core.handle(message),
                r#"{"action":"entry","payload":{"url":"https://b.example/"}}"#,
            );
            (spaces, state, page, moved)
        };
        let (spaces, state, page, moved) = read();
        assert!(spaces.contains(r#""name":"Work""#), "{spaces}");
        let copied = profile.join("Extensions/ext");
        assert!(
            state.contains(&format!(r#""path":"{}""#, copied.display())),
            "{state}"
        );
        assert!(copied.join("manifest.json").exists());
        assert!(page.contains(r#""visitCount":2"#), "{page}");
        assert!(moved.contains(r#""title":"B""#), "{moved}");
        let settings = Settings::open(&target, "settings").unwrap().0;
        assert!(settings.get("searchEngine", |value| value == Some("duckduckgo")));
        drop(settings);

        // Asked again: the copy replaces this folder's, and nothing doubles.
        assert_eq!(copy("lilo.copyInAgain"), "{}");
        assert!(copy("lilo.copyIn").starts_with(r#"{"found":true"#));
        assert_eq!(read(), (spaces, state, page, moved));

        let mut after = BTreeMap::new();
        snapshot(&source, &mut after);
        assert!(before == after, "the source never changes");
        let onto_itself = String::from_utf8(crate::handler::import(
            format!(
                r#"{{"action":"lilo.copyIn","payload":{{"source":"{0}","target":"{0}"}}}}"#,
                source.display()
            )
            .as_bytes(),
        ))
        .unwrap();
        assert!(onto_itself.starts_with(r#"{"error":"#), "{onto_itself}");
        drop(legacy);
        std::fs::remove_dir_all(source).unwrap();
        std::fs::remove_dir_all(target).unwrap();
    }
}
