//! Another Lilo's folder copied into this one before any of its stores opens: how a Nightly takes the installed Lilo's
//! spaces, tabs, bookmarks, history, settings and extensions. The source is only ever read, never opened by a store or
//! SQLite; this build's own readers then open the copies, in whatever older format they hold, legacy databases included.
//! Each profile's website cookies come from the source's WebKit store once that profile's engine session is made; its
//! site storage (local storage, databases, caches) is not imported.

use std::ffi::OsString;
use std::io;
use std::io::Read;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use lilo_store::import::Cookie;
use lilo_store::import::safari;

use lilo_store::settings::Settings;
use lilo_store::sqlite::Db;
use stitch_sdk::json::{self, Value};

/// Marks a folder that took a copy: `lilo.copyIn` copies nothing more until `lilo.copyInAgain` removes it.
const MARKER: &str = "copied-from-lilo";

/// In a copied profile's folder, the path of the source's WebKit cookie file until the profile's session imports it.
const COOKIES: &str = "cookies-from-lilo";

/// The largest cookie file read: WebKit's stores hold a few megabytes at most.
const COOKIES_MAX: u64 = 64 << 20;

/// `lilo.copyIn {source, target, webkit?}`, `webkit` the folder of the source's WebKit stores by profile, and `lilo.copyInAgain {target}`, which replies `{}`, for `lilo_import`.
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
    copy_in(
        &path("source")?,
        &target,
        path("webkit").ok().as_deref(),
        out,
    )
}

/// Replies `{found, profiles, extensions, cookies}`, `cookies` the profiles with cookies to import, or `{skipped}` for
/// a folder that took a copy before.
fn copy_in(
    source: &Path,
    target: &Path,
    webkit: Option<&Path>,
    out: &mut Vec<u8>,
) -> io::Result<()> {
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
    let (mut profiles, mut extensions, mut cookies) = (0, 0, 0);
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
        // WebKit names a store's folder by its identifier in lowercase. A link is left out, as copy_tree leaves them.
        let file = webkit.map(|stores| {
            stores
                .join(id.to_ascii_lowercase())
                .join("Cookies/Cookies.binarycookies")
        });
        match file.filter(|file| std::fs::symlink_metadata(file).is_ok_and(|meta| meta.is_file())) {
            Some(file) => {
                std::fs::write(to.join(COOKIES), file.into_os_string().into_vec())?;
                cookies += 1;
            }
            None => remove(&to.join(COOKIES))?,
        }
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
        format!(
            r#"{{"found":true,"profiles":{profiles},"extensions":{extensions},"cookies":{cookies}}}"#
        )
        .as_bytes(),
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

/// Hands `import` the cookies a copy left for the profile folder `folder`, once: the pending file goes once they are
/// taken, or once the source proves unreadable, so a failed import tries again at the next session and a bad file
/// does not. Session cookies and those expired by `now` (seconds since 1970) are left out. The source is only read:
/// a regular file, not a link, at most `COOKIES_MAX` bytes. Replies how many cookies `import` took.
pub(crate) fn cookies_to_import(
    folder: &Path,
    now: f64,
    import: impl FnOnce(&[Cookie]) -> io::Result<()>,
) -> io::Result<usize> {
    let pending = folder.join(COOKIES);
    let source = match std::fs::read(&pending) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
        source => PathBuf::from(OsString::from_vec(source?)),
    };
    let read = || -> io::Result<Vec<Cookie>> {
        // macOS's O_NOFOLLOW | O_NONBLOCK: a link is refused, and a FIFO opens without blocking to be refused below.
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(0x0100 | 0x0004)
            .open(source)?;
        if !file.metadata()?.is_file() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "not a file"));
        }
        let mut bytes = Vec::new();
        file.take(COOKIES_MAX + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > COOKIES_MAX {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "cookie file too large",
            ));
        }
        safari::cookies(&bytes)
    };
    let mut cookies = match read() {
        Ok(cookies) => cookies,
        Err(error) => {
            remove(&pending)?;
            return Err(error);
        }
    };
    cookies.retain(|cookie| {
        cookie
            .expires
            .is_some_and(|expires| expires > now && expires.is_finite())
    });
    if !cookies.is_empty() {
        import(&cookies)?;
    }
    remove(&pending)?;
    Ok(cookies.len())
}

