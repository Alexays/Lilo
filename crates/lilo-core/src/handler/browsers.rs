//! Puts what another browser's profile holds into a Lilo profile, one kind at a time. Tabs that stay arrive closed on
//! their home page, the others open without an engine, and a page the space already has is left out, so importing
//! twice adds nothing.

use std::collections::HashSet;
use std::io;
use std::path::Path;
use std::sync::Arc;

use lilo_store::app::IndexedSpace;
use lilo_store::favicons::Put;
use lilo_store::history::{ImportedPage, site_host};
use lilo_store::import::scan::{self, Profile, Source};
use lilo_store::import::{self, cause};
use lilo_store::tabs::{
    Field, Folder, Id, Kind, Layout, MAX_FOLDER_DEPTH, MAX_PANES, NewNode, Section, Tab, Tabs,
};
use stitch_sdk::json::{self, Value};
use stitch_sdk::{
    ExtensionStorageArea, ImportedCookie, LocalStorageArea, SameSite, window::Secrets,
};

use super::app::{AppCore, new_props};
use super::tabs::{format_id, parse_id};
use super::{Core, PoisonError, now_ms, number, text};
use crate::{agents::sha256, chrome};

const FOLDER_COLOR: &str = "#6d5ae6";
const SPLIT_COLOR: &str = "#5865f2";
/// The tag of a cookie import: nothing waits for its reply.
const COOKIES: u64 = u64::MAX;
/// The tag of an import into an extension's storage, which Stitch keeps beside the items.
const STORAGE: u64 = u64::MAX - 1;

fn list<'v>(value: &'v Value<'v>, key: &str) -> &'v [Value<'v>] {
    value.get(key).and_then(Value::as_array).unwrap_or_default()
}

/// The pages under `items`, folders opened.
fn pages<'v>(items: &'v [Value<'v>], out: &mut Vec<&'v Value<'v>>) {
    for item in items {
        if item.get("url").is_some() {
            out.push(item);
        } else {
            pages(list(item, "children"), out);
        }
    }
}

/// An address as the sidebar is searched for it: an origin with or without its slash is one page.
fn known(url: &str) -> String {
    let bare = url
        .split_once("://")
        .is_some_and(|(_, rest)| !rest.contains(['/', '?', '#']));
    format!("{url}{}", if bare { "/" } else { "" })
}

struct Planter {
    /// What the space holds and what it is about to.
    known: HashSet<String>,
    next: Id,
    planted: usize,
}

impl Planter {
    const fn id(&mut self) -> Id {
        self.next += 1;
        self.next
    }

    fn tab(&mut self, page: &Value<'_>, closed: bool, homed: bool) -> Option<NewNode> {
        let url = text(page, "url")?;
        if !self.known.insert(known(url)) {
            return None;
        }
        let title = text(page, "title").filter(|t| !t.is_empty()).unwrap_or(url);
        let mut tab = Tab::default();
        tab.set(Field::Url, Some(url));
        tab.set(Field::Title, Some(title));
        if homed {
            tab.set(Field::HomeUrl, Some(url));
            tab.set(Field::HomeTitle, Some(title));
        }
        if closed {
            tab.set(Field::Closed, Some(""));
        }
        self.planted += 1;
        Some(NewNode {
            id: self.id(),
            kind: Kind::Tab(tab),
            children: Vec::new(),
        })
    }

