use super::{
    Core, EngineConfig, EngineHandle, Host, Id, OwnedProfile, ProfileConfig, ProfileHandle, Result,
    WindowApp, addons, chrome, filters, parse_id, served, spotlight,
};
use lilo_core::{extensions, handler::app::AppCore, page, session};
use std::sync::Arc;
use std::{
    cell::RefCell,
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    rc::Rc,
};
use stitch_sdk::{ProfileEvent, ViewState};

pub(super) type Key = Box<dyn Fn(&Path) -> io::Result<[u8; 32]>>;

pub(super) struct Profile {
    pub core: Arc<Core>,
    pub web: OwnedProfile,
    pub addons: RefCell<addons::Catalog>,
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
    key: Key,
    engine: EngineHandle,
    /// Where WebKit kept the stores of the profiles of this folder.
    pub webkit: Option<PathBuf>,
    /// Where the programs Lilo comes with are.
    pub helpers: PathBuf,
    open: RefCell<Vec<Rc<Profile>>>,
    private: RefCell<HashMap<Id, (Arc<Core>, OwnedProfile)>>,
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
        Ok(Self {
            home,
            key,
            webkit,
            engine,
            helpers,
            open: RefCell::default(),
            private: RefCell::default(),
        })
    }

    fn open_one(&self, id: Id) -> Result<Profile> {
        let home = &self.home;
        let core = Arc::new(Core::open_profile(home, id, move |change| {
            tell_saved(change);
            if change.starts_with(br#"{"bookmarks":"#) {
                spotlight::look(id);
            }
        })?);
        let session = core.dir().join("Stitch");
        // Stitch replaces this file whole and synced, even when all is cleared: until it is there, nothing was kept.
        let unused = matches!(session.join("cookies").try_exists(), Ok(false));
        let cookie_key = (self.key)(&session)?;
        let addons = RefCell::new(addons::Catalog::open(home, id));
        let owner = Arc::downgrade(&core);
        let web = Self::create(
            &core,
            home.dir(),
            &self.engine,
            Some(&session),
            &cookie_key,
            move |mut event| {
                let Some(core) = owner.upgrade() else { return };
                core.download_events(None, &mut event.events);
                addons::receive(event);
            },
        )?;
        if let Some(webkit) = &self.webkit {
            // Its mark has to be there before Stitch writes the cookies, which end the first open.
            core.bring_webkit_local_storage(webkit, unused);
            if unused {
                core.bring_webkit_cookies(webkit);
            }
        }
        Ok(Profile { core, web, addons })
    }

    pub fn opened(&self) -> Vec<Rc<Profile>> {
        self.open.borrow().clone()
    }

    /// The profile, opened if it was not. Its extensions start with it when `resume`.
    pub fn load(&self, id: Id, resume: bool) -> Result<Rc<Profile>> {
        let known = |p: &&Rc<Profile>| p.core.profile_id() == id;
        if let Some(profile) = self.open.borrow().iter().find(known) {
            return Ok(Rc::clone(profile));
        }
        let profile = Rc::new(self.open_one(id)?);
        if resume {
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
            session::end(profile.web.raw());
            // Its folder is about to go, so nothing may write there any more.
            if let Some(profile) = Rc::into_inner(profile) {
                profile.web.close();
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
            if profile.web.raw() == raw {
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
            return Ok(profile.web.handle());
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
        config.options.incognito = directory.is_none();
        config.options.restore_session_cookies = core
            .settings
            .get("emptyWindowOnLaunch", |value| value != Some("true"));
        let profile = ProfileHandle::create_with(engine, &config, events)?;
        extensions::register_profile(profile.raw(), directory.is_none(), directory.map(|_| core));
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
            session::end(profile.web.raw());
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
