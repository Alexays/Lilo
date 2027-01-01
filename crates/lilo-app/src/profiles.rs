use super::{
    Core, EngineConfig, EngineHandle, Host, Id, OwnedProfile, ProfileConfig, ProfileHandle, Result,
    WindowApp, addons, chrome, filters, parse_id, served, spotlight,
};
use lilo_core::{
    extensions,
    handler::{app::AppCore, tabs::format_id},
    page, session,
};
use std::sync::Arc;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    rc::Rc,
};
use stitch_sdk::{ProfileEvent, ViewState};

pub(super) type Key = Box<dyn Fn(&Path) -> io::Result<[u8; 32]>>;

pub(super) const WEBKIT_MIGRATION_COMPLETED: &str = "webkitMigrationCompleted";

/// Why a one-time WebKit → Stitch migration attempt did not finish.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum MigrationError {
    Denied(String),
    Other(String),
}

/// Resolves the cookie-sealing key at most once per run, passing an existing `Stitch` session
/// folder whenever any profile already has one on disk so a missing or denied Keychain item never
/// generates a fresh key over an unreadable cookie jar. Errors are not cached so the user can retry.
pub(super) struct KeyCache {
    key: Key,
    cached: RefCell<Option<[u8; 32]>>,
}

impl KeyCache {
    pub(super) fn new(key: Key) -> Self {
        Self {
            key,
            cached: RefCell::default(),
        }
    }

    pub(super) fn get(&self, home: &AppCore, session: &Path) -> io::Result<[u8; 32]> {
        if let Some(bytes) = *self.cached.borrow() {
            return Ok(bytes);
        }
        let existing = (!session.exists())
            .then(|| {
                home.profiles()
                    .into_iter()
                    .map(|id| home.profile_dir(id).join("Stitch"))
                    .find(|dir| dir.exists())
            })
            .flatten();
        let target = existing.as_deref().unwrap_or(session);
        let bytes = (self.key)(target)?;
        *self.cached.borrow_mut() = Some(bytes);
        Ok(bytes)
    }
}

/// Profiles that have legacy WebKit cookies or `localStorage` on disk and no Stitch cookie jar yet.
pub(super) fn pending_webkit_profiles(home: &AppCore, webkit: &Path) -> Vec<Id> {
    let stores = webkit.join("WebsiteDataStore");
    home.profiles()
        .into_iter()
        .filter(|&id| {
            let store = stores.join(format_id(id).to_ascii_lowercase());
            let has_webkit = store.join("Cookies/Cookies.binarycookies").is_file()
                || store.join("Origins").is_dir();
            let has_stitch_cookies = home.profile_dir(id).join("Stitch/cookies").exists();
            has_webkit && !has_stitch_cookies
        })
        .collect()
}

/// Returns how many profiles await one-time WebKit → Stitch migration.
/// When `webkit` is present and no profile needs migration (fresh install or already migrated),
/// marks `webkitMigrationCompleted = "true"` silently so future launches skip the check.
pub(super) fn detect_webkit_migration(home: &AppCore, webkit: Option<&Path>) -> usize {
    if home
        .settings
        .get(WEBKIT_MIGRATION_COMPLETED, |value| value == Some("true"))
    {
        return 0;
    }
    let Some(webkit) = webkit else {
        return 0;
    };
    let count = pending_webkit_profiles(home, webkit).len();
    if count == 0 {
        home.settings.set(WEBKIT_MIGRATION_COMPLETED, Some("true"));
    }
    count
}

pub(super) struct Profile {
    pub core: Arc<Core>,
    /// Absent only while one-time WebKit → Stitch migration waits for user confirmation.
    web: RefCell<Option<OwnedProfile>>,
    pub addons: RefCell<addons::Catalog>,
}

impl Profile {
    pub fn web_handle(&self) -> Option<ProfileHandle> {
        self.web.borrow().as_ref().map(OwnedProfile::handle)
    }

    pub fn web_raw(&self) -> Option<u64> {
        self.web.borrow().as_ref().map(|web| web.raw())
    }
}

