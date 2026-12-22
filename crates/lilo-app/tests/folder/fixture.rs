//! A made-up folder laid out as an earlier version leaves it. Its pages are on a closed port of this machine.
use super::released::webkit_history;
use crate::Result;
use lilo_core::handler::tabs::format_id;
use lilo_store::{
    app::{App, IndexedSpace, Window},
    bookmarks::{BAR, Bookmarks},
    downloads::{Download, Downloads},
    favicons::{self, Favicons, Put},
    history::History,
    plist::REFERENCE_DATE,
    settings::Settings,
    sqlite::Db,
    tabs::{Field, Folder, Id, Insert, Layout, Section, SpaceProps, Tab, Tabs},
    zoom::Zoom,
};
use std::{fs, path::Path, time::SystemTime};

const HOST: &str = "http://127.0.0.1:9";
const HOUR: i64 = 3_600_000;
/// The id Chrome makes of the key its package is signed with, one made for it.
pub const NOTES: &str = "kciohkgbmmggjafnbkceijmgpkpgjhpi";
pub const NOTES_PACKAGE: &[u8] = include_bytes!("notes.crx");
pub const NOTES_KEY: &str = "MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAqU4PSVExS0u5cgEE4D2Z6lykskGDoyA4gLADWTcQuyJwwbNw/ih6+seNfYDz7OwoSS8CURLioY/5AojfgtWrTR7T89XLteHASNzQhJTh6YqdBR5hccneGMCMCJPPnXPDAKJIjswp/pa1KDzDvrFNnE3coSZRmOcOWysEl1zpOmm3avr8cDo0A3bu5QWf/X+FUf8ntmbgeViNYgQ8t+5AP4EKuKzY7sFto7NM3xEnfrota8cjhZB8GBC1qSpx++S5beSDU0Tyk3Tbu1SFU5KaCFfemcVPsDaWJngHRiWMMBityY1zCyMx5kvXRQlauQXCHvi/cBEVwoYPkbJOYLaQJwIDAQAB";

fn tab(name: &str, home: bool) -> Tab {
    let mut tab = Tab::default();
    let url = format!("{HOST}/{name}");
    tab.set(Field::Url, Some(&url));
    tab.set(Field::Title, Some(name));
    if home {
        tab.set(Field::HomeUrl, Some(&url));
        tab.set(Field::HomeTitle, Some(name));
    }
    tab
}

fn folder(name: &str, lock: Option<bool>) -> Folder {
    Folder {
        name: name.into(),
        color: "#336699".into(),
        collapsed: false,
        split: None,
        lock,
        agent_owned: false,
        unlocked: false,
        children: Vec::new(),
    }
}

