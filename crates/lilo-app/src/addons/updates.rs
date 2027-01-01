//! The packages of the Chrome Web Store, and the newer versions of the extensions it gave: looked for when the user asks,
//! at launch and as a window takes the focus.
use super::{
    Addon, Catalog, Id, Manifest, Path, PathBuf, Result, Value,
    calls::acknowledge,
    manifest::{EVERY_SITE, strings, warnings},
    now, object, put, string,
};
use crate::{profiles::Profile, updates::back, windows::App, words::say};
use lilo_core::outside::outside;
use std::{fmt::Write, fs, rc::Rc, sync::mpsc, thread};
use stitch_sdk::{ProfileHandle, json, unpack_extension};

const SERVICE: &str = "https://clients2.google.com/service/update2/crx";
/// The Chrome the engine names itself, which the store picks a package for.
const CHROME: &str = "156.0.0.0";
/// Extensions one request asks of, so that its address stays short.
const BATCH: usize = 25;
/// The largest answer and package read, in bytes.
const ANSWER: usize = 1 << 20;
const PACKAGE: usize = 256 << 20;
/// On unless "false": what a look finds is installed, not only listed.
const AUTOMATIC: &str = "autoUpdateExtensions";
/// When the store last answered, in seconds since 1970.
const LOOKED: &str = "extensionUpdateLastCheck";
/// How long a look holds, in seconds, as in Chrome.
const PACE: f64 = 5. * 3600.;

/// The look under way, or how the last one ended.
#[derive(Default)]
pub(super) struct Look {
    checking: bool,
    updated: i32,
    failed: i32,
    /// When it began, in seconds since 1970, whether or not the store answered.
    began: f64,
}

/// What the store is asked for, told on the app's thread and got on another.
pub(super) struct Package {
    pub id: String,
    url: String,
    /// See `Outside::store_key`.
    key: String,
}

/// An extension the store gave.
struct Copy {
    owner: Id,
    package: Package,
    version: String,
    /// The version whose new permissions the user refused.
    declined: Option<String>,
    store: PathBuf,
    /// See `Addon::prepared`.
    prepared: bool,
}

/// Whether the dotted version `a` comes after `b`; a part that is not there counts as 0.
pub(super) fn newer(a: &str, b: &str) -> bool {
    let parts = |version: &str| {
        let parts = version.split('.').map(|part| part.parse().unwrap_or(0));
        let mut parts: Vec<u64> = parts.collect();
        while parts.last() == Some(&0) {
            parts.pop();
        }
        parts
    };
    parts(a) > parts(b)
}

fn check_url(copies: &[Copy]) -> String {
    let mut url = format!("{SERVICE}?response=updatecheck&prodversion={CHROME}&acceptformat=crx3");
    for copy in copies {
        url.push_str("&x=");
        for byte in format!("id={}&v={}&uc", copy.package.id, copy.version).bytes() {
            if byte.is_ascii_alphanumeric() {
                url.push(byte.into());
            } else {
                let _ = write!(url, "%{byte:02X}");
            }
        }
    }
    url
}

fn package_url(id: &str) -> String {
    // Without a platform the service answers nothing.
    format!(
        "{SERVICE}?response=redirect&os=mac&arch=x86-64&nacl_arch=x86-64&prod=chromecrx&prodchannel=stable\
         &prodversion={CHROME}&acceptformat=crx3&x=id%3D{id}%26installsource%3Dondemand%26uc"
    )
}

/// Whether an identifier is one the store gives.
pub(super) fn is_store_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| matches!(b, b'a'..=b'p'))
}

/// Whether a look at `at` is old, or the clock went back.
fn due(at: f64, now: f64) -> bool {
    !(0. ..PACE).contains(&(now - at))
}

