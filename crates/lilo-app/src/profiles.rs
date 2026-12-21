use super::{
    Core, EngineConfig, EngineHandle, Host, Id, OwnedProfile, ProfileConfig, ProfileHandle, Result,
    WINDOW,
};
use lilo_core::{extensions, session};
use std::sync::{Arc, Mutex, PoisonError};
use std::{cell::RefCell, collections::HashMap, path::Path};
use stitch_sdk::ProfileEvent;

pub(super) struct Profiles {
    pub regular: OwnedProfile,
    private: RefCell<HashMap<Id, OwnedProfile>>,
    engine: EngineHandle,
}

impl Profiles {
    pub fn open(
        core: &Arc<Core>,
        web: &Path,
        key: &[u8],
        addons: Arc<Mutex<super::addons::Catalog>>,
    ) -> Result<Self> {
        let helpers = match std::env::var_os("LILO_HELPERS") {
            Some(path) => path.into(),
            None => std::env::current_exe()?.with_file_name(""),
        };
        let engine = EngineHandle::create(&EngineConfig::new(
            &helpers.join("stitch-helper"),
            &helpers.join("stitch-media"),
            &helpers.join("stitch-rtc"),
            &helpers.join("stitch-gpu"),
        ))?;
        let owner = Arc::downgrade(core);
        let regular = Self::create(core, &engine, Some(web), key, move |mut event| {
            if let Some(core) = owner.upgrade() {
                core.download_events(WINDOW, None, &mut event.events);
            }
            if !event.events.is_empty() {
                addons
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .update(event);
            }
        })?;
        Ok(Self {
            regular,
            engine,
            private: RefCell::default(),
        })
    }

    fn create(
        core: &Core,
        engine: &EngineHandle,
        directory: Option<&Path>,
        cookie_key: &[u8],
        events: impl Fn(ProfileEvent) + Send + Sync + 'static,
    ) -> Result<OwnedProfile> {
        let mut config = ProfileConfig {
            directory,
            cookie_key,
            languages: &["en-US"],
            ..ProfileConfig::default()
        };
        config.options.remote = true;
        config.options.incognito = directory.is_none();
        config.options.restore_session_cookies = core
            .settings
            .get("emptyWindowOnLaunch", |value| value != Some("true"));
        let profile = ProfileHandle::create_with(engine, &config, events)?;
        extensions::register_profile(profile.raw(), directory.is_none(), directory.map(|_| core));
        session::configure(core, profile.raw(), vec!["en-US".into()]);
        Ok(profile)
    }

    pub fn start(&self, core: &Arc<Core>) -> Result<Id> {
        let id = core.with_tabs(lilo_store::tabs::Tabs::fresh_id);
        let owner = Arc::downgrade(core);
        let profile = Self::create(core, &self.engine, None, &[], move |mut event| {
            if let Some(core) = owner.upgrade() {
                core.download_events(WINDOW, Some(id), &mut event.events);
            }
        })?;
        core.open_private(id, profile.handle());
        self.private.borrow_mut().insert(id, profile);
        Ok(id)
    }

    pub fn owns(&self, id: Id) -> bool {
        self.private.borrow().contains_key(&id)
    }

    pub fn retire(&self, core: &Core, id: Id) {
        let retired = self.private.borrow_mut().remove(&id);
        if let Some(profile) = retired {
            core.close_private(id);
            session::end(profile.raw());
        }
    }

    pub fn close(&self, core: &Core) {
        let spaces: Vec<Id> = self.private.borrow().keys().copied().collect();
        for space in spaces {
            self.retire(core, space);
        }
        session::end(self.regular.raw());
    }

    pub fn handle(&self, private: Option<Id>) -> stitch_sdk::Result<ProfileHandle> {
        match private {
            None => Ok(self.regular.handle()),
            Some(space) => self
                .private
                .borrow()
                .get(&space)
                .map(OwnedProfile::handle)
                .ok_or(stitch_sdk::Error::Invalid),
        }
    }
}

impl Host {
    pub(super) fn private_space(&self) -> Option<Id> {
        self.core.private_space(WINDOW)
    }
    pub(super) fn private_restriction(&self, action: &str) -> bool {
        matches!(action, "openExtensionPopup" | "loadUnpackedExtension")
            && self.private_space().is_some()
    }
    pub(super) fn select_space(
        &self,
        action: &str,
        payload: &super::Value<'_>,
        id: Option<Id>,
    ) -> Result<bool> {
        let create =
            action == "createSpace" && payload.get("isPrivate").is_some_and(super::Value::truthy);
        let private = if create {
            Some(self.profiles.start(&self.core)?)
        } else if action == "switchSpace" {
            id.filter(|&space| self.profiles.owns(space))
        } else {
            None
        };
        let result = self.core.change_space(WINDOW, action, payload, private);
        if create
            && !matches!(result, Ok(true))
            && let Some(space) = private
        {
            self.profiles.retire(&self.core, space);
        }
        Ok(result?)
    }
}

impl super::Browser<'_> {
    pub fn private_space(&self) -> Option<Id> {
        self.host.private_space()
    }
}
