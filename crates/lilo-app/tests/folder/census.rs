//! All a Lilo folder keeps, read from its files without the app: rows by kind, each a set of named fields.
use crate::{Result, json::Value};
use lilo_core::handler::tabs::format_id;
use lilo_store::{
    app::App,
    bookmarks::Bookmarks,
    downloads::Downloads,
    favicons::{self, Favicons},
    history::{History, site_host},
    import,
    settings::Settings,
    states::States,
    tabs::{Field, Kind, Tab, Tabs},
    zoom::Zoom,
};
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
    fs,
    hash::{BuildHasher, DefaultHasher, Hasher, RandomState},
    path::Path,
};
use stitch_sdk::{ProfileHandle, ViewConfig, ViewState};

pub type Fields = BTreeMap<String, String>;
pub type Rows = BTreeMap<String, Fields>;

#[derive(Clone, Default)]
pub struct Census(pub BTreeMap<&'static str, Rows>);

/// What each kind counts, in the order of the report.
pub const KINDS: [&str; 25] = [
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
    "extension storage",
    "extension data",
    "site storage",
    "cookies",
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

/// The place in a history Stitch saved with its addresses, then its titles.
fn stack(bytes: &[u8]) -> Option<(String, String)> {
    let (&1, mut rest) = bytes.split_first()? else {
        return None;
    };
    let number = |rest: &mut &[u8]| {
        let value = u32::from_le_bytes(rest.split_off(..4)?.try_into().ok()?);
        usize::try_from(value).ok()
    };
    let (at, count) = (number(&mut rest)?, number(&mut rest)?);
    let (mut urls, mut titles) = (at.to_string(), String::new());
    for _ in 0..count {
        for (sep, all) in [(' ', &mut urls), ('\n', &mut titles)] {
            let length = number(&mut rest)?;
            all.push(sep);
            all.push_str(std::str::from_utf8(rest.split_off(..length)?).ok()?);
        }
    }
    rest.is_empty().then_some((urls, titles))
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

    /// The cookies WebKit left for the profiles, each as the engine is to keep it. A damaged file holds none.
    pub fn webkit_cookies(&mut self, webkit: &Path) {
        let stores = webkit.join("WebsiteDataStore");
        for key in self.rows("profiles").clone().into_keys() {
            let profile = key.trim_start_matches("profile ");
            let store = stores.join(profile.to_ascii_lowercase());
            let Ok(bytes) = fs::read(store.join("Cookies/Cookies.binarycookies")) else {
                continue;
            };
            let mut cookies = import::safari::cookies(&bytes).unwrap_or_default();
            // WebKit names one site in two ways and may hold a cookie under each: the newest counts.
            cookies.sort_by(|a, b| a.created.partial_cmp(&b.created).unwrap_or(Ordering::Equal));
            for cookie in cookies {
                let partition = cookie.partition.unwrap_or_default();
                // Chrome has no cookie for all of localhost, only for the host itself.
                let host = cookie.domain.strip_prefix('.');
                let host = host.filter(|host| !host.contains('.'));
                let key = [
                    profile,
                    host.unwrap_or(&cookie.domain),
                    &cookie.path,
                    &cookie.name,
                    &partition,
                ]
                .join(" ");
                // Without Secure, None counts as nothing said.
                let site = cookie
                    .same_site
                    .filter(|site| *site != "none" || cookie.secure);
                let expires = cookie
                    .expires
                    .map_or_else(|| "session".into(), |at| format!("{at:.0}"));
                let fields = row([
                    ("value", cookie.value),
                    ("expires", expires),
                    ("secure", cookie.secure.to_string()),
                    ("script", (!cookie.http_only).to_string()),
                    ("same site", site.unwrap_or_default().to_owned()),
                    ("partition", partition),
                ]);
                self.put("cookies", key, fields);
            }
        }
    }

    /// The storage WebKit left for the extensions that run and have none in Stitch, as the engine is to keep it. That of a
    /// copy Lilo 0.21.0 changed stays with WebKit until the store gives the extension again.
    pub fn webkit_extensions(&mut self, webkit: &Path) -> Result<()> {
        for (key, row) in self.rows("extensions").clone() {
            let [profile, "extension", id] = key.split(' ').collect::<Vec<_>>()[..] else {
                continue;
            };
            let file = webkit.join(format!("WebExtensions/{profile}/{id}/LocalStorage.db"));
            let area = format!("{profile} {id}/storage-local ");
            let mut kept = self.rows("extension storage").keys();
            let copy = format!("{profile} Extensions {id}");
            let copy = self.rows("extension files").get(&copy);
            if copy.is_some_and(|row| row["content"].contains("_lilo/"))
                || row["value"].contains(r#""enabled":false"#)
                || !file.is_file()
                || kept.any(|key| key.starts_with(&area))
            {
                continue;
            }
            let items = import::with_copy(&file, import::webkit::extension_storage)?;
            for (key, value) in crate::json::parse(&items)?.as_object().unwrap_or_default() {
                self.put(
                    "extension storage",
                    format!("{area}{key}"),
                    one("value", value),
                );
            }
        }
        Ok(())
    }

    /// The cookies the session of `profile` told, an answer of the inspector.
    pub fn told_cookies(&mut self, profile: &str, answer: &str) -> Result<()> {
        let answer = crate::json::parse(answer)?;
        let cookies = answer
            .get("result")
            .and_then(|result| result.get("cookies"));
        for cookie in cookies.and_then(Value::as_array).ok_or("no cookies told")? {
            let text = |key| cookie.get(key).and_then(Value::as_str).unwrap_or_default();
            let flag = |key| cookie.get(key).is_some_and(Value::truthy);
            let top = cookie
                .get("partitionKey")
                .and_then(|key| key.get("topLevelSite"));
            let partition = top.and_then(Value::as_str).unwrap_or_default().to_owned();
            let expires = match cookie.get("expires").and_then(Value::as_f64) {
                Some(at) if !flag("session") => format!("{at:.0}"),
                _ => "session".into(),
            };
            let fields = row([
                ("value", text("value").to_owned()),
                ("expires", expires),
                ("secure", flag("secure").to_string()),
                ("script", (!flag("httpOnly")).to_string()),
                ("same site", text("sameSite").to_ascii_lowercase()),
                ("partition", partition.clone()),
            ]);
            let key = [
                profile,
                text("domain"),
                text("path"),
                text("name"),
                &partition,
            ]
            .join(" ");
            self.put("cookies", key, fields);
        }
        Ok(())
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
            // The order of a record's fields says nothing.
            let sorted = crate::json::parse(value).ok().and_then(|value| {
                let mut fields = value.as_object()?.to_vec();
                fields.sort_by(|a, b| a.0.cmp(&b.0));
                Some(Value::Object(fields).to_string())
            });
            let value = sorted.unwrap_or_else(|| value.to_owned());
            self.put(kind, key.into(), one("value", &value));
        });
        Ok(())
    }

    fn profile(&mut self, profile: &str, dir: &Path) -> Result<()> {
        let of = |key: &str| format!("{profile} {key}");
        let mut sites = BTreeSet::new();
        self.tabs(profile, &Tabs::open(dir, 0)?, &mut sites);

        for entry in History::open(dir)?.recent_entries(usize::MAX) {
            sites.insert(site_host(&entry.url));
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
                        sites.extend(tab.get(Field::Url).map(site_host));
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
            let mut fields = one("tabs", &format!("{:?} {:?}", entry.at, entry.tabs));
            // The address each comes back on, with the history of its id.
            fields.extend(entry.tabs.iter().map(|placed| {
                let url = placed.tab.get(Field::Url).unwrap_or_default();
                (format_id(placed.id), url.to_owned())
            }));
            self.put("recently closed", format!("{profile} {}", entry.id), fields);
        }
    }

    /// What the engine and the extensions keep beside the stores.
    fn disk(&mut self, profile: &str, dir: &Path) -> Result<()> {
        let mut states = States::open(dir);
        for name in files(&dir.join("states"), &[])?.into_keys() {
            let (space, tab) = name.split_once('/').unwrap_or_default();
            let bytes = states.read(space, tab)?.unwrap_or_default();
            let open = self.rows("tabs").get(tab).and_then(|tab| tab.get("url"));
            let mut closed = self.rows("recently closed").values();
            let url = open.or_else(|| closed.find_map(|entry| entry.get(tab)));
            let (state, pages) = (ViewState::new(1., 1., 1.), stack(&bytes));
            let config = ViewConfig::new(
                ProfileHandle::from_raw(1),
                url.map_or("", String::as_str),
                state,
            );
            let restores = match &pages {
                _ if !config
                    .session_state_if_current(&bytes)
                    .session_state
                    .is_empty() =>
                {
                    "yes"
                }
                Some(_) if url.is_none() => "no tab",
                Some(_) => "stands elsewhere",
                None if bytes.is_empty() => "no page",
                None => "unreadable",
            };
            let (urls, titles) = pages.unwrap_or_default();
            let fields = row([
                ("restores", restores.to_owned()),
                ("pages", urls),
                ("titles", titles),
            ]);
            self.put("tab histories", tab.to_owned(), fields);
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
            // The engine moves an area to a second format, which holds the items one level down, and may keep the first.
            let (area, moved) = match name.strip_suffix(".v2.json") {
                Some(area) => (area, true),
                None => (name.trim_end_matches(".json"), false),
            };
            if !moved && data.join(format!("{area}.v2.json")).exists() {
                continue;
            }
            let kind = if area.contains("/storage-") {
                "extension storage"
            } else {
                "extension data"
            };
            let bytes = fs::read(data.join(&name))?;
            let value = crate::json::parse(std::str::from_utf8(&bytes).unwrap_or_default());
            let value = value.as_ref().ok();
            let items = value.and_then(|value| {
                if moved {
                    value.get("items")
                } else {
                    Some(value)
                }
            });
            if let Some(entries) = items.and_then(Value::as_object) {
                for (key, value) in entries {
                    let key = format!("{profile} {area} {key}");
                    self.put(kind, key, one("value", value));
                }
            } else {
                let row = one("bytes", &bytes.len());
                self.put(kind, format!("{profile} {area}"), row);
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