    /// `depth` counts the folders around `items`. What a folder too deep holds joins the deepest one, and a split
    /// inside a folder is plain tabs.
    fn nodes(&mut self, items: &[Value<'_>], open: bool, depth: usize, out: &mut Vec<NewNode>) {
        for item in items {
            let children = list(item, "children");
            if item.get("url").is_some() {
                out.extend(self.tab(item, !open, !open));
            } else if let Some(vertical) = item.get("split") {
                if depth > 0 {
                    self.nodes(children, open, depth, out);
                } else {
                    self.split(children, open, vertical.truthy(), out);
                }
            } else if depth >= MAX_FOLDER_DEPTH {
                self.nodes(children, open, depth, out);
            } else {
                let mut inner = Vec::new();
                self.nodes(children, open, depth + 1, &mut inner);
                if !inner.is_empty() {
                    out.push(NewNode {
                        id: self.id(),
                        kind: Kind::Folder(Folder {
                            name: text(item, "title").unwrap_or_default().into(),
                            color: text(item, "color").unwrap_or(FOLDER_COLOR).into(),
                            collapsed: true,
                            ..Folder::default()
                        }),
                        children: inner,
                    });
                }
            }
        }
    }

    fn split(&mut self, items: &[Value<'_>], open: bool, vertical: bool, out: &mut Vec<NewNode>) {
        let mut found = Vec::new();
        pages(items, &mut found);
        let mut panes = Vec::new();
        for page in found {
            panes.extend(self.tab(page, false, !open));
        }
        let extra = panes.split_off(panes.len().min(MAX_PANES));
        if panes.len() > 1 {
            let mut layout = Layout::Pane(panes[0].id);
            for pair in panes.windows(2) {
                layout = layout.inserting(pair[1].id, pair[0].id, vertical, false);
            }
            out.push(NewNode {
                id: self.id(),
                kind: Kind::Folder(Folder {
                    color: SPLIT_COLOR.into(),
                    split: Some(layout),
                    ..Folder::default()
                }),
                children: panes,
            });
        } else {
            out.append(&mut panes);
        }
        out.extend(extra);
    }
}

/// The value of an encrypted cookie of Chromium: AES-128-CBC under a constant vector, after `v10`. From version 24 of its
/// store on, the text starts with the digest of the cookie's domain.
fn opened(row: &Value<'_>, key: &[u8; 16], digested: bool) -> Option<String> {
    let data = import::unbase64(text(row, "encrypted")?)?;
    let data = data.strip_prefix(b"v10")?;
    let mut plain = Secrets::aes128_cbc_decrypt(key, &[b' '; 16], data)?;
    let digest = sha256::digest(text(row, "domain")?.as_bytes());
    if digested && plain.starts_with(&digest) {
        plain.drain(..digest.len());
    }
    String::from_utf8(plain).ok()
}

/// The cookies of a reader's reply that are still good. One that does not open is left out; when none of those encrypted
/// does, the password is another's. It is asked for only when a cookie needs it.
fn cookies(
    reply: &Value<'_>,
    now: f64,
    password: impl FnOnce() -> Result<String, String>,
) -> Result<Vec<ImportedCookie>, String> {
    let encrypted = |row: &Value<'_>| text(row, "encrypted").is_some_and(|data| !data.is_empty());
    let rows = list(reply, "cookies");
    let mut key = None;
    if rows.iter().any(encrypted) {
        // The salt and the rounds Chromium has on macOS.
        key = Some(Secrets::pbkdf2_sha1(&password()?, b"saltysalt", 1003));
    }
    let digested = number(reply.get("cookieVersion")).is_some_and(|version| version >= 24);
    let (mut out, mut asked, mut answered) = (Vec::new(), 0, 0);
    for row in rows {
        let Some(mut cookie) = cookie(row, now) else {
            continue;
        };
        if let Some(key) = key.as_ref().filter(|_| encrypted(row)) {
            asked += 1;
            let Some(value) = opened(row, key, digested) else {
                continue;
            };
            answered += 1;
            cookie.value = value.into();
        }
        out.push(cookie);
    }
    if asked > 0 && answered == 0 {
        return Err("other".into());
    }
    // A Secure cookie keeps out a plain one of its name that comes after it.
    out.sort_by_key(|cookie| cookie.secure);
    Ok(out)
}

fn cookie(row: &Value<'_>, now: f64) -> Option<ImportedCookie> {
    let expiry = row.get("expires").and_then(Value::as_f64);
    if expiry.is_some_and(|at| at < now) {
        return None;
    }
    let secure = row.get("secure").is_some_and(Value::truthy);
    let field = |key| text(row, key).unwrap_or_default().into();
    let mut domain: Box<str> = field("domain");
    // Chrome has no cookie for all of localhost, only for the host itself.
    if let Some(host) = domain.strip_prefix('.').filter(|host| !host.contains('.')) {
        domain = host.into();
    }
    Some(ImportedCookie {
        name: field("name"),
        value: field("value"),
        path: field("path"),
        partition: field("partition"),
        expiry: expiry.unwrap_or(0.0),
        secure,
        http_only: row.get("httpOnly").is_some_and(Value::truthy),
        host_only: !domain.starts_with('.'),
        domain,
        same_site: match text(row, "sameSite") {
            Some("none") if secure => SameSite::None,
            Some("lax") => SameSite::Lax,
            Some("strict") => SameSite::Strict,
            _ => SameSite::Unspecified,
        },
        // Zero would make it newer than the one the profile has. An unknown age is the oldest.
        created: row
            .get("created")
            .and_then(Value::as_f64)
            .filter(|at| *at > 0.0 && *at <= now)
            .unwrap_or(1.0),
    })
}

impl AppCore {
    /// The profile named `name`.
    pub fn profile_named(&self, name: &str) -> Option<Id> {
        let mut named = None;
        self.state.each(|key, value| {
            if let Some(id) = key.strip_prefix("profile ").and_then(parse_id)
                && json::parse(value).is_ok_and(|profile| text(&profile, "name") == Some(name))
            {
                named = Some(id);
            }
        });
        named
    }
}

impl Core {
    /// Reads `kind` of another browser's profile into this one, bookmarks and tabs into `space`, and returns how many
    /// it took. `others` names the folder of the bookmarks outside the bar, `password` answers the one a Chromium
    /// encrypts its cookies with. An error is the cause the summary shows.
    pub fn bring(
        &self,
        home: &Path,
        (source, profile): (&Source, &Profile),
        kind: &str,
        space: Id,
        others: &str,
        password: impl FnOnce() -> Result<String, String>,
    ) -> Result<usize, String> {
        let string = |text: &str| Value::String(text.to_owned().into());
        let path = |path: &Path| string(&path.to_string_lossy());
        let mut payload = vec![
            ("dir".into(), path(&profile.dir)),
            ("kinds".into(), Value::Array(vec![string(kind)])),
        ];
        let mut action = source.family;
        if source.family == "safari" {
            payload.push(("cookies".into(), path(&scan::safari_cookies(home))));
        } else if source.id == "arc"
            && kind == "tabs"
            && let Some(dir) = scan::arc_folder(&profile.dir)
        {
            action = "arc";
            let ids = source.profiles.iter().map(|p| string(&p.id)).collect();
            payload[0].1 = path(dir);
            payload.push(("profile".into(), string(&profile.id)));
            payload.push(("profiles".into(), Value::Array(ids)));
        }
        let mut reply = Vec::new();
        let failed = |error: io::Error| cause(&error).to_owned();
        import::run(action, &Value::Object(payload), &mut reply).map_err(failed)?;
        let reply = json::parse(&reply).map_err(|_| "other")?;
        if let Some(error) = reply.get("errors").and_then(|errors| errors.get(kind)) {
            let cause = error.as_array().and_then(|e| e.first()?.as_str());
            return Err(cause.unwrap_or("other").to_owned());
        }
        match kind {
            "bookmarks" | "tabs" => {
                self.bring_icons(source.family, &profile.dir, &reply);
                self.plant(&reply, space, others).map_err(failed)
            }
            "history" => self.bring_history(&reply).map_err(failed),
            _ => self.bring_cookies(&reply, password),
        }
    }

    fn plant(&self, reply: &Value<'_>, space: Id, others: &str) -> io::Result<usize> {
        let other = Value::Object(vec![
            ("title".into(), Value::String(others.to_owned().into())),
            (
                "children".into(),
                Value::Array(list(reply, "otherBookmarks").to_vec()),
            ),
        ]);
        let mut favorites = Vec::new();
        pages(list(reply, "favorites"), &mut favorites);
        let spaces = list(reply, "spaces");
        let mut created = Vec::new();
        let planted = self.edit_tabs(|tabs, now| {
            let mut planted = 0;
            let mut put = |tabs: &mut Tabs, space, sections: [&[Value<'_>]; 3], favorite: bool| {
                let mut known_pages = HashSet::new();
                tabs.walk(space, |_, node, _| {
                    if let Some(tab) = node.tab() {
                        let urls = [Field::Url, Field::HomeUrl].map(|field| tab.get(field));
                        known_pages.extend(urls.into_iter().flatten().map(known));
                    }
                });
                let mut planter = Planter {
                    known: known_pages,
                    next: tabs.fresh_id(),
                    planted: 0,
                };
                let mut nodes = Vec::new();
                let [bookmarks, pinned, unpinned] = sections;
                for items in [bookmarks, pinned] {
                    planter.nodes(items, false, 0, &mut nodes);
                }
                let mut all: Vec<_> = nodes.into_iter().map(|n| (Section::Pinned, n)).collect();
                for page in favorites.iter().filter(|_| favorite) {
                    let tab = planter.tab(page, true, true);
                    all.extend(tab.map(|tab| (Section::Bookmarked, tab)));
                }
                let mut nodes = Vec::new();
                planter.nodes(unpinned, true, 0, &mut nodes);
                all.extend(nodes.into_iter().map(|n| (Section::Unpinned, n)));
                planted += planter.planted;
                tabs.import_nodes(space, all, now)
            };
            let bar = [list(reply, "bookmarksBar"), std::slice::from_ref(&other)].concat();
            let sections = [&bar[..], list(reply, "pinnedTabs"), list(reply, "openTabs")];
            put(tabs, space, sections, spaces.is_empty())?;
            for found in spaces {
                let space = self.named_space(tabs, found, now, &mut created);
                let sections = [&[][..], list(found, "pinned"), list(found, "unpinned")];
                put(tabs, space, sections, true)?;
            }
            Ok(planted)
        })?;
        for event in created {
            chrome::broadcast(&event);
        }
        Ok(planted)
    }

    /// This profile's space of that name, or a new one named `name`.
    pub fn space_named(&self, name: &str) -> io::Result<Id> {
        let wanted = Value::Object(vec![("name".into(), Value::String(name.to_owned().into()))]);
        let mut created = Vec::new();
        let space =
            self.edit_tabs(|tabs, now| Ok(self.named_space(tabs, &wanted, now, &mut created)))?;
        for event in created {
            chrome::broadcast(&event);
        }
        Ok(space)
    }

    fn named_space(
        &self,
        tabs: &mut Tabs,
        wanted: &Value<'_>,
        now: i64,
        created: &mut Vec<Vec<u8>>,
    ) -> Id {
        let props = new_props(wanted, now);
        let same = |space: &&IndexedSpace| {
            space.profile == self.profile && !space.props.private && space.props.name == props.name
        };
        let found = self.home.index().spaces().iter().find(same).map(|s| s.id);
        found.unwrap_or_else(|| {
            let id = tabs.fresh_id();
            created.push(self.add_space(tabs, id, props));
            id
        })
    }

    /// The icons of the sites about to appear in the sidebar. A browser without one, or a locked file, leaves the
    /// pages to bring theirs when they open.
    fn bring_icons(&self, family: &str, dir: &Path, reply: &Value<'_>) {
        let mut found = Vec::new();
        for key in [
            "bookmarksBar",
            "otherBookmarks",
            "favorites",
            "pinnedTabs",
            "openTabs",
        ] {
            pages(list(reply, key), &mut found);
        }
        for space in list(reply, "spaces") {
            pages(list(space, "pinned"), &mut found);
            pages(list(space, "unpinned"), &mut found);
        }
        let hosts: HashSet<String> = found
            .iter()
            .filter_map(|page| import::host(text(page, "url")?))
            .collect();
        if family == "safari" || hosts.is_empty() {
            return;
        }
        let hosts = hosts.into_iter().map(|h| Value::String(h.into())).collect();
        let dir = Value::String(dir.to_string_lossy().into_owned().into());
        let payload = Value::Object(vec![
            ("dir".into(), dir),
            ("hosts".into(), Value::Array(hosts)),
        ]);
        let mut icons = Vec::new();
        if import::run(&format!("{family}.favicons"), &payload, &mut icons).is_ok()
            && let Ok(icons) = json::parse(&icons)
        {
            let icons = icons.as_array().unwrap_or_default().iter();
            let _ = self
                .favicons
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .import(icons.filter_map(|icon| {
                    let put = Put {
                        data_url: text(icon, "dataURL")?,
                        color: "",
                        icon_url: "",
                        checked: 0,
                    };
                    Some((site_host(&format!("https://{}/", text(icon, "host")?)), put))
                }));
        }
    }

    fn bring_history(&self, reply: &Value<'_>) -> io::Result<usize> {
        let pages: Vec<_> = list(reply, "history")
            .iter()
            .filter_map(|page| {
                #[expect(clippy::cast_possible_truncation, reason = "a date in milliseconds")]
                let at = (page.get("lastVisitedAt")?.as_f64()? * 1000.0) as i64;
                Some(ImportedPage {
                    url: text(page, "url")?.to_owned(),
                    title: text(page, "title").unwrap_or_default().to_owned(),
                    visit_count: number(page.get("visitCount"))
                        .map_or(1, |n| u32::try_from(n).unwrap_or(1)),
                    last_visited_ms: at,
                    opened_from: None,
                    visits: vec![(at, None)],
                })
            })
            .collect();
        self.history
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .import(&pages)?;
        (self.changed)(b"{}");
        Ok(pages.len())
    }

    /// The cookies a Lilo that ran on WebKit left for this profile in `webkit`, for a session no page used yet. Stitch
    /// has them on its disk whole or not at all. A file missing or damaged brings none.
    pub fn bring_webkit_cookies(&self, webkit: &Path) {
        // WebKit names a store in lowercase.
        let store = webkit
            .join("WebsiteDataStore")
            .join(format_id(self.profile).to_ascii_lowercase());
        let file = store.join("Cookies/Cookies.binarycookies");
        if !file.is_file() {
            return;
        }
        let string = |text: &str| Value::String(text.to_owned().into());
        let payload = Value::Object(vec![
            ("kinds".into(), Value::Array(vec![string("cookies")])),
            ("cookies".into(), string(&file.to_string_lossy())),
        ]);
        let mut reply = Vec::new();
        if import::run("safari", &payload, &mut reply).is_ok()
            && let Ok(reply) = json::parse(&reply)
        {
            let _ = self.bring_cookies(&reply, || Err("other".into()));
        }
    }

    /// The `localStorage` a Lilo that ran on WebKit left for this profile in `webkit`, for a session no page used yet.
    /// `unused` tells the profile's first open. The folder keeps a mark from then until Stitch has all on its disk, and
    /// an open that finds it brings the rest: a key the profile has by then stays as it is.
    pub fn bring_webkit_local_storage(&self, webkit: &Path, unused: bool) {
        let store = webkit
            .join("WebsiteDataStore")
            .join(format_id(self.profile).to_ascii_lowercase());
        let mark = format!("{} webkitLocalStorage", format_id(self.profile));
        let state = &self.home.state;
        if !store.join("Origins").is_dir() || !unused && state.get(&mark, |value| value.is_none()) {
            return;
        }
        state.set(&mark, Some("true"));
        let mut areas = Vec::new();
        import::webkit::local_storage(&store, |area| {
            // Stitch takes none of an extension's pages.
            areas.extend(LocalStorageArea::new(
                &area.origin,
                Some(&area.top),
                &area.items,
            ));
        });
        let home = Arc::clone(&self.home);
        if let Some(profile) = self.profile(None) {
            let _ = profile.import_local_storage(areas, move |added| {
                if added.is_ok() {
                    home.state.set(&mark, None);
                }
            });
        }
    }

    /// The storage a Lilo that ran on WebKit left for the extension `id` in `webkit`, for one about to load that never
    /// kept any in Stitch. Stitch replaces an area's file whole, and applies an import before the extension reads.
    pub fn bring_webkit_storage(&self, webkit: &Path, id: &str) {
        let left = webkit
            .join("WebExtensions")
            .join(format_id(self.profile))
            .join(id);
        let kept = self.dir.join("Stitch/extensions").join(id);
        for (file, name, area) in [
            ("LocalStorage.db", "local", ExtensionStorageArea::Local),
            ("SyncStorage.db", "sync", ExtensionStorageArea::Sync),
        ] {
            let file = left.join(file);
            let files = [
                format!("storage-{name}.v2.json"),
                format!("storage-{name}.json"),
            ];
            let unused = |file: &String| matches!(kept.join(file).try_exists(), Ok(false));
            if file.is_file()
                && files.iter().all(unused)
                && let Ok(items) = import::with_copy(&file, import::webkit::extension_storage)
                && let Some(profile) = self.profile(None)
            {
                let _ = profile.import_extension_storage(id, area, &items, STORAGE);
            }
        }
    }

    fn bring_cookies(
        &self,
        reply: &Value<'_>,
        password: impl FnOnce() -> Result<String, String>,
    ) -> Result<usize, String> {
        let cookies = cookies(reply, now_ms() as f64 / 1000.0, password)?;
        let taken = cookies.len();
        let profile = self.profile(None).ok_or("other")?;
        profile
            .import_cookies(cookies, COOKIES)
            .map_err(|_| "other")?;
        Ok(taken)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lilo_store::sqlite::Db;
    use std::path::PathBuf;

    struct Fixture {
        home: PathBuf,
        core: Core,
    }

    impl Fixture {
        fn new(name: &str) -> Self {
            let home =
                std::env::temp_dir().join(format!("lilo-browsers-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(home.join("lilo")).unwrap();
            let core = Core::open(&home.join("lilo"), |_| {}).unwrap();
            core.open_window(1, super::super::Opening::Last).unwrap();
            Self { home, core }
        }

        fn write(&self, path: &str, contents: &[u8]) {
            let path = self.home.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, contents).unwrap();
        }

        fn bring(&self, id: &'static str, dir: &str, kind: &str) -> Result<usize, String> {
            let profile = Profile {
                id: "Default".into(),
                name: "Default".into(),
                dir: self.home.join(dir),
                kinds: Vec::new(),
                extensions: Vec::new(),
            };
            let source = Source {
                id,
                name: "Browser",
                family: "chromium",
                locked: false,
                profiles: vec![profile.clone()],
            };
            let others = "Other Bookmarks (Browser)";
            self.core
                .bring(&self.home, (&source, &profile), kind, 1, others, || {
                    panic!("{kind} need no password")
                })
        }

        /// `section depth name` of each node of the space, a closed tab after a `-`.
        fn sidebar(&self, space: Id) -> Vec<String> {
            let mut lines = Vec::new();
            self.core.with_tabs(|tabs| {
                tabs.walk(space, |_, node, _| {
                    let mut depth = 0;
                    let mut parent = node.parent;
                    while let Some(folder) = parent.and_then(|id| tabs.node(id)) {
                        depth += 1;
                        parent = folder.parent;
                    }
                    let name = match &node.kind {
                        Kind::Folder(folder) => format!("[{}]", folder.name),
                        Kind::Tab(tab) => format!(
                            "{}{}",
                            tab.get(Field::Closed).map_or("", |_| "-"),
                            tab.get(Field::Url).unwrap_or_default()
                        ),
                    };
                    lines.push(format!("{} {depth} {name}", node.section.name()));
                });
            });
            lines
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            lilo_store::drain();
            let _ = std::fs::remove_dir_all(&self.home);
        }
    }

    #[test]
    fn bookmarks_arrive_closed_in_folders_once_and_no_deeper_than_the_sidebar_goes() {
        let fixture = Fixture::new("bookmarks");
        let mut deep = r#"{"type":"url","name":"Deep","url":"https://deep.example/"}"#.to_owned();
        for depth in (0..8).rev() {
            deep = format!(r#"{{"type":"folder","name":"{depth}","children":[{deep}]}}"#);
        }
        let bookmarks = format!(
            r#"{{"roots":{{"bookmark_bar":{{"children":[
                {{"type":"url","name":"News","url":"https://news.example"}},
                {{"type":"url","name":"Again","url":"https://news.example/"}},
                {{"type":"folder","name":"Empty","children":[]}},{deep}]}},
              "other":{{"children":[{{"type":"url","name":"","url":"https://other.example/"}}]}}}}}}"#
        );
        fixture.write("chrome/Bookmarks", bookmarks.as_bytes());
        assert_eq!(fixture.bring("chrome", "chrome", "bookmarks"), Ok(3));
        let expected = [
            "pinned 0 -https://news.example",
            "pinned 0 [0]",
            "pinned 1 [1]",
            "pinned 2 [2]",
            "pinned 3 [3]",
            "pinned 4 [4]",
            "pinned 5 -https://deep.example/",
            "pinned 0 [Other Bookmarks (Browser)]",
            "pinned 1 -https://other.example/",
        ];
        assert_eq!(fixture.sidebar(1), expected);
        assert_eq!(fixture.bring("chrome", "chrome", "bookmarks"), Ok(0));
        assert_eq!(fixture.sidebar(1).len(), expected.len());
    }

    #[test]
    fn a_session_opens_its_tabs_and_keeps_its_pins_and_groups() {
        let fixture = Fixture::new("session");
        fixture.write(
            "chrome/Sessions/Session_1",
            include_bytes!("../../../lilo-store/fuzz/corpus/session/Session"),
        );
        assert_eq!(fixture.bring("chrome", "chrome", "tabs"), Ok(4));
        assert_eq!(
            fixture.sidebar(1),
            [
                "pinned 0 -https://mail.example/",
                "unpinned 0 [Work]",
                "unpinned 1 https://docs.example/",
                "unpinned 1 https://sheets.example/",
                "unpinned 0 https://news.example/",
            ]
        );
    }

    #[test]
    fn arc_spaces_are_found_again_by_name_with_the_favorites_in_each() {
        let fixture = Fixture::new("arc");
        fixture.write(
            "Arc/StorableSidebar.json",
            include_bytes!("../../../lilo-store/fuzz/corpus/arc/sidebar.json"),
        );
        let tabs = || fixture.bring("arc", "Arc/User Data/Default", "tabs");
        // Four tabs of Work, and the two favorites in each of the three spaces.
        assert_eq!(tabs(), Ok(10));
        assert_eq!(tabs(), Ok(0));
        let spaces: Vec<_> = fixture
            .core
            .home
            .index()
            .spaces()
            .iter()
            .map(|space| {
                (
                    space.id,
                    space.props.name.to_string(),
                    space.props.icon.to_string(),
                )
            })
            .collect();
        let names: Vec<_> = spaces.iter().map(|space| space.1.as_str()).collect();
        // The profile given is Arc's only one here, so it owns every space.
        assert_eq!(names, ["Lilo", "Work", "Home", "Work 2"]);
        assert_eq!(spaces[1].2, "\u{1F4BC}");
        assert!(fixture.sidebar(1).is_empty());
        assert_eq!(
            fixture.sidebar(spaces[1].0),
            [
                "pinned 0 [Docs]",
                "pinned 1 -https://spec.example/",
                "pinned 0 -https://board.example/",
                "unpinned 0 []",
                "unpinned 1 https://left.example/",
                "unpinned 1 https://right.example/",
                "bookmarked 0 -https://mail.example/",
                "bookmarked 0 -https://chat.example/",
            ]
        );
    }

    #[test]
    fn history_arrives_once_with_its_visit_and_a_missing_file_says_why_not() {
        let fixture = Fixture::new("history");
        fixture.write("chrome/Bookmarks", b"{");
        let day = (now_ms() + 11_644_473_600_000 - 86_400_000) * 1000;
        let db = Db::open(&fixture.home.join("chrome/History"), true).unwrap();
        db.exec(&format!(
            "CREATE TABLE urls (id INTEGER PRIMARY KEY, url TEXT, title TEXT, visit_count INTEGER, last_visit_time INTEGER, hidden INTEGER DEFAULT 0);
             INSERT INTO urls VALUES (1, 'https://read.example/', 'Read', 7, {day}, 0);"
        ))
        .unwrap();
        drop(db);
        for _ in 0..2 {
            assert_eq!(fixture.bring("chrome", "chrome", "history"), Ok(1));
        }
        let entries = fixture.core.history.lock().unwrap().recent_entries(10);
        assert_eq!(entries.len(), 1);
        assert_eq!(
            (entries[0].title.as_str(), entries[0].visit_count),
            ("Read", 7)
        );
        let failed = fixture.bring("chrome", "chrome", "bookmarks");
        assert_eq!(failed, Err("other".into()));
        assert!(fixture.bring("chrome", "nowhere", "history").is_err());
    }

    #[test]
    fn a_cookie_keeps_its_scope_and_age_and_an_expired_one_stays_behind() {
        let read = |row: &str| cookie(&json::parse(row).unwrap(), 1000.0);
        let host = read(r#"{"domain":"a.example","name":"n","value":"v","path":"/","secure":false,"sameSite":"none","created":900}"#).unwrap();
        assert!(host.host_only && host.same_site == SameSite::Unspecified);
        assert_eq!((host.expiry, host.created), (0.0, 900.0));
        let wide = read(r#"{"domain":".a.example","name":"n","value":"v","path":"/","secure":true,"sameSite":"none","expires":2000,"created":5000}"#).unwrap();
        assert!(!wide.host_only && wide.same_site == SameSite::None);
        assert_eq!((wide.expiry, wide.created), (2000.0, 1.0));
        assert_eq!(
            read(r#"{"domain":"a.example","name":"n","expires":999}"#),
            None
        );
    }

    /// Values made with OpenSSL under the password `correct horse`.
    #[test]
    fn a_chromium_cookie_opens_with_the_browsers_password_alone() {
        const DIGESTED: &str = "763130e3ca20d485dc9362afb7f2bc194f6b4458513d7274a3d11910dfaa0b11f0f98de191461217af02631b6c11deb8e2a5c0";
        const PLAIN: &str = "763130cd7a9234a59837efd7de72dfc84b7ecf";
        const FOREIGN: &str = "763130ffb4a00f790fdd15d6e01cb5c8af7cb2";
        let fixture = Fixture::new("cookies");
        let read = |name: &str, rows: &[(&str, &str, &str)], password: Result<&str, &str>| {
            let dir = fixture.home.join(name);
            std::fs::create_dir_all(dir.join("Network")).unwrap();
            let db = Db::open(&dir.join("Network/Cookies"), true).unwrap();
            db.exec(
                "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT); INSERT INTO meta VALUES ('version', '24');
                 CREATE TABLE cookies (host_key TEXT, name TEXT, value TEXT, encrypted_value BLOB, path TEXT,
                   expires_utc INTEGER, is_secure INTEGER, is_httponly INTEGER, samesite INTEGER, creation_utc INTEGER);",
            )
            .unwrap();
            for (domain, value, encrypted) in rows {
                db.exec(&format!(
                    "INSERT INTO cookies VALUES ('{domain}', 'sid', '{value}', x'{encrypted}', '/', 0, 1, 1, 0, 0);"
                ))
                .unwrap();
            }
            drop(db);
            let string = |text: String| Value::String(text.into());
            let payload = Value::Object(vec![
                ("dir".into(), string(dir.to_string_lossy().into_owned())),
                ("kinds".into(), Value::Array(vec![string("cookies".into())])),
            ]);
            let mut reply = Vec::new();
            import::run("chromium", &payload, &mut reply).unwrap();
            let asked = std::cell::Cell::new(false);
            let password = || {
                asked.set(true);
                password.map(str::to_owned).map_err(str::to_owned)
            };
            let found = cookies(&json::parse(&reply).unwrap(), 1000.0, password);
            let values = found.map(|found| {
                let values = found.iter().map(|cookie| cookie.value.to_string());
                values.collect::<Vec<_>>()
            });
            (values, asked.get())
        };
        let mixed = [
            (".a.example", "", DIGESTED),
            ("b.example", "", PLAIN),
            ("c.example", "", FOREIGN),
            ("d.example", "own", ""),
            ("e.example", "", ""),
        ];
        let values = ["signed in", "signed in", "own", ""].map(str::to_owned);
        assert_eq!(
            read("mixed", &mixed, Ok("correct horse")),
            (Ok(values.to_vec()), true)
        );
        assert_eq!(
            read("wrong", &mixed[..2], Ok("battery")),
            (Err("other".into()), true)
        );
        assert_eq!(
            read("refused", &mixed, Err("keychain")),
            (Err("keychain".into()), true)
        );
        let open = (Ok(vec!["own".into(), String::new()]), false);
        assert_eq!(read("open", &mixed[3..], Err("unasked")), open);
    }

    #[test]
    fn a_profile_and_its_space_are_found_by_name() {
        let fixture = Fixture::new("named");
        let home = &fixture.core.home;
        assert_eq!(home.profile_named("Chrome Work"), None);
        let (id, _) = home.create_profile("Chrome Work", None);
        assert_eq!(home.profile_named("Chrome Work"), Some(id));
        let space = fixture.core.space_named("Work").unwrap();
        assert_ne!(space, 1);
        assert_eq!(fixture.core.space_named(" Work ").unwrap(), space);
    }

    #[test]
    fn a_plain_cookie_comes_before_the_secure_one_that_would_keep_it_out() {
        let reply = json::parse(
            r#"{"cookies":[
                {"domain":"www.example.com","name":"id","value":"1","path":"/","secure":true},
                {"domain":".example.com","name":"id","value":"2","path":"/","partition":"https://top.example"},
                {"domain":".localhost","name":"id","value":"3","path":"/"}]}"#,
        );
        let cookies = cookies(&reply.unwrap(), 0.0, || Err("asked".into())).unwrap();
        let found: Vec<_> = cookies
            .iter()
            .map(|c| (&*c.domain, c.host_only, &*c.partition))
            .collect();
        assert_eq!(
            found,
            [
                (".example.com", false, "https://top.example"),
                ("localhost", true, ""),
                ("www.example.com", true, "")
            ]
        );
    }
}