/// The stores' writer tells when a write failed and when the next one worked, from its own thread.
fn tell_saved(change: &[u8]) {
    if let Some(rest) = change.strip_prefix(br#"{"saved":"#) {
        let saved = rest.starts_with(b"true");
        WindowApp::post(move || {
            let event = format!(r#"{{"event":"storesSaved","saved":{saved}}}"#);
            chrome::broadcast(event.as_bytes());
        });
    }
}

/// A profile opens the first time a window shows one of its spaces, and stays open until Lilo quits.
pub(super) struct Profiles {
    pub home: Arc<AppCore>,
    key: KeyCache,
    engine: EngineHandle,
    /// Where WebKit kept the stores of the profiles of this folder.
    pub webkit: Option<PathBuf>,
    /// Where the programs Lilo comes with are.
    pub helpers: PathBuf,
    open: RefCell<Vec<Rc<Profile>>>,
    private: RefCell<HashMap<Id, (Arc<Core>, OwnedProfile)>>,
    /// Waiting for user confirmation before querying Keychain and bringing over legacy WebKit data.
    migration_pending: Cell<bool>,
    /// Profiles with legacy WebKit data waiting to migrate.
    migration_count: Cell<usize>,
    /// User skipped migration or declined Keychain for this run: open sessions in memory without touching Keychain.
    ephemeral_only: Cell<bool>,
}

impl Profiles {
    pub fn open(home: Arc<AppCore>, key: Key, webkit: Option<PathBuf>) -> Result<Self> {
        let helpers: PathBuf = match std::env::var_os("LILO_HELPERS") {
            Some(path) => path.into(),
            None => std::env::current_exe()?.with_file_name(""),
        };
        let engine = EngineHandle::create(&EngineConfig::new(
            &helpers.join("stitch-helper"),
            &helpers.join("stitch-media"),
            &helpers.join("stitch-rtc"),
            &helpers.join("stitch-gpu"),
        ))?;
        home.sweep();
        let pending_count = detect_webkit_migration(&home, webkit.as_deref());
        Ok(Self {
            home,
            key: KeyCache::new(key),
            webkit,
            engine,
            helpers,
            open: RefCell::default(),
            private: RefCell::default(),
            migration_pending: Cell::new(pending_count > 0),
            migration_count: Cell::new(pending_count),
            ephemeral_only: Cell::new(false),
        })
    }

    pub const fn migration_pending(&self) -> bool {
        self.migration_pending.get()
    }

    pub const fn migration_profiles(&self) -> usize {
        self.migration_count.get()
    }

    pub const fn ephemeral_only(&self) -> bool {
        self.ephemeral_only.get()
    }

    fn attach_web(&self, profile: &Profile) -> Result<()> {
        if profile.web.borrow().is_some() {
            return Ok(());
        }
        let core = &profile.core;
        let owner = Arc::downgrade(core);
        let events = move |mut event: ProfileEvent| {
            let Some(core) = owner.upgrade() else { return };
            core.download_events(None, &mut event.events);
            addons::receive(event);
        };
        if self.ephemeral_only.get() {
            let web = Self::create(
                core,
                self.home.dir(),
                &self.engine,
                None,
                false,
                &[],
                events,
            )?;
            *profile.web.borrow_mut() = Some(web);
            return Ok(());
        }
        let session = core.dir().join("Stitch");
        // Stitch replaces this file whole and synced, even when all is cleared: until it is there, nothing was kept.
        let unused = matches!(session.join("cookies").try_exists(), Ok(false));
        let cookie_key = self.key.get(&self.home, &session)?;
        let web = Self::create(
            core,
            self.home.dir(),
            &self.engine,
            Some(&session),
            false,
            &cookie_key,
            events,
        )?;
        *profile.web.borrow_mut() = Some(web);
        if let Some(webkit) = &self.webkit {
            // Its mark has to be there before Stitch writes the cookies, which end the first open.
            core.bring_webkit_local_storage(webkit, unused);
            if unused {
                core.bring_webkit_cookies(webkit);
            }
        }
        Ok(())
    }

    fn open_one(&self, id: Id) -> Result<Profile> {
        let home = &self.home;
        let core = Arc::new(Core::open_profile(home, id, move |change| {
            tell_saved(change);
            if change.starts_with(br#"{"bookmarks":"#) {
                spotlight::look(id);
            }
        })?);
        let addons = RefCell::new(addons::Catalog::open(home, id));
        let profile = Profile {
            core,
            web: RefCell::new(None),
            addons,
        };
        if !self.migration_pending.get() {
            self.attach_web(&profile)?;
        }
        Ok(profile)
    }

    /// Resolves the single Keychain key once, attaches all already-opened profiles, migrates every
    /// other profile with pending WebKit data in one shot, and marks migration complete.
    /// Leaves state untouched on Keychain denial/error so the user can retry or continue without cookies.
    pub fn run_webkit_migration(&self) -> std::result::Result<(), MigrationError> {
        if !self.migration_pending.get() {
            return Ok(());
        }
        let first = self.home.first_profile();
        let probe = self.home.profile_dir(first).join("Stitch");
        if let Err(err) = self.key.get(&self.home, &probe) {
            return Err(if err.kind() == io::ErrorKind::PermissionDenied {
                MigrationError::Denied(err.to_string())
            } else {
                MigrationError::Other(err.to_string())
            });
        }
        self.ephemeral_only.set(false);
        // Profiles attach their web session only once nothing is pending; a failure makes it pending again, for a retry.
        self.migration_pending.set(false);
        if let Err(err) = self.attach_migrated() {
            self.migration_pending.set(true);
            return Err(MigrationError::Other(err.to_string()));
        }
        self.migration_count.set(0);
        self.home
            .settings
            .set(WEBKIT_MIGRATION_COMPLETED, Some("true"));
        Ok(())
    }

    fn attach_migrated(&self) -> Result<()> {
        for profile in self.opened() {
            self.attach_web(&profile)?;
        }
        if let Some(webkit) = &self.webkit {
            for id in pending_webkit_profiles(&self.home, webkit) {
                self.load(id, false)?;
            }
        }
        Ok(())
    }

    /// Dismisses WebKit migration for this run without querying Keychain or marking it complete.
    /// Sessions run in memory so the next launch can still offer a clean migration.
    pub fn skip_webkit_migration(&self) -> Result<()> {
        if !self.migration_pending.get() {
            return Ok(());
        }
        self.ephemeral_only.set(true);
        self.migration_pending.set(false);
        self.migration_count.set(0);
        for profile in self.opened() {
            self.attach_web(&profile)?;
        }
        Ok(())
    }

    pub fn opened(&self) -> Vec<Rc<Profile>> {
        self.open.borrow().clone()
    }

    /// The profile, opened if it was not. Its extensions start with it when `resume`.
    pub fn load(&self, id: Id, resume: bool) -> Result<Rc<Profile>> {
        let known = |p: &&Rc<Profile>| p.core.profile_id() == id;
        let existing = self.open.borrow().iter().find(known).map(Rc::clone);
        if let Some(profile) = existing {
            if resume && !self.migration_pending.get() && !profile.addons.borrow().started {
                self.sync_addons(&profile, true);
                spotlight::look(id);
            }
            return Ok(profile);
        }
        let profile = Rc::new(self.open_one(id)?);
        if resume && !self.migration_pending.get() {
            self.sync_addons(&profile, true);
            spotlight::look(id);
        }
        self.open.borrow_mut().push(Rc::clone(&profile));
        Ok(profile)
    }

    /// Ends the session of a profile that shows nothing.
    pub fn end(&self, id: Id) {
        let mut open = self.open.borrow_mut();
        let ended = open.iter().position(|p| p.core.profile_id() == id);
        let ended = ended.map(|at| open.remove(at));
        drop(open);
        if let Some(profile) = ended {
            profile.core.stop_downloads(None, false);
            if let Some(raw) = profile.web_raw() {
                session::end(raw);
            }
            // Its folder is about to go, so nothing may write there any more.
            if let Some(profile) = Rc::into_inner(profile)
                && let Some(web) = profile.web.into_inner()
            {
                web.close();
            }
        }
    }

    /// The private spaces of a profile, with their sessions.
    pub fn privates(&self, profile: &Profile) -> Vec<(Id, u64)> {
        let private = self.private.borrow();
        let mine = private
            .iter()
            .filter(|(_, (core, _))| Arc::ptr_eq(core, &profile.core));
        mine.map(|(&space, (_, web))| (space, web.raw())).collect()
    }

    /// The opened profile with the session `raw`, and its private space when that is whose session it is.
    pub fn named(&self, raw: u64) -> Option<(Rc<Profile>, Option<Id>)> {
        self.opened().into_iter().find_map(|profile| {
            if profile.web_raw() == Some(raw) {
                return Some((profile, None));
            }
            let spaces = self.privates(&profile);
            let space = spaces.iter().find(|(_, private)| *private == raw)?.0;
            Some((profile, Some(space)))
        })
    }

    /// The session of `profile`, or of its private space.
    pub fn session(
        &self,
        profile: &Profile,
        private: Option<Id>,
    ) -> stitch_sdk::Result<ProfileHandle> {
        let Some(space) = private else {
            return profile.web_handle().ok_or(stitch_sdk::Error::Invalid);
        };
        let open = self.private.borrow();
        open.get(&space)
            .map(|(_, web)| web.handle())
            .ok_or(stitch_sdk::Error::Invalid)
    }

    fn create(
        core: &Core,
        root: &Path,
        engine: &EngineHandle,
        directory: Option<&Path>,
        is_private: bool,
        cookie_key: &[u8],
        events: impl Fn(ProfileEvent) + Send + Sync + 'static,
    ) -> Result<OwnedProfile> {
        let languages = WindowApp::languages();
        let tags: Vec<&str> = languages.iter().map(String::as_str).collect();
        let mut config = ProfileConfig {
            directory,
            cookie_key,
            languages: &tags,
            ..ProfileConfig::default()
        };
        config.options.remote = true;
        config.options.extension_host = true;
        config.options.incognito = is_private;
        config.options.restore_session_cookies = core
            .settings
            .get("emptyWindowOnLaunch", |value| value != Some("true"));
        let profile = ProfileHandle::create_with(engine, &config, events)?;
        extensions::register_profile(profile.raw(), is_private, (!is_private).then_some(core));
        session::configure(core, profile.raw(), languages);
        filters::start(&core.settings, root, profile.raw());
        Ok(profile)
    }

    /// A session of Lilo's own, in memory, that reaches this Mac alone unless `remote`.
    pub fn tool(&self, remote: bool) -> stitch_sdk::Result<OwnedProfile> {
        let mut config = ProfileConfig::default();
        config.options.remote = remote;
        ProfileHandle::create_with(&self.engine, &config, |_| {})
    }

    pub fn own_page(&self, served: served::Served, state: ViewState) -> Result<page::Hosted> {
        served::open(&self.engine, served, state)
    }

    /// Opens the session of a new private space.
    pub fn start(&self, core: &Arc<Core>) -> Result<Id> {
        let id = core.with_tabs(lilo_store::tabs::Tabs::fresh_id);
        let owner = Arc::downgrade(core);
        let profile = Self::create(
            core,
            self.home.dir(),
            &self.engine,
            None,
            true,
            &[],
            move |mut event| {
                if let Some(core) = owner.upgrade() {
                    core.download_events(Some(id), &mut event.events);
                    addons::receive(event);
                }
            },
        )?;
        core.open_private(id, profile.handle());
        self.private
            .borrow_mut()
            .insert(id, (Arc::clone(core), profile));
        Ok(id)
    }

    pub fn owns(&self, id: Id) -> bool {
        self.private.borrow().contains_key(&id)
    }

    pub fn retire(&self, id: Id) {
        let retired = self.private.borrow_mut().remove(&id);
        if let Some((core, profile)) = retired {
            core.close_private(id);
            session::end(profile.raw());
        }
    }

    /// Saves every open profile, then ends their sessions. Returns the first failure.
    pub fn close(&self) -> io::Result<()> {
        let mut result = Ok(());
        for profile in self.open.borrow().iter() {
            profile.core.stop_downloads(None, true);
            let saved = profile.core.save_session();
            result = result.and(saved);
        }
        page::clear();
        let spaces: Vec<Id> = self.private.borrow().keys().copied().collect();
        for space in spaces {
            self.retire(space);
        }
        for profile in self.open.borrow().iter() {
            if let Some(raw) = profile.web_raw() {
                session::end(raw);
            }
        }
        result
    }
}

impl Host {
    pub(super) fn core(&self) -> Arc<Core> {
        Arc::clone(&self.profile.borrow().core)
    }

    /// The session of the window's profile, or of its private space.
    pub(super) fn session(&self, private: Option<Id>) -> stitch_sdk::Result<ProfileHandle> {
        self.app.profiles.session(&self.profile.borrow(), private)
    }

    /// The window shows a space of `next` now.
    fn adopt(&self, next: Rc<Profile>) -> io::Result<()> {
        if Rc::ptr_eq(&next, &self.profile.borrow()) {
            return Ok(());
        }
        let old = self.profile.replace(next);
        old.core.leave_window(self.id)
    }

    pub(super) fn private_space(&self) -> Option<Id> {
        self.core().private_space(self.id)
    }

    /// The profile the space editor names, or asks for by a name.
    pub(super) fn requested_profile(&self, payload: &super::Value<'_>) -> Option<Id> {
        let text = |key| {
            let value = payload.get(key).and_then(super::Value::as_str);
            value.filter(|v| !v.trim().is_empty())
        };
        let home = &self.app.profiles.home;
        if let Some(name) = text("newProfileName") {
            let (id, event) = home.create_profile(name, text("newProfileColor"));
            chrome::broadcast(&event);
            Some(id)
        } else {
            let known = |id: &Id| home.has_profile(*id);
            text("profileId").and_then(parse_id).filter(known)
        }
    }

    pub(super) fn select_space(
        &self,
        action: &str,
        payload: &super::Value<'_>,
        id: Option<Id>,
    ) -> Result<bool> {
        let create = action == "createSpace";
        let owner = if create {
            self.requested_profile(payload)
        } else {
            id.and_then(|id| self.app.profiles.home.space_profile(id))
        };
        let profiles = &self.app.profiles;
        let owner = owner.map_or_else(|| Ok(self.profile()), |id| profiles.load(id, true))?;
        let started = create && payload.get("isPrivate").is_some_and(super::Value::truthy);
        let private = if started {
            let space = profiles.start(&owner.core)?;
            profiles.sync_addons(&owner, false);
            Some(space)
        } else {
            id.filter(|&space| !create && profiles.owns(space))
        };
        let result = owner.core.change_space(self.id, action, payload, private);
        if matches!(result, Ok(true)) {
            self.adopt(owner)?;
        } else if started && let Some(space) = private {
            profiles.retire(space);
        }
        Ok(result?)
    }
}

impl super::Browser {
    pub fn private_space(&self) -> Option<Id> {
        self.front().private_space()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn temp_home(name: &str) -> (PathBuf, AppCore) {
        let dir = std::env::temp_dir().join(format!("lilo-profiles-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let home = AppCore::open(&dir).unwrap();
        (dir, home)
    }

    #[test]
    fn key_cache_queries_keychain_at_most_once_across_profiles() {
        let (dir, home) = temp_home("cache-once");
        let (p1, _) = home.create_profile("Personal", None);
        let (p2, _) = home.create_profile("Work", None);
        let calls = Rc::new(Cell::new(0usize));
        let calls_ref = Rc::clone(&calls);
        let expected = [42u8; 32];
        let cache = KeyCache::new(Box::new(move |_| {
            calls_ref.set(calls_ref.get() + 1);
            Ok(expected)
        }));

        let first = cache
            .get(&home, &home.profile_dir(p1).join("Stitch"))
            .unwrap();
        let second = cache
            .get(&home, &home.profile_dir(p2).join("Stitch"))
            .unwrap();
        let third = cache
            .get(&home, &home.profile_dir(p1).join("Stitch"))
            .unwrap();
        assert_eq!(first, expected);
        assert_eq!(second, expected);
        assert_eq!(third, expected);
        assert_eq!(calls.get(), 1);

        drop(home);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn key_cache_passes_existing_stitch_dir_from_another_profile() {
        let (dir, home) = temp_home("existing-stitch");
        let (p1, _) = home.create_profile("Existing", None);
        let (p2, _) = home.create_profile("New", None);
        let existing_stitch = home.profile_dir(p1).join("Stitch");
        std::fs::create_dir_all(&existing_stitch).unwrap();

        let seen = Rc::new(RefCell::new(Vec::new()));
        let seen_ref = Rc::clone(&seen);
        let cache = KeyCache::new(Box::new(move |session| {
            seen_ref.borrow_mut().push(session.to_path_buf());
            Ok([9u8; 32])
        }));

        // Opening p2 (no Stitch dir yet) must pass p1's existing Stitch dir so profile_key never
        // generates a fresh key over an unreadable cookie jar.
        let _ = cache
            .get(&home, &home.profile_dir(p2).join("Stitch"))
            .unwrap();
        assert_eq!(seen.borrow().as_slice(), &[existing_stitch]);

        drop(home);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn key_cache_does_not_cache_errors_and_allows_retry() {
        let (dir, home) = temp_home("retry");
        let (p1, _) = home.create_profile("Default", None);
        let session = home.profile_dir(p1).join("Stitch");
        let attempts = Rc::new(Cell::new(0usize));
        let attempts_ref = Rc::clone(&attempts);
        let cache = KeyCache::new(Box::new(move |_| {
            let n = attempts_ref.get() + 1;
            attempts_ref.set(n);
            if n == 1 {
                Err(io::Error::from(io::ErrorKind::PermissionDenied))
            } else {
                Ok([7u8; 32])
            }
        }));

        let err = cache.get(&home, &session).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(attempts.get(), 1);

        let key = cache.get(&home, &session).unwrap();
        assert_eq!(key, [7u8; 32]);
        assert_eq!(attempts.get(), 2);

        // Subsequent call uses the cached key without calling again.
        assert_eq!(cache.get(&home, &session).unwrap(), [7u8; 32]);
        assert_eq!(attempts.get(), 2);

        drop(home);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn detect_webkit_migration_skips_fresh_install_and_already_migrated() {
        let (dir, home) = temp_home("fresh");
        let webkit = dir.join("webkit");
        std::fs::create_dir_all(&webkit).unwrap();

        // Fresh install: no profiles / no WebKit data -> 0 pending, marked complete silently.
        assert_eq!(detect_webkit_migration(&home, Some(&webkit)), 0);
        assert!(
            home.settings
                .get(WEBKIT_MIGRATION_COMPLETED, |v| v == Some("true"))
        );

        // Reset flag and add a profile that ALREADY has Stitch/cookies alongside legacy WebKit data.
        home.settings.set(WEBKIT_MIGRATION_COMPLETED, None);
        let (p1, _) = home.create_profile("Default", None);
        let store = webkit
            .join("WebsiteDataStore")
            .join(format_id(p1).to_ascii_lowercase());
        std::fs::create_dir_all(store.join("Cookies")).unwrap();
        std::fs::write(store.join("Cookies/Cookies.binarycookies"), b"cook").unwrap();
        let stitch = home.profile_dir(p1).join("Stitch");
        std::fs::create_dir_all(&stitch).unwrap();
        std::fs::write(stitch.join("cookies"), b"sealed").unwrap();

        assert_eq!(detect_webkit_migration(&home, Some(&webkit)), 0);
        assert!(
            home.settings
                .get(WEBKIT_MIGRATION_COMPLETED, |v| v == Some("true"))
        );

        drop(home);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn detect_webkit_migration_finds_legacy_cookies_and_origins_until_completed() {
        let (dir, home) = temp_home("upgrade");
        let webkit = dir.join("webkit");
        let (p1, _) = home.create_profile("Personal", None);
        let (p2, _) = home.create_profile("Work", None);
        let (p3, _) = home.create_profile("Empty", None);
        let _ = p3;

        // p1 has legacy Cookies.binarycookies
        let store1 = webkit
            .join("WebsiteDataStore")
            .join(format_id(p1).to_ascii_lowercase());
        std::fs::create_dir_all(store1.join("Cookies")).unwrap();
        std::fs::write(store1.join("Cookies/Cookies.binarycookies"), b"cook").unwrap();

        // p2 has legacy Origins/ (localStorage)
        let store2 = webkit
            .join("WebsiteDataStore")
            .join(format_id(p2).to_ascii_lowercase());
        std::fs::create_dir_all(store2.join("Origins")).unwrap();

        // None webkit -> 0
        assert_eq!(detect_webkit_migration(&home, None), 0);
        // With webkit -> 2 profiles pending, completion flag still unset
        assert_eq!(detect_webkit_migration(&home, Some(&webkit)), 2);
        assert!(
            home.settings
                .get(WEBKIT_MIGRATION_COMPLETED, |v| v.is_none())
        );

        // Once marked complete, subsequent launch returns 0.
        home.settings.set(WEBKIT_MIGRATION_COMPLETED, Some("true"));
        assert_eq!(detect_webkit_migration(&home, Some(&webkit)), 0);

        drop(home);
        let _ = std::fs::remove_dir_all(dir);
    }
}