/// The newest version of each extension the service has one for.
fn versions(answer: &str) -> Vec<(&str, &str)> {
    // The space keeps `version` from being read inside `prodversionmin`.
    fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
        let (_, value) = tag.split_once(&format!(" {name}=\""))?;
        Some(value.split_once('"')?.0)
    }
    let apps = answer.split("<app").skip(1).filter_map(|app| {
        let (_, check) = app.split_once("<updatecheck")?;
        (attribute(check, "status")? == "ok")
            .then(|| Some((attribute(app, "appid")?, attribute(check, "version")?)))
            .flatten()
    });
    apps.collect()
}

/// Gets a file of the web, on a thread that may wait.
fn get(session: ProfileHandle, url: &str, limit: usize) -> Option<Vec<u8>> {
    let (tell, told) = mpsc::channel();
    let done =
        move |found: std::result::Result<stitch_sdk::Fetched, _>| drop(tell.send(found.ok()));
    session.fetch(url, limit, done).ok()?;
    let found = told.recv().ok()??;
    (found.status == 200).then_some(found.body)
}

impl Package {
    pub fn new(id: &str) -> Self {
        let outside = outside();
        Self {
            id: id.to_owned(),
            url: outside.address(&package_url(id)).into_owned(),
            key: outside.store_key(),
        }
    }

    /// Gets the newest one and unpacks it at `staged`, in the folder of the copies; false unless the store signed it.
    pub fn unpack(&self, session: ProfileHandle, staged: &Path) -> bool {
        let Some(package) = get(session, &self.url, PACKAGE) else {
            return false;
        };
        let crx = staged.with_extension("crx");
        let _ = fs::remove_dir_all(staged);
        let unpacked = fs::write(&crx, package)
            .map_err(|error| error.to_string())
            .and_then(|()| unpack_extension(&crx, staged));
        let _ = fs::remove_file(&crx);
        unpacked.is_ok_and(|new| new.id == self.id && (new.from_store || self.trusts(staged)))
    }

    /// Whether the developer who signed what `staged` holds has the key trusted beside the store's.
    fn trusts(&self, staged: &Path) -> bool {
        // The engine writes there the key it verified.
        let manifest = fs::read(staged.join("manifest.json")).unwrap_or_default();
        let manifest = json::parse(&manifest).unwrap_or(Value::Null);
        !self.key.is_empty() && manifest.get("key").and_then(Value::as_str) == Some(&self.key)
    }
}

/// Asks the store about `copies`, a batch at each of `urls`, then tells the app what to do with each.
fn look(session: ProfileHandle, copies: &[Copy], urls: &[String], automatic: bool) {
    let mut reached = copies.is_empty();
    for (batch, url) in copies.chunks(BATCH).zip(urls) {
        let answer = get(session, url, ANSWER);
        reached |= answer.is_some();
        let answer = answer.map(|answer| String::from_utf8_lossy(&answer).into_owned());
        let latest = answer.as_deref().map(versions);
        for copy in batch {
            let (owner, id) = (copy.owner, copy.package.id.clone());
            let Some(latest) = &latest else {
                back(|app| app.addons.look.borrow_mut().failed += 1);
                continue;
            };
            let found = latest.iter().find(|(known, version)| {
                *known == id
                    && newer(version, &copy.version)
                    && copy.declined.as_deref() != Some(version)
            });
            if found.is_some() && automatic {
                let staged = copy.store.join(format!(".found-{id}"));
                let unpacked = copy.package.unpack(session, &staged);
                back(move |app| app.end_update(owner, &id, &staged, unpacked, false));
                continue;
            }
            let version = found.map_or_else(String::new, |(_, version)| (*version).to_owned());
            back(move |app| {
                let profile = app.profiles.opened().into_iter();
                let mut profile = profile.filter(|profile| profile.core.profile_id() == owner);
                if let Some(profile) = profile.next()
                    && let Some(addon) = profile.addons.borrow_mut().get_mut(&id)
                {
                    addon.available = version;
                }
            });
        }
    }
    back(move |app| {
        if reached {
            app.profiles
                .home
                .settings
                .set(LOOKED, Some(&now().to_string()));
        }
        app.addons.look.borrow_mut().checking = false;
        app.publish_look();
    });
}

