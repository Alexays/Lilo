//! What the open private spaces keep, in memory until they close.
use super::{Core, permissions, tabs::format_id};
use lilo_store::{settings::Settings, tabs::Id};
use std::{
    collections::HashMap,
    sync::{Arc, MutexGuard, PoisonError, atomic::Ordering},
};
use stitch_sdk::ProfileHandle;

pub(super) struct Private {
    pub profile: ProfileHandle,
    pub permissions: Arc<Settings>,
}

impl Core {
    pub(super) fn privates(&self) -> MutexGuard<'_, HashMap<Id, Private>> {
        self.private.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The Stitch profile of a private space, or the regular one.
    pub(crate) fn profile(&self, private: Option<Id>) -> Option<ProfileHandle> {
        match private {
            Some(space) => self.privates().get(&space).map(|p| p.profile),
            None => Some(ProfileHandle::from_raw(
                self.stitch_profile.load(Ordering::Acquire),
            )),
        }
    }

    pub fn open_private(&self, space: Id, profile: ProfileHandle) {
        let permissions = Arc::default();
        self.privates().insert(
            space,
            Private {
                profile,
                permissions,
            },
        );
    }

    /// Runs before the Stitch profile is destroyed.
    pub fn close_private(&self, space: Id) {
        self.stop_downloads(Some(space), false);
        self.lists().private.remove(&format_id(space));
        self.privates().remove(&space);
    }

    /// As Chrome's incognito, a private space keeps the regular profile's refusals but asks again for what it allows.
    /// A site without an answer is refused what the settings block.
    pub(crate) fn permission_in(
        &self,
        private: Option<Id>,
        origin: &str,
        kind: &str,
    ) -> Option<bool> {
        let regular = self.permission(origin, kind);
        let known = match private {
            None => regular,
            Some(space) => self
                .privates()
                .get(&space)
                .and_then(|p| permissions::decision(&p.permissions, origin, kind))
                .or_else(|| regular.filter(|allow| !allow)),
        };
        known.or_else(|| {
            let default = match kind {
                "camera" | "microphone" => "permissionDefault.media",
                "location" => "permissionDefault.location",
                "notifications" => "permissionDefault.notifications",
                _ => return None,
            };
            let blocked = |answer: Option<&str>| answer == Some("block");
            self.settings.get(default, blocked).then_some(false)
        })
    }
}
