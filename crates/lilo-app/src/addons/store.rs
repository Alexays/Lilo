//! Extensions the Chrome Web Store gives, asked for by a button of the interface, the store's own page or an import.
use super::{
    Addon, Catalog, Id, Manifest, Path, Result, Value,
    manifest::confirm_install,
    now, object, put, string,
    updates::{Package, is_store_id, newer},
};
use crate::{profiles::Profile, updates::back, windows::App, words::say};
use std::{fs, rc::Rc, thread};

/// Takes how an install ended: no error once the extension runs, an empty one when the user gave it up.
pub(crate) type Done = Box<dyn FnOnce(Option<&str>)>;

/// An extension on its way from the store.
pub(crate) struct Order {
    owner: Id,
    id: String,
    waiting: Vec<Done>,
    /// The profile did not have it: it goes if it does not run.
    new: bool,
}

/// The extensions of the store in a Chromium profile, by id and name. One this engine cannot run is left out.
pub(crate) fn kept_in(profile: &Path) -> Vec<(String, String)> {
    let names = |dir: &Path| {
        let entries = fs::read_dir(dir).into_iter().flatten().flatten();
        entries.map(|entry| entry.file_name().to_string_lossy().into_owned())
    };
    let root = profile.join("Extensions");
    let mut kept: Vec<_> = names(&root)
        .filter(|id| is_store_id(id))
        .filter_map(|id| {
            // Chromium puts `_` and a count after the version.
            let dotted = |version: &str| version.replace('_', ".");
            let newest = names(&root.join(&id)).reduce(|best, version| {
                if newer(&dotted(&version), &dotted(&best)) {
                    version
                } else {
                    best
                }
            });
            let manifest = Manifest::read(&root.join(&id).join(newest?)).ok()?;
            manifest.from_store.then_some((id, manifest.name))
        })
        .collect();
    kept.sort_unstable();
    kept
}

impl Catalog {
    /// Puts the folder `staged` in the profile as the extension `id`, over a copy that does not run; true for one the
    /// profile did not have.
    fn admit(&mut self, id: &str, staged: &Path) -> Result<bool> {
        let manifest = Manifest::read(staged)?;
        let path = self.store.join(id);
        let _ = fs::remove_dir_all(&path);
        fs::rename(staged, &path)?;
        let path = path.to_str().ok_or("Invalid extension path")?;
        let record = object(vec![
            ("name", string(&manifest.name)),
            ("version", string(&manifest.version)),
            ("path", string(path)),
            ("enabled", Value::Bool(true)),
            ("installDate", Value::Number((now() * 1000.).trunc())),
        ]);
        let new = self.get(id).is_none();
        if new {
            let addon = Addon::new(id.to_owned(), Value::Null, Value::Object(Vec::new()));
            self.items.push(addon);
        }
        self.edit(id, |addon| {
            addon.record = record;
            addon.refresh();
            addon.pending = Some("install");
        });
        Ok(new)
    }
}

impl App {
    /// Gets an extension from the store for a profile; with `review`, once the user read what it can do. One already on
    /// its way comes once, and one the profile has is only turned on.
    pub(crate) fn install_from_store(
        &self,
        profile: &Rc<Profile>,
        id: &str,
        review: bool,
        done: Done,
    ) {
        let owner = profile.core.profile_id();
        let mut orders = self.addons.orders.borrow_mut();
        let mut known = orders.iter_mut();
        if let Some(order) = known.find(|order| order.owner == owner && order.id == id) {
            return order.waiting.push(done);
        }
        orders.push(Order {
            owner,
            id: id.to_owned(),
            waiting: vec![done],
            new: false,
        });
        drop(orders);
        let mut catalog = profile.addons.borrow_mut();
        if catalog.get(id).is_some_and(|known| known.error.is_empty()) {
            catalog.edit(id, |addon| {
                put(&mut addon.record, "enabled", Some(Value::Bool(true)));
                addon.pending = Some("install");
            });
            drop(catalog);
            return self.follow_addons(profile);
        }
        let store = catalog.store.clone();
        drop(catalog);
        let Some(session) = profile.web_handle() else {
            return;
        };
        let package = Package::new(id);
        thread::spawn(move || {
            let staged = store.join(format!(".new-{}", package.id));
            let unpacked = fs::create_dir_all(&store).is_ok() && package.unpack(session, &staged);
            back(move |app| app.receive_package(owner, &package.id, &staged, unpacked, review));
        });
    }

