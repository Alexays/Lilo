//! All a Lilo folder keeps, read from its files without the app: rows by kind, each a set of named fields.
use crate::{Result, json::Value};
use lilo_core::handler::tabs::format_id;
use lilo_store::{
    app::App,
    bookmarks::Bookmarks,
    downloads::Downloads,
    favicons::{self, Favicons},
    history::History,
    settings::Settings,
    tabs::{Field, Kind, Tab, Tabs},
    zoom::Zoom,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    hash::{BuildHasher, DefaultHasher, Hasher, RandomState},
    path::Path,
};

pub type Fields = BTreeMap<String, String>;
pub type Rows = BTreeMap<String, Fields>;

#[derive(Clone, Default)]
pub struct Census(pub BTreeMap<&'static str, Rows>);

/// What each kind counts, in the order of the report.
pub const KINDS: [&str; 23] = [
    "profiles",
    "spaces",
    "windows",
    "tabs",
    "folders",
    "tab order",
    "last viewed",
    "archived tabs",
    "recently closed",
    "tab histories",
    "history",
    "bookmarks",
    "downloads",
    "site icons",
    "settings",
    "app state",
    "site permissions",
    "zoom levels",
    "extensions",
    "extension files",
    "extension data",
    "site storage",
    "other files",
];

fn row(fields: impl IntoIterator<Item = (impl Into<String>, String)>) -> Fields {
    let fields = fields.into_iter();
    fields.map(|(name, value)| (name.into(), value)).collect()
}

fn one(name: &str, value: &(impl ToString + ?Sized)) -> Fields {
    row([(name, value.to_string())])
}

fn tab_fields(tab: &Tab) -> impl Iterator<Item = (String, String)> + '_ {
    tab.fields()
        .map(|(field, value)| (field.name().to_owned(), value.to_owned()))
}

/// The host an icon is kept under.
fn site(url: &str) -> Option<String> {
    let host = url.split_once("://")?.1.split(['/', '?', '#']).next()?;
    let host = host.rsplit('@').next()?.split(':').next()?;
    Some(host.strip_prefix("www.").unwrap_or(host).to_lowercase())
}

/// The files under `dir`, by path, with a digest of each.
fn files(dir: &Path, skip: &[&str]) -> Result<BTreeMap<String, String>> {
    let mut found = BTreeMap::new();
    let mut left = vec![dir.to_owned()];
    while let Some(at) = left.pop() {
        let Ok(entries) = fs::read_dir(&at) else {
            continue;
        };
        for entry in entries {
            let path = entry?.path();
            let name = path.strip_prefix(dir)?.to_string_lossy().into_owned();
            if skip.contains(&name.as_str()) {
                continue;
            }
            let kind = fs::symlink_metadata(&path)?.file_type();
            if kind.is_dir() {
                left.push(path);
            } else if kind.is_file() {
                let mut hash = DefaultHasher::new();
                hash.write(&fs::read(&path)?);
                found.insert(name, format!("{:016x}", hash.finish()));
            }
        }
    }
    Ok(found)
}

impl Census {
    /// Opening a store can tidy its files, so the ones of `root` are read from a copy in `scratch`.
    pub fn take(root: &Path, scratch: &Path) -> Result<Self> {
        let _ = fs::remove_dir_all(scratch);
        let copied = |from: &Path, to: &Path| -> Result<()> {
            fs::create_dir_all(to)?;
            for entry in fs::read_dir(from)? {
                let path = entry?.path();
                let store = path.extension().is_some_and(|e| e == "log" || e == "run");
                if store && path.is_file() {
                    fs::copy(&path, to.join(path.file_name().unwrap()))?;
                }
            }
            Ok(())
        };
        copied(root, scratch)?;
        let mut census = Self(KINDS.map(|kind| (kind, Rows::new())).into());
        census.app(scratch)?;
        for entry in fs::read_dir(root.join("Profiles"))? {
            let dir = entry?.path();
            let id = dir.file_name().unwrap().to_string_lossy().into_owned();
            if id.starts_with('.') {
                continue;
            }
            let copy = scratch.join("Profiles").join(&id);
            copied(&dir, &copy)?;
            census.profile(&id, &copy)?;
            census.disk(&id, &dir)?;
        }
        let mut others = files(&root.join("Terminals"), &[])?;
        for (name, digest) in files(&root.join("Agents"), &["npm"])? {
            others.insert(format!("Agents/{name}"), digest);
        }
        for (name, digest) in others {
            census.put("other files", name, one("content", &digest));
        }
        lilo_store::drain();
        fs::remove_dir_all(scratch)?;
        Ok(census)
    }