impl Addon {
    fn version(&self) -> &str {
        let manifest = self.manifest.as_ref();
        manifest.map_or_else(|| self.text("version"), |manifest| &manifest.version)
    }

    /// Whether the store gave Lilo the copy: never a folder of the user, nor one another service serves.
    pub(super) fn is_store_copy(&self, store: &Path) -> bool {
        is_store_id(&self.id)
            && self.path().starts_with(store)
            && (self.manifest.as_ref()).is_none_or(|manifest| manifest.from_store)
    }

    /// What `new` could do that this version cannot, as the install dialog says it.
    fn added(&self, new: &Manifest) -> Vec<String> {
        let mut permissions = strings(self.access.get("optionalPermissions"));
        let mut hosts = strings(self.access.get("optionalMatchPatterns"));
        if let Some(manifest) = &self.manifest {
            permissions.extend_from_slice(&manifest.permissions);
            hosts.extend_from_slice(&manifest.hosts);
        }
        let every = hosts.iter().any(|host| EVERY_SITE.contains(&host.as_str()));
        let added = |new: &[String], known: &[String]| -> Vec<String> {
            let added = new.iter().filter(|new| !known.contains(new));
            added.cloned().collect()
        };
        let permissions = added(&new.permissions, &permissions);
        let hosts = if every {
            Vec::new()
        } else {
            // Chrome reads no path in a permission, and a Lilo on WebKit wrote each as `/*`.
            let site = |host: &str| {
                let at = host.find("://").map_or(0, |at| at + 3);
                let end = host[at..].find('/').map_or(host.len(), |end| at + end);
                host[..end].to_owned()
            };
            let known: Vec<_> = hosts.iter().map(|host| site(host)).collect();
            let hosts = new.hosts.iter().filter(|host| !known.contains(&site(host)));
            hosts.cloned().collect()
        };
        warnings(&permissions, &hosts)
    }
}

impl Catalog {
    /// The extensions the store updates.
    fn copies(&self) -> impl Iterator<Item = Copy> {
        let mine = self.items.iter();
        let mine = mine.filter(|item| item.is_store_copy(&self.store));
        let owner = self.owner_id;
        mine.map(move |item| {
            let declined = item.access.get("declinedUpdateVersion");
            Copy {
                owner,
                package: Package::new(&item.id),
                version: item.version().to_owned(),
                declined: declined.and_then(Value::as_str).map(str::to_owned),
                store: self.store.clone(),
                prepared: item.prepared,
            }
        })
    }

    /// Gets a clean copy of the extensions a Lilo on WebKit changed. One it cannot get waits for the next launch.
    pub(super) fn reinstall(&self, session: ProfileHandle) {
        let copies: Vec<_> = self.copies().filter(|copy| copy.prepared).collect();
        if copies.is_empty() {
            return;
        }
        thread::spawn(move || {
            for copy in copies {
                let staged = copy.store.join(format!(".clean-{}", copy.package.id));
                let unpacked = copy.package.unpack(session, &staged);
                back(move |app| {
                    app.end_update(copy.owner, &copy.package.id, &staged, unpacked, false);
                });
            }
        });
    }

