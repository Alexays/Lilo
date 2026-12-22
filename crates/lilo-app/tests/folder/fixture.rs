//! A made-up folder laid out as the Swift app leaves it. Its pages are on a closed port of this machine.
use crate::Result;
use lilo_core::handler::tabs::format_id;
use lilo_store::{
    app::{App, IndexedSpace, Window},
    bookmarks::{BAR, Bookmarks},
    downloads::{Download, Downloads},
    favicons::{self, Favicons, Put},
    history::History,
    settings::Settings,
    tabs::{Field, Folder, Id, Section, SpaceProps, Tab, Tabs},
    zoom::Zoom,
};
use std::{fs, path::Path, time::SystemTime};

const HOST: &str = "http://127.0.0.1:9";
const HOUR: i64 = 3_600_000;
const NOTES: &str = "nmlkjihgfedcbaponmlkjihgfedcbapo";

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

fn profile(dir: &Path, spaces: &[&IndexedSpace], now: i64) -> Result<()> {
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
        ] {
            tabs.create_folder(space.id, at(n), folder(name, lock), Section::Pinned, parent)?;
        }
        tabs.rename(at(2), Some("Agenda"))?;
        tabs.archive_tabs(space.id, &[at(6)], true, now - HOUR);
        tabs.activate(1, space.id, at(4), now)?;
        tabs.finish(now)?;
        let states = dir.join("states").join(format_id(space.id));
        fs::create_dir_all(&states)?;
        fs::write(states.join(format_id(at(1))), b"a made-up history")?;
    }
    let id = spaces[0].id * 1000 + 7;
    let shut = tab("shut", false);
    tabs.create_tab(spaces[0].id, id, shut, Section::Unpinned, None, now)?;
    tabs.close(id, true, &[], now)?;
    tabs.finish(now)?;
    drop(tabs);
    let data = dir.join("Stitch/extensions").join(NOTES);
    fs::create_dir_all(&data)?;
    fs::write(data.join("storage-local.json"), r#"{"note":"kept"}"#)?;
    // One database of a site, which only its folder's name shows.
    fs::create_dir_all(dir.join("Stitch/indexed-db/00112233445566778899aabbccddeeff"))?;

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
    let started = (now - HOUR) as f64;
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
    Favicons::open(dir)?.put(&favicons::key(None, "127.0.0.1"), &icon)?;
    Zoom::open(dir)?.set("reader.example", Some(1.25));
    let permissions = Settings::open(dir, "permissions")?.0;
    permissions.set("geolocation https://maps.example", Some("allow 1"));
    Ok(())
}

pub fn create(root: &Path) -> Result<()> {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?;
    let now = i64::try_from(now.as_millis())?;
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
            r##"{{"name":"{name}","color":"#92a8ff","isDefault":{default},"createdAt":1,"modifiedAt":1}}"##
        );
        state.set(&format!("profile {id}"), Some(&value));
        let dir = root.join("Profiles").join(&id);
        let notes = dir.join("Extensions").join(NOTES);
        fs::create_dir_all(&notes)?;
        let manifest = r#"{"manifest_version":3,"name":"Notes","version":"1.0","permissions":["storage"],"background":{"service_worker":"worker.js"}}"#;
        fs::write(notes.join("manifest.json"), manifest)?;
        fs::write(notes.join("worker.js"), "chrome.storage.local.get(null)")?;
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
    for (id, _) in profiles {
        let mine: Vec<_> = spaces.iter().filter(|space| space.profile == id).collect();
        profile(&root.join("Profiles").join(format_id(id)), &mine, now)?;
    }
    for name in ["Terminals/closed.json", "Agents/registry.json"] {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, "[]")?;
    }
    lilo_store::drain();
    Ok(())
}