    pub fn rows(&self, kind: &str) -> &Rows {
        &self.0[kind]
    }

    fn put(&mut self, kind: &'static str, key: String, fields: Fields) {
        self.0.get_mut(kind).unwrap().insert(key, fields);
    }

    fn app(&mut self, dir: &Path) -> Result<()> {
        let app = App::open(dir)?;
        for (at, space) in app.spaces().iter().enumerate() {
            let mut fields = one("props", &format!("{:?}", space.props));
            fields.extend([
                ("profile".into(), format_id(space.profile)),
                ("place".into(), at.to_string()),
                ("delay".into(), space.props.archive_after_hours.to_string()),
            ]);
            self.put("spaces", format_id(space.id), fields);
        }
        for (number, window) in app.windows() {
            let space = window.space.map(format_id).unwrap_or_default();
            let fields = row([("frame", window.frame.to_string()), ("space", space)]);
            self.put("windows", number.to_string(), fields);
        }
        Settings::open(dir, "settings")?.0.each(|key, value| {
            self.put("settings", key.into(), one("value", value));
        });
        Settings::open(dir, "state")?.0.each(|key, value| {
            let kind = match key.split(' ').collect::<Vec<_>>()[..] {
                ["profile", _] => "profiles",
                [_, "extension" | "access", _] => "extensions",
                _ => "app state",
            };
            self.put(kind, key.into(), one("value", value));
        });
        Ok(())
    }

    fn profile(&mut self, profile: &str, dir: &Path) -> Result<()> {
        let of = |key: &str| format!("{profile} {key}");
        let mut sites = BTreeSet::new();
        self.tabs(profile, &Tabs::open(dir, 0)?, &mut sites);

        for entry in History::open(dir)?.recent_entries(usize::MAX) {
            sites.extend(site(&entry.url));
            let fields = row([
                ("title", entry.title),
                ("visits", entry.visit_count.to_string()),
                ("last", entry.last_visited_ms.to_string()),
                ("from", entry.opened_from.unwrap_or_default()),
            ]);
            self.put("history", of(&entry.url), fields);
        }
        Bookmarks::open(dir, 0)?.walk(|node, at| {
            // The permanent folders carry the time the store opened.
            if node.id > lilo_store::bookmarks::OTHER {
                let fields = row([("node", format!("{node:?}")), ("place", at.to_string())]);
                self.put("bookmarks", of(&node.id.to_string()), fields);
            }
        });
        for item in Downloads::open(dir, 0.)?.newest() {
            let fields = row([
                ("url", item.url.clone()),
                ("file", item.destination.clone()),
                ("name", item.filename.clone()),
                ("bytes", format!("{} of {}", item.received, item.total)),
                ("state", item.state.clone()),
                ("started", item.started.to_string()),
                ("missing", item.missing.to_string()),
            ]);
            self.put("downloads", of(&item.id.to_string()), fields);
        }
        let mut icons = Favicons::open(dir)?;
        for site in sites {
            if let Some(icon) = icons.get(&favicons::key(None, &site)) {
                let mut data = Vec::new();
                icon.write_data_url(&mut data);
                let fields = one("image", &String::from_utf8_lossy(&data));
                self.put("site icons", of(&site), fields);
            }
        }
        for (name, kind) in [
            ("permissions", "site permissions"),
            ("extension-settings", "extensions"),
            ("user-scripts", "extensions"),
        ] {
            Settings::open(dir, name)?.0.each(|key, value| {
                self.put(kind, of(&format!("{name} {key}")), one("value", value));
            });
        }
        for (host, level) in Zoom::open(dir)?.levels() {
            self.put("zoom levels", of(host), one("level", &level));
        }
        Ok(())
    }