fn remove(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
#[allow(
    unsafe_code,
    reason = "mkfifo for the non-regular file regression test"
)]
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
        snapshot(&source, &mut before);
        assert!(before.keys().any(|path| path.ends_with("lilo.db-wal")));

        let webkit = folder("webkit");
        let store = webkit.join(PROFILE.to_ascii_lowercase()).join("Cookies");
        std::fs::create_dir_all(&store).unwrap();
        std::fs::write(
            store.join("Cookies.binarycookies"),
            binary_cookies(&[(".example.com", "sid", "v", 5, FUTURE)]),
        )
        .unwrap();
        snapshot(&webkit, &mut before);
        let copy = |action: &str| {
            let message = format!(
                r#"{{"action":"{action}","payload":{{"source":"{}/","target":"{}","webkit":"{}"}}}}"#,
                source.display(),
                target.display(),
                webkit.display()
            );
            String::from_utf8(crate::handler::import(message.as_bytes())).unwrap()
        };
        assert_eq!(
            copy("lilo.copyIn"),
            r#"{"found":true,"profiles":2,"extensions":1,"cookies":1}"#
        );
        assert_eq!(copy("lilo.copyIn"), r#"{"skipped":true}"#);
        let profile = target.join("Profiles").join(PROFILE);
        assert!(
            !profile.join("Stitch").exists(),
            "the engine's session stays"
        );
        assert!(!target.join("Profiles").join(LEGACY).join(COOKIES).exists());
        let mut imported = Vec::new();
        let taken = cookies_to_import(&profile, 0.0, |cookies| {
            imported.extend(
                cookies
                    .iter()
                    .map(|cookie| (cookie.name.clone(), cookie.value.clone())),
            );
            Ok(())
        });
        assert_eq!(taken.unwrap(), 1);
        assert_eq!(imported, [("sid".to_owned(), "v".to_owned())]);
        assert_eq!(
            cookies_to_import(&profile, 0.0, |_| panic!("once")).unwrap(),
            0
        );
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

        assert!(profile.join(COOKIES).exists(), "a copy again imports again");
        let mut after = BTreeMap::new();
        snapshot(&source, &mut after);
        snapshot(&webkit, &mut after);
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

    /// Seconds since 2001 of a date years ahead, and of one past.
    const FUTURE: f64 = 2_000_000_000.0;
    const PAST: f64 = 600_000_000.0;
    const NOW: f64 = 1_800_000_000.0;

    /// A one-page file in WebKit's `Cookies.binarycookies` layout: (domain, name, value, flags, expiry since 2001).
    fn binary_cookies(cookies: &[(&str, &str, &str, u32, f64)]) -> Vec<u8> {
        let mut records = Vec::new();
        let mut offsets = Vec::new();
        let first = u32::try_from(12 + cookies.len() * 4).unwrap();
        for &(domain, name, value, flags, expiry) in cookies {
            offsets.push(first + u32::try_from(records.len()).unwrap());
            let strings = [domain, name, "/", value];
            let mut at = 56u32;
            let mut words = [0u32; 10];
            words[2] = flags;
            for (index, text) in strings.iter().enumerate() {
                words[4 + index] = at;
                at += u32::try_from(text.len()).unwrap() + 1;
            }
            words[0] = at;
            for word in words {
                records.extend_from_slice(&word.to_le_bytes());
            }
            records.extend_from_slice(&expiry.to_le_bytes());
            records.extend_from_slice(&expiry.to_le_bytes());
            for text in strings {
                records.extend_from_slice(text.as_bytes());
                records.push(0);
            }
        }
        let mut page = vec![0, 0, 1, 0];
        page.extend_from_slice(&u32::try_from(cookies.len()).unwrap().to_le_bytes());
        for offset in offsets {
            page.extend_from_slice(&offset.to_le_bytes());
        }
        page.extend_from_slice(&[0; 4]);
        page.extend_from_slice(&records);
        let mut file = b"cook".to_vec();
        file.extend_from_slice(&1u32.to_be_bytes());
        file.extend_from_slice(&u32::try_from(page.len()).unwrap().to_be_bytes());
        file.extend_from_slice(&page);
        file
    }

    /// A profile folder whose pending import names a cookie file of `bytes`.
    fn pending(name: &str, bytes: &[u8]) -> PathBuf {
        let dir = folder(name);
        std::fs::write(dir.join("Cookies.binarycookies"), bytes).unwrap();
        std::fs::write(
            dir.join(COOKIES),
            dir.join("Cookies.binarycookies")
                .as_os_str()
                .as_encoded_bytes(),
        )
        .unwrap();
        dir
    }

    #[test]
    fn only_lasting_cookies_are_imported_with_their_flags() {
        let dir = pending(
            "cookies",
            &binary_cookies(&[
                (".example.com", "domain", "1", 1, FUTURE),
                ("www.example.com", "host", "2", 4, FUTURE),
                ("example.com", "session", "3", 0, 0.0),
                ("example.com", "expired", "4", 0, PAST),
            ]),
        );
        let failed = cookies_to_import(&dir, NOW, |_| Err(io::Error::other("engine")));
        assert!(failed.is_err());
        assert!(dir.join(COOKIES).exists(), "a failed import tries again");
        let mut cookies = Vec::new();
        cookies_to_import(&dir, NOW, |taken| {
            cookies.extend_from_slice(taken);
            Ok(())
        })
        .unwrap();
        let got: Vec<_> = cookies
            .iter()
            .map(|cookie| {
                (
                    &*cookie.domain,
                    &*cookie.name,
                    cookie.secure,
                    cookie.http_only,
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                (".example.com", "domain", true, false),
                ("www.example.com", "host", false, true)
            ]
        );
        assert_eq!(cookies[0].expires, Some(FUTURE + 978_307_200.0));
        assert!(!dir.join(COOKIES).exists());
        assert!(
            dir.join("Cookies.binarycookies").exists(),
            "the source stays"
        );
    }

    #[test]
    fn a_malformed_cookie_file_fails_once_and_never_panics() {
        let file = binary_cookies(&[
            (".example.com", "a", "1", 5, FUTURE),
            ("example.com", "b", "2", 0, FUTURE),
        ]);
        let dir = pending("malformed", &file);
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for round in 0..3000 {
            #[expect(clippy::cast_possible_truncation, reason = "random bytes and indexes")]
            let bytes: Vec<u8> = match round % 3 {
                0 => file[..next() as usize % file.len()].to_vec(),
                1 => (0..next() % 512).map(|_| next() as u8).collect(),
                _ => {
                    let mut bytes = file.clone();
                    for _ in 0..=next() % 8 {
                        let at = next() as usize % bytes.len();
                        bytes[at] = next() as u8;
                    }
                    bytes
                }
            };
            std::fs::write(dir.join("Cookies.binarycookies"), &bytes).unwrap();
            std::fs::write(
                dir.join(COOKIES),
                dir.join("Cookies.binarycookies")
                    .as_os_str()
                    .as_encoded_bytes(),
            )
            .unwrap();
            let _ = cookies_to_import(&dir, NOW, |_| Ok(()));
            assert!(
                !dir.join(COOKIES).exists(),
                "a file read is never read again"
            );
        }
        // Every one fails though the link names a good file.
        std::fs::write(dir.join("Cookies.binarycookies"), &file).unwrap();
        for source in ["gone", "link", "fifo"] {
            let _ = std::fs::remove_file(dir.join("link"));
            std::os::unix::fs::symlink(dir.join("Cookies.binarycookies"), dir.join("link"))
                .unwrap();
            let fifo =
                std::ffi::CString::new(dir.join("fifo").as_os_str().as_encoded_bytes()).unwrap();
            // SAFETY: a valid C path.
            unsafe { mkfifo(fifo.as_ptr(), 0o600) };
            std::fs::write(
                dir.join(COOKIES),
                dir.join(source).as_os_str().as_encoded_bytes(),
            )
            .unwrap();
            assert!(
                cookies_to_import(&dir, NOW, |_| Ok(())).is_err(),
                "{source}"
            );
            assert_eq!(cookies_to_import(&dir, NOW, |_| Ok(())).unwrap(), 0);
        }
    }

    unsafe extern "C" {
        fn mkfifo(path: *const std::ffi::c_char, mode: u16) -> i32;
    }
}