    /// The state of the updates as the interface takes it.
    pub(super) fn update_check(&self, look: &Look) -> Value<'static> {
        let listed = self.items.iter().filter(|item| !item.available.is_empty());
        let last = self.home.settings.get(LOOKED, |at| at?.parse().ok());
        object(vec![
            ("checking", Value::Bool(look.checking)),
            ("lastCheck", Value::Number(last.unwrap_or_default())),
            ("updated", Value::Int(look.updated)),
            ("available", Value::Number(listed.count() as f64)),
            ("failed", Value::Int(look.failed)),
        ])
    }

    /// Where the version an update replaces waits until the new one runs.
    pub(super) fn replaced(&self, id: &str) -> PathBuf {
        self.store.join(format!(".{id}.update-bak"))
    }

    /// Puts the folder `staged` in place of an extension's.
    fn replace(&mut self, id: &str, staged: &Path) -> Result<()> {
        let replaced = self.replaced(id);
        let addon = self.get(id).ok_or("The extension is gone")?;
        let path = addon.path().to_owned();
        let action = if addon.prepared {
            "reinstall"
        } else {
            "update"
        };
        let _ = fs::remove_dir_all(&replaced);
        fs::rename(&path, &replaced)?;
        if let Err(error) = fs::rename(staged, &path) {
            fs::rename(&replaced, &path)?;
            return Err(error.into());
        }
        self.read_again(id);
        self.edit(id, |addon| {
            put(&mut addon.access, "declinedUpdateVersion", None);
            addon.pending = addon.enabled().then_some(action);
        });
        Ok(())
    }

    fn read_again(&mut self, id: &str) {
        self.edit(id, |addon| {
            addon.available.clear();
            addon.refresh();
            if let Some(manifest) = &addon.manifest {
                let (name, version) = (string(&manifest.name), string(&manifest.version));
                put(&mut addon.record, "name", Some(name));
                put(&mut addon.record, "version", Some(version));
            }
        });
    }

    /// Ends an update once the new version ran; one that does not run goes, and the version before comes back.
    pub(super) fn settle_update(&mut self, id: &str, runs: bool) {
        let replaced = self.replaced(id);
        if !runs
            && replaced.exists()
            && let Some(path) = self.get(id).map(|addon| addon.path().to_owned())
        {
            let _ = fs::remove_dir_all(&path);
            let _ = fs::rename(&replaced, &path);
            self.read_again(id);
        }
        let _ = fs::remove_dir_all(&replaced);
    }
}

impl App {
    /// Asks the store for newer versions of the extensions of every opened profile.
    pub(super) fn look_for_extension_updates(&self) -> Result<()> {
        if self.profiles.migration_pending() || self.addons.look.borrow().checking {
            return Ok(());
        }
        let session = self.front().ok_or("No window")?.session(None)?;
        let mut copies = Vec::new();
        for profile in self.profiles.opened() {
            let catalog = profile.addons.borrow();
            copies.extend(catalog.copies().filter(|copy| !copy.prepared));
        }
        self.addons.look.replace(Look {
            checking: true,
            began: now(),
            ..Look::default()
        });
        self.publish_look();
        let settings = &self.profiles.home.settings;
        let automatic = settings.get(AUTOMATIC, |on| on != Some("false"));
        let urls = copies.chunks(BATCH).map(check_url);
        let urls: Vec<_> = urls
            .map(|url| outside().address(&url).into_owned())
            .collect();
        thread::spawn(move || look(session, &copies, &urls, automatic));
        Ok(())
    }

    /// Looks by itself when the last look is old, once the launch has let the first window paint.
    pub(crate) fn recheck_extension_updates(&self) -> Result<()> {
        if self.profiles.migration_pending() {
            return Ok(());
        }
        let settings = &self.profiles.home.settings;
        let answered = settings.get(LOOKED, |at| at?.parse().ok());
        let began = self.addons.look.borrow().began;
        if self.started.get() && due(began.max(answered.unwrap_or_default()), now()) {
            self.look_for_extension_updates()?;
        }
        Ok(())
    }

    fn publish_look(&self) {
        for profile in self.profiles.opened() {
            self.publish_addons(&profile);
        }
    }