fn profile(dir: &Path, spaces: &[&IndexedSpace], now: i64, released: bool) -> Result<()> {
    fs::create_dir_all(dir)?;
    let mut tabs = Tabs::open(dir, now)?;
    for space in spaces {
        let at = |n: Id| space.id * 1000 + n;
        tabs.put_space_props(space.id, space.props.clone());
        for (n, name, section) in [
            (1, "mail", Section::Pinned),
            (2, "calendar", Section::Pinned),
            (3, "library", Section::Bookmarked),
            (4, "draft", Section::Unpinned),
            (5, "forgotten", Section::Unpinned),
            (6, "closed", Section::Unpinned),
            (7, "left", Section::Unpinned),
            (8, "right", Section::Unpinned),
        ] {
            // The forgotten tab is due for the archive.
            let seen = if n == 5 { now - 48 * HOUR } else { now };
            let saved = section != Section::Unpinned;
            tabs.create_tab(space.id, at(n), tab(name, saved), section, Some(1), seen)?;
        }
        for (n, name, lock, parent) in [
            (20, "Trips", None, None),
            (21, "Autumn", None, Some(at(20))),
            (22, "Secret", Some(false), None),
            (23, "Both", None, None),
        ] {
            tabs.create_folder(space.id, at(n), folder(name, lock), Section::Pinned, parent)?;
        }
        for n in [8, 7] {
            tabs.move_item(at(n), Some(at(23)), Section::Pinned, Insert::Index(0), now)?;
        }
        tabs.edit_folder(at(23), |folder| {
            folder.split = Some(Layout::Split {
                vertical: false,
                ratio: 0.25,
                first: Box::new(Layout::Pane(at(7))),
                second: Box::new(Layout::Pane(at(8))),
            });
        })?;
        tabs.rename(at(2), Some("Agenda"))?;
        tabs.archive_tabs(space.id, &[at(6)], true, now - HOUR);
        tabs.activate(1, space.id, at(4), now)?;
        tabs.finish(now)?;
        let states = dir.join("states").join(format_id(space.id));
        fs::create_dir_all(&states)?;
        let page = |name: &str| [format!("{HOST}/{name}"), name.to_owned()];
        // Three pages as WebKit saved them, standing on the second.
        let saved = webkit_history(1, &[page("before"), page("mail"), page("after")]);
        fs::write(states.join(format_id(at(1))), saved)?;
        if !released {
            // Two pages as Stitch saves them, standing on the last.
            let mut stack = vec![1];
            stack.extend([1_u32, 2].map(u32::to_le_bytes).concat());
            for text in [page("before"), page("calendar")].iter().flatten() {
                stack.extend(u32::try_from(text.len())?.to_le_bytes());
                stack.extend(text.as_bytes());
            }
            fs::write(states.join(format_id(at(2))), stack)?;
        }
    }
    if !released {
        let id = spaces[0].id * 1000 + 9;
        let shut = tab("shut", false);
        tabs.create_tab(spaces[0].id, id, shut, Section::Unpinned, None, now)?;
        tabs.close(id, true, &[], now)?;
        tabs.finish(now)?;
        let data = dir.join("Stitch/extensions").join(NOTES);
        fs::create_dir_all(&data)?;
        fs::write(data.join("storage-local.json"), r#"{"note":"kept"}"#)?;
        // Of an extension that is gone.
        let gone = data.with_file_name("abcdefghijklmnopabcdefghijklmnop");
        fs::create_dir_all(&gone)?;
        fs::write(gone.join("alarms.json"), r#"{"alarm":1}"#)?;
        // One database of a site, which only its folder's name shows.
        fs::create_dir_all(dir.join("Stitch/indexed-db/00112233445566778899aabbccddeeff"))?;
    }
    drop(tabs);

    let mut history = History::open(dir)?;
    for n in 0..60 {
        let url = format!("{HOST}/article-{}", n % 45);
        let title = format!("Article {}", n % 45);
        history.record_visit(&url, &title, None, now - (60 - n) * HOUR)?;
    }
    drop(history);
    let mut bookmarks = Bookmarks::open(dir, now)?;
    let recipes = bookmarks.create(BAR, None, "Recipes", None, now)?;
    let soup = format!("{HOST}/soup");
    bookmarks.create(recipes, None, "Soup", Some(&soup), now)?;
    drop(bookmarks);
    #[expect(clippy::cast_precision_loss, reason = "a date in ms")]
    let started = (now - HOUR) as f64 / 1000.;
    let mut downloads = Downloads::open(dir, started)?;
    for (name, state) in [("report.pdf", "complete"), ("disk.zip", "inProgress")] {
        downloads.insert(Download {
            id: 0,
            url: format!("{HOST}/{name}"),
            filename: name.into(),
            destination: format!("/nowhere/{name}"),
            received: 10,
            total: 100,
            state: state.into(),
            started,
            error: None,
            resume: None,
            ended: None,
            mime: None,
            missing: false,
            source: "stitch".into(),
        });
    }
    drop(downloads);
    let icon = Put {
        data_url: "data:image/png;base64,iVBORw0KGgo=",
        color: "#112233",
        icon_url: "",
        checked: now,
    };
    Favicons::open(dir)?.put(&favicons::key(None, "127.0.0.1:9"), &icon)?;
    Zoom::open(dir)?.set("reader.example", Some(1.25));
    let permissions = Settings::open(dir, "permissions")?.0;
    permissions.set("geolocation https://maps.example", Some("allow 1"));
    let extensions = Settings::open(dir, "extension-settings")?.0;
    extensions.set(&format!("{NOTES} pinned"), Some("true"));
    Ok(())
}

/// Whole seconds, which every format of a date holds exactly.
pub fn now() -> Result<i64> {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?;
    Ok(i64::try_from(now.as_secs())? * 1000)
}

/// With `released`, less what Lilo 0.21.0 did not keep in its folder: the tabs closed, and what WebKit held.
/// Cookies WebKit wrote for made-up sites, good for a year, but for one that ends with the session and one expired.
fn webkit_cookies(now: i64) -> Result<Vec<u8>> {
    let mut file = include_bytes!("webkit.binarycookies").to_vec();
    let word = |file: &[u8], at: usize| -> Result<usize> {
        Ok(u32::from_le_bytes(file[at..at + 4].try_into()?) as usize)
    };
    let pages = u32::from_be_bytes(file[4..8].try_into()?) as usize;
    let mut page = 8 + 4 * pages;
    #[expect(clippy::cast_precision_loss, reason = "a date in ms")]
    let next_year = now as f64 / 1000. - REFERENCE_DATE + 365. * 86400.;
    for index in 0..pages {
        for record in 0..word(&file, page + 4)? {
            let at = page + word(&file, page + 8 + 4 * record)?;
            let name = at + word(&file, at + 20)?;
            let expires = match &file[name..name + 6] {
                b"j_plai" => 0.,
                b"j_none" => 1.,
                _ => next_year,
            };
            file[at + 40..at + 48].copy_from_slice(&expires.to_le_bytes());
        }
        let size = 8 + 4 * index;
        page += u32::from_be_bytes(file[size..size + 4].try_into()?) as usize;
    }
    Ok(file)
}

pub fn create(root: &Path, now: i64, released: bool) -> Result<()> {
    fs::create_dir_all(root)?;
    let profiles: [(Id, &str); 2] = [(0xA1, "Personal"), (0xB2, "Work")];
    let spaces: Vec<_> = [
        (11, 0xA1, "Home"),
        (12, 0xA1, "Garden"),
        (13, 0xB2, "Office"),
    ]
    .into_iter()
    .enumerate()
    .map(|(at, (id, profile, name))| IndexedSpace {
        id,
        profile,
        props: SpaceProps {
            name: name.into(),
            icon: "🌿".into(),
            color: "#5865f2".into(),
            color_mode: "fixed".into(),
            material: "solid".into(),
            private: false,
            sort_order: i64::try_from(at).unwrap_or_default(),
            archive_after_hours: 12,
            created_at: now,
            modified_at: now,
        },
    })
    .collect();
    let mut app = App::open(root)?;
    for space in &spaces {
        app.put_space(space.clone());
    }
    app.put_window(
        1,
        Window {
            frame: String::new().into(),
            space: Some(11),
        },
    );
    drop(app);
    let settings = Settings::open(root, "settings")?.0;
    for (key, value) in [
        ("onboardingCompleted", "true"),
        ("whatsNewVersion", "9999.0.0"),
        ("sessionCleanShutdown", "true"),
        ("searchEngine", "duckduckgo"),
        ("sidebarPosition", "right"),
    ] {
        settings.set(key, Some(value));
    }
    let state = Settings::open(root, "state")?.0;
    for (id, name) in profiles {
        let (id, own) = (format_id(id), format!("{id:X}"));
        let default = own == "A1";
        let value = format!(
            r##"{{"name":"{name}","isDefault":{default},"color":"#92a8ff","createdAt":1,"modifiedAt":1}}"##
        );
        state.set(&format!("profile {id}"), Some(&value));
        let webkit = super::steps::webkit(root);
        let store = webkit
            .join("WebsiteDataStore")
            .join(id.to_ascii_lowercase());
        fs::create_dir_all(store.join("Cookies"))?;
        // The other profile's is damaged, which must not stop Lilo.
        let saved = if default {
            webkit_cookies(now)?
        } else {
            b"cook".to_vec()
        };
        fs::write(store.join("Cookies/Cookies.binarycookies"), saved)?;
        let stored = webkit.join("WebExtensions").join(&id).join(NOTES);
        fs::create_dir_all(&stored)?;
        let _ = fs::remove_file(stored.join("LocalStorage.db"));
        Db::open(&stored.join("LocalStorage.db"), true)?.exec(
            r#"CREATE TABLE extension_storage (key TEXT PRIMARY KEY, value TEXT NOT NULL);
               INSERT INTO extension_storage VALUES ('note', '"from WebKit"'), ('list', '[1,{"é":null}]');"#,
        )?;
        let dir = root.join("Profiles").join(&id);
        let notes = dir.join("Extensions").join(NOTES);
        fs::create_dir_all(dir.join("Extensions"))?;
        let _ = fs::remove_dir_all(&notes);
        let package = dir.join("notes.crx");
        fs::write(&package, NOTES_PACKAGE)?;
        stitch_sdk::unpack_extension(&package, &notes)?;
        fs::remove_file(package)?;
        let record = format!(
            r#"{{"name":"Notes","version":"1.0","path":"{}","enabled":true,"installDate":7}}"#,
            notes.display()
        );
        state.set(&format!("{id} extension {NOTES}"), Some(&record));
    }
    state.set(
        "app lastActiveProfileId",
        Some(&format!("\"{}\"", format_id(0xA1))),
    );
    for (id, space) in [(0xA1, 12), (0xB2, 13)] {
        let last = format!("\"{}\"", format_id(space));
        state.set(&format!("{} lastActiveSpaceId", format_id(id)), Some(&last));
    }
    for (id, _) in profiles {
        let mine: Vec<_> = spaces.iter().filter(|space| space.profile == id).collect();
        profile(
            &root.join("Profiles").join(format_id(id)),
            &mine,
            now,
            released,
        )?;
    }
    for name in ["Terminals/closed.snapshot", "Agents/registry.json"] {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, "[]")?;
    }
    lilo_store::drain();
    Ok(())
}