    fn tabs(&mut self, profile: &str, tabs: &Tabs, sites: &mut BTreeSet<String>) {
        let spaces: Vec<_> = tabs.spaces().map(|(id, _)| id).collect();
        for space in spaces {
            let mut lists: BTreeMap<_, Vec<String>> = BTreeMap::new();
            tabs.walk(space, |id, node, _| {
                let parent = node.parent.map(format_id).unwrap_or_default();
                let list = (parent.clone(), node.section.name());
                lists.entry(list).or_default().push(format_id(id));
                let mut fields = row([
                    ("profile", profile.to_owned()),
                    ("space", format_id(space)),
                    ("parent", parent),
                    ("section", node.section.name().to_owned()),
                ]);
                let kind = match &node.kind {
                    Kind::Tab(tab) => {
                        sites.extend(tab.get(Field::Url).and_then(site));
                        fields.extend(tab_fields(tab));
                        "tabs"
                    }
                    Kind::Folder(folder) => {
                        let split = folder.split.as_ref().map(|split| format!("{split:?}"));
                        fields.extend(row([
                            ("name", folder.name.to_string()),
                            ("color", folder.color.to_string()),
                            ("collapsed", folder.collapsed.to_string()),
                            ("split", split.unwrap_or_default()),
                            ("lock", format!("{:?}", folder.lock)),
                        ]));
                        "folders"
                    }
                };
                self.put(kind, format_id(id), fields);
                if let Some(at) = node.viewed_at {
                    self.put("last viewed", format_id(id), one("at", &at));
                }
            });
            for ((parent, section), ids) in lists {
                let key = format!("{} {parent} {section}", format_id(space));
                self.put("tab order", key, one("tabs", &ids.join(" ")));
            }
        }
        for entry in tabs.archived() {
            let mut fields: Fields = tab_fields(&entry.tab).collect();
            fields.extend(row([
                ("space", format_id(entry.space)),
                ("at", entry.at.to_string()),
            ]));
            self.put("archived tabs", format_id(entry.id), fields);
        }
        for entry in tabs.recently_closed() {
            let fields = one("tabs", &format!("{:?} {:?}", entry.at, entry.tabs));
            self.put("recently closed", format!("{profile} {}", entry.id), fields);
        }
    }

    /// What the engine and the extensions keep beside the stores.
    fn disk(&mut self, profile: &str, dir: &Path) -> Result<()> {
        for (name, digest) in files(&dir.join("states"), &[])? {
            let tab = name.rsplit('/').next().unwrap_or_default().to_owned();
            self.put("tab histories", tab, one("content", &digest));
        }
        for folder in ["Extensions", "UnpackedExtensions"] {
            for entry in fs::read_dir(dir.join(folder)).into_iter().flatten() {
                let path = entry?.path();
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                let fields = one("content", &format!("{:?}", files(&path, &[])?));
                self.put(
                    "extension files",
                    format!("{profile} {folder} {name}"),
                    fields,
                );
            }
        }
        let data = dir.join("Stitch/extensions");
        for name in files(&data, &[])?.into_keys() {
            let bytes = fs::read(data.join(&name))?;
            let value = crate::json::parse(std::str::from_utf8(&bytes).unwrap_or_default());
            match value.as_ref().map(Value::as_object) {
                Ok(Some(entries)) => {
                    for (key, value) in entries {
                        let key = format!("{profile} {name} {key}");
                        self.put("extension data", key, one("value", value));
                    }
                }
                _ => self.put(
                    "extension data",
                    format!("{profile} {name}"),
                    one("bytes", &bytes.len()),
                ),
            }
        }
        for folder in [
            "local-storage",
            "indexed-db",
            "cache-storage",
            "service-workers",
        ] {
            for entry in fs::read_dir(dir.join("Stitch").join(folder))
                .into_iter()
                .flatten()
            {
                let name = entry?.file_name().to_string_lossy().into_owned();
                let key = format!("{profile} {folder} {name}");
                self.put("site storage", key, one("here", &true));
            }
        }
        Ok(())
    }

    /// A digest of a kind, salted for the run: equal rows give equal digests, and nothing can be guessed from one.
    pub fn digest(&self, kind: &str, salt: &RandomState) -> u64 {
        salt.hash_one(self.rows(kind))
    }
}