    /// Installs the newest version of an extension, once the user accepted what it adds.
    pub(super) fn update_extension(profile: &Rc<Profile>, id: &str) {
        let mut catalog = profile.addons.borrow_mut();
        let copy = catalog.copies().find(|copy| copy.package.id == id);
        let Some((copy, addon)) = copy.zip(catalog.get_mut(id)) else {
            drop(catalog);
            return acknowledge(id, "update", Some("Extension update failed"));
        };
        if std::mem::replace(&mut addon.updating, true) {
            return;
        }
        drop(catalog);
        let Some(session) = profile.web_handle() else {
            return acknowledge(id, "update", Some("Extension update failed"));
        };
        thread::spawn(move || {
            let staged = copy.store.join(format!(".asked-{}", copy.package.id));
            let unpacked = copy.package.unpack(session, &staged);
            back(move |app| {
                app.end_update(copy.owner, &copy.package.id, &staged, unpacked, true);
            });
        });
    }

    /// Installs the version unpacked at `staged`, if it was, and counts it or tells the user who asked.
    fn end_update(&self, owner: Id, id: &str, staged: &Path, unpacked: bool, asked: bool) {
        let mut opened = self.profiles.opened().into_iter();
        let profile = opened.find(|profile| profile.core.profile_id() == owner);
        let known = profile
            .as_ref()
            .and_then(|p| Some(p.addons.borrow().get(id)?.prepared));
        let placed = match &profile {
            Some(profile) if unpacked => self.place_update(profile, id, staged, asked),
            _ => Err("Extension update failed".into()),
        };
        let _ = fs::remove_dir_all(staged);
        if !asked && known != Some(true) {
            let mut look = self.addons.look.borrow_mut();
            look.updated += i32::from(matches!(placed, Ok(true)));
            look.failed += i32::from(placed.is_err());
            drop(look);
        }
        let Some(profile) = profile else { return };
        let mut loads = false;
        if let Some(addon) = profile.addons.borrow_mut().get_mut(id) {
            addon.updating &= !asked;
            loads = matches!(placed, Ok(true)) && addon.pending.is_some();
        }
        // What loads now ends in `publish_addons`.
        if !loads {
            if matches!(placed, Ok(true)) {
                profile.addons.borrow_mut().settle_update(id, true);
            }
            if asked {
                let error = placed.err().map(|error| error.to_string());
                acknowledge(id, "update", error.as_deref());
            }
        }
        self.follow_addons(&profile);
    }

    /// False when the version is only listed: it adds permissions, which the user has yet to accept or refused.
    fn place_update(
        &self,
        profile: &Rc<Profile>,
        id: &str,
        staged: &Path,
        asked: bool,
    ) -> Result<bool> {
        let new = Manifest::read(staged)?;
        let mut catalog = profile.addons.borrow_mut();
        let addon = catalog.get_mut(id).ok_or("The extension is gone")?;
        if !addon.prepared && !newer(&new.version, addon.version()) {
            return Err("The store has no newer version".into());
        }
        // The same version asks for nothing new, whatever Lilo made of its manifest.
        let added = if new.version == addon.version() {
            Vec::new()
        } else {
            addon.added(&new)
        };
        if !added.is_empty() && !asked {
            addon.available = new.version;
            return Ok(false);
        }
        if !added.is_empty() {
            let enable = |on| {
                move |addon: &mut Addon| {
                    put(&mut addon.record, "enabled", Some(Value::Bool(on)));
                }
            };
            catalog.edit(id, enable(false));
            drop(catalog);
            self.follow_addons(profile);
            let title = say("%@ needs new permissions").replace("%@", &new.name);
            let mut text = say("The update to version %@ also asks to:");
            text = text.replace("%@", &new.version);
            for warning in added {
                text.push_str("\n- ");
                text.push_str(&warning);
            }
            let (accept, refuse) = (say("Accept and Enable"), say("Keep Disabled"));
            let accepted = outside().confirm(&title, &text, &accept, &refuse)?;
            catalog = profile.addons.borrow_mut();
            if !accepted {
                catalog.edit(id, |addon| {
                    let version = Some(string(&new.version));
                    put(&mut addon.access, "declinedUpdateVersion", version);
                    addon.available.clear();
                });
                return Ok(false);
            }
            catalog.edit(id, enable(true));
        }
        catalog.replace(id, staged)?;
        drop(catalog);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests, *};
    use lilo_core::handler::{app::AppCore, tabs::format_id};
    use std::sync::Arc;

