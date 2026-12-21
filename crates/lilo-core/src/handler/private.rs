//! What the open private spaces keep, in memory until they close.
use super::{Core, permissions};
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
        let closed = self.privates().remove(&space);
        if let Some(private) = closed {
            self.forget_downloads(space, private.profile);
        }
    }

    /// As Chrome's incognito, a private space keeps the regular profile's refusals but asks again for what it allows.
    pub(crate) fn permission_in(
        &self,
        private: Option<Id>,
        origin: &str,
        kind: &str,
    ) -> Option<bool> {
        let regular = self.permission(origin, kind);
        let Some(space) = private else {
            return regular;
        };
        let own = self
            .privates()
            .get(&space)
            .and_then(|p| permissions::decision(&p.permissions, origin, kind));
        own.or_else(|| regular.filter(|allow| !allow))
    }
}