    fn receive_package(&self, owner: Id, id: &str, staged: &Path, unpacked: bool, review: bool) {
        let mut opened = self.profiles.opened().into_iter();
        let profile = opened.find(|profile| profile.core.profile_id() == owner);
        let place = |profile: &Rc<Profile>| -> Result<Option<bool>> {
            if !unpacked {
                let error = say("Failed to download extension: %@");
                return Err(error.replace("%@", id).into());
            }
            let manifest = Manifest::read(staged)?;
            if review && !confirm_install(&manifest.name, &manifest.permissions, &manifest.hosts)? {
                return Ok(None);
            }
            profile.addons.borrow_mut().admit(id, staged).map(Some)
        };
        let placed = profile
            .as_ref()
            .map_or_else(|| Err("The profile is closed".into()), place);
        let _ = fs::remove_dir_all(staged);
        match (placed, profile) {
            (Ok(Some(new)), Some(profile)) => {
                let mut orders = self.addons.orders.borrow_mut();
                for order in orders.iter_mut() {
                    order.new |= new && order.owner == owner && order.id == id;
                }
                drop(orders);
                self.follow_addons(&profile);
            }
            (Err(error), _) => drop(self.end_install(owner, id, Some(&error.to_string()))),
            _ => drop(self.end_install(owner, id, Some(""))),
        }
    }

    /// Tells who waits for an extension of the store how its install ended; false when nobody does.
    pub(super) fn end_install(&self, owner: Id, id: &str, error: Option<&str>) -> bool {
        let mut orders = self.addons.orders.borrow_mut();
        let mine = |order: &Order| order.owner == owner && order.id == id;
        let Some(at) = orders.iter().position(mine) else {
            return false;
        };
        let order = orders.swap_remove(at);
        drop(orders);
        let mut opened = self.profiles.opened().into_iter();
        if order.new
            && error.is_some()
            && let Some(profile) = opened.find(|profile| profile.core.profile_id() == owner)
        {
            profile.addons.borrow_mut().remove(id);
            self.follow_addons(&profile);
        }
        for done in order.waiting {
            done(error);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests, *};
    use lilo_core::handler::app::AppCore;
    use std::sync::Arc;

    const ID: &str = "abcdefghijklmnopabcdefghijklmnop";
    const GOOGLE: &str = r#","update_url":"https://clients2.google.com/service/update2/crx""#;

    #[test]
    fn another_browser_offers_the_newest_version_of_what_the_store_gave_it() {
        let dir = tests::folder("kept");
        let version = |id: &str, version: &str, more: &str| {
            tests::extension(&dir.join("Extensions").join(id), version, more);
        };
        for name in ["9.0_0", "10.0_0", "10.0_1"] {
            version(ID, name, GOOGLE);
        }
        version("ponmlkjihgfedcbaponmlkjihgfedcba", "1.0_0", "");
        let served = r#","update_url":"https://updates.example/x""#;
        version("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "1.0_0", served);
        version("Temp", "1.0_0", GOOGLE);
        fs::create_dir(dir.join("Extensions/cccccccccccccccccccccccccccccccc")).unwrap();
        let kept = kept_in(&dir);
        assert_eq!(kept[0], (ID.to_owned(), "10.0_1".to_owned()));
        let ids: Vec<_> = kept.iter().map(|(id, _)| &**id).collect();
        assert_eq!(ids, [ID, "ponmlkjihgfedcbaponmlkjihgfedcba"]);
        assert!(kept_in(&dir.join("nobody")).is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_package_becomes_a_copy_of_the_profile_and_mends_a_broken_one() {
        let dir = tests::folder("admit");
        let home = Arc::new(AppCore::open(&dir).unwrap());
        let mut catalog = Catalog::open(&home, tests::PROFILE);
        let store = catalog.store.clone();
        let staged = || tests::extension(&store, ".new-x", GOOGLE);
        assert!(catalog.admit(ID, &staged()).unwrap());
        assert!(store.join(ID).join("manifest.json").exists() && !store.join(".new-x").exists());
        let known = |home| {
            let catalog = Catalog::open(home, tests::PROFILE);
            let addon = catalog.get(ID).unwrap();
            (
                addon.is_store_copy(&store),
                addon.enabled(),
                addon.private(),
            )
        };
        assert_eq!(known(&home), (true, true, false));

        catalog.edit(ID, |addon| {
            let on = |on| Some(Value::Bool(on));
            put(&mut addon.access, "allowsPrivateAccess", on(true));
        });
        fs::remove_dir_all(store.join(ID)).unwrap();
        assert!(!catalog.admit(ID, &staged()).unwrap());
        assert_eq!(
            known(&home),
            (true, true, true),
            "what the user decided stays"
        );
        assert_eq!(catalog.items.len(), 1);
        let _ = fs::remove_dir_all(dir);
    }
}