    const ID: &str = "abcdefghijklmnopabcdefghijklmnop";

    #[test]
    fn versions_compare_part_by_part() {
        assert!(newer("1.10", "1.9") && newer("2", "1.9.9") && newer("1.0.1", "1"));
        assert!(!newer("1.0", "1") && !newer("1.9", "1.10") && !newer("", "0.1"));
    }

    #[test]
    fn a_look_holds_five_hours() {
        assert!(due(0., 1e9) && due(1e9 - PACE, 1e9) && due(1e9 + 1., 1e9));
        assert!(!due(1e9 - PACE + 1., 1e9) && !due(1e9, 1e9));
    }

    #[test]
    fn a_package_counts_as_the_stores_only_under_the_key_trusted_with_it() {
        let dir = tests::folder("trusts");
        let staged = tests::extension(&dir, "signed", r#","key":"bWluZQ==""#);
        let plain = tests::extension(&dir, "plain", "");
        let mut package = Package::new(ID);
        assert!(!package.trusts(&staged) && !package.trusts(&plain));
        package.key = "bWluZQ==".into();
        assert!(package.trusts(&staged) && !package.trusts(&plain));
        package.key = "b3RoZXI=".into();
        assert!(!package.trusts(&staged));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_store_is_asked_and_read_as_chrome_does() {
        let copy = Copy {
            owner: 1,
            package: Package::new(ID),
            version: "1.2".into(),
            declined: None,
            store: PathBuf::new(),
            prepared: false,
        };
        let asked = check_url(&[copy]);
        assert!(
            asked.ends_with(&format!("&x=id%3D{ID}%26v%3D1%2E2%26uc")),
            "{asked}"
        );
        assert!(package_url(ID).contains(&format!("&x=id%3D{ID}%26installsource")));
        let answer = format!(
            r#"<gupdate><app appid="{ID}" status="ok"><updatecheck prodversionmin="9" status="ok" version="1.3"/></app>
<app appid="b"><updatecheck status="noupdate" version="7"/></app><app appid="c" status="error"/></gupdate>"#
        );
        assert_eq!(versions(&answer), [(ID, "1.3")]);
    }

    fn catalog(name: &str) -> (PathBuf, Catalog) {
        let dir = tests::folder(name);
        let home = Arc::new(AppCore::open(&dir).unwrap());
        let store = home.profile_dir(tests::PROFILE).join("Extensions");
        for id in [ID, "ponmlkjihgfedcbaponmlkjihgfedcba"] {
            let served = r#","update_url":"https://updates.example/x""#;
            let path = tests::extension(&store, id, if id == ID { "" } else { served });
            let record = format!(
                r#"{{"name":"{id}","version":"1.0","path":"{}","enabled":true}}"#,
                path.display()
            );
            tests::keep(&home, &format!("extension {id}"), &record);
        }
        (store, Catalog::open(&home, tests::PROFILE))
    }

    fn unpacked(store: &Path, version: &str, more: &str) -> PathBuf {
        let staged = tests::extension(store, ".found", more);
        let file = staged.join("manifest.json");
        let manifest = fs::read_to_string(&file).unwrap();
        let version = format!(r#""version":"{version}""#);
        fs::write(&file, manifest.replace(r#""version":"1.0""#, &version)).unwrap();
        staged
    }

    /// What `checkExtensionUpdates` asks about and `updateExtension` puts in place.
    #[test]
    fn an_update_takes_the_place_of_a_store_copy_and_leaves_if_it_does_not_run() {
        let (store, mut catalog) = catalog("update");
        let copies: Vec<_> = catalog.copies().map(|copy| copy.package.id).collect();
        assert_eq!(copies, [ID], "another service serves the other");
        for (version, runs, left) in [("1.1", true, "1.1"), ("1.2", false, "1.1")] {
            let staged = unpacked(&store, version, "");
            catalog.replace(ID, &staged).unwrap();
            assert!(!staged.exists());
            let addon = catalog.get(ID).unwrap();
            assert_eq!((addon.version(), addon.pending), (version, Some("update")));
            catalog.settle_update(ID, runs);
            let addon = catalog.get(ID).unwrap();
            assert_eq!((addon.version(), addon.text("version")), (left, left));
            assert!(!catalog.replaced(ID).exists());
        }
        let known = Catalog::open(&catalog.home, tests::PROFILE);
        assert_eq!(known.get(ID).unwrap().text("version"), "1.1");
        assert_eq!(known.owner, format_id(tests::PROFILE));
    }

    #[test]
    fn a_copy_changed_for_webkit_stays_off_with_its_row_until_a_clean_one_takes_its_place() {
        crate::words::speak(Some("en"));
        let (store, catalog) = catalog("prepared");
        for item in &catalog.items {
            fs::create_dir(item.path().join("_lilo")).unwrap();
        }
        let mut catalog = Catalog::open(&catalog.home, tests::PROFILE);
        assert_eq!(catalog.wanted(false, true), b"[]");
        let rows = catalog.rows(None, 0, -1);
        let why = |at: usize| rows[at].1.get("error").and_then(Value::as_str).unwrap();
        assert!(
            why(0).starts_with("Lilo is downloading it again"),
            "{}",
            why(0)
        );
        assert!(
            why(1).ends_with("Install it again to use it."),
            "{}",
            why(1)
        );
        let copies: Vec<_> = catalog
            .copies()
            .map(|copy| (copy.package.id, copy.prepared))
            .collect();
        assert_eq!(copies, [(ID.to_owned(), true)]);

        let staged = unpacked(&store, "1.0", "");
        catalog.replace(ID, &staged).unwrap();
        let addon = catalog.get(ID).unwrap();
        assert_eq!((addon.prepared, addon.pending), (false, Some("reinstall")));
        let wanted = String::from_utf8(catalog.wanted(false, false)).unwrap();
        assert!(wanted.contains(r#""resume":true"#), "{wanted}");

        // A launch killed between the two moves of the exchange.
        let path = addon.path().to_owned();
        catalog.settle_update(ID, true);
        fs::rename(&path, catalog.replaced(ID)).unwrap();
        let again = Catalog::open(&catalog.home, tests::PROFILE);
        assert!(path.exists() && again.get(ID).unwrap().error.is_empty());
    }

    #[test]
    fn an_update_that_adds_permissions_says_which() {
        crate::words::speak(Some("en"));
        let (store, mut catalog) = catalog("added");
        let more = r#","permissions":["storage","tabs"],"host_permissions":["*://a.example/*"]"#;
        let new = Manifest::read(&unpacked(&store, "2.0", more)).unwrap();
        let addon = catalog.get_mut(ID).unwrap();
        assert_eq!(addon.added(&new).len(), 2);
        let granted = Value::Array(vec![string("<all_urls>")]);
        put(&mut addon.access, "optionalMatchPatterns", Some(granted));
        assert_eq!(
            addon.added(&new),
            ["See the list and content of your open tabs"]
        );
        // A path in a pattern asks for nothing more.
        let hosts = Value::Array(vec![string("*://a.example/*"), string("*://*.b.example/*")]);
        put(&mut addon.access, "optionalMatchPatterns", Some(hosts));
        let more = r#","host_permissions":["*://a.example/mail/*","*://*.b.example/"]"#;
        let new = Manifest::read(&unpacked(&store, "2.0", more)).unwrap();
        assert!(addon.added(&new).is_empty());
        addon.available = "2.0".into();
        let shown = catalog.update_check(&Look::default());
        assert_eq!(shown.get("available").and_then(Value::as_i64), Some(1));
        let row = catalog.get(ID).unwrap().row(true, 1, -1, &store);
        assert_eq!(row.get("availableUpdate"), Some(&string("2.0")));
    }
}
