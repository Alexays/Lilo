//! Folder passwords, kept as the Swift app keeps them: a salt then its PBKDF2 hash, by folder, in the system's store.
use super::{App, Host, Result, Value, addons, addons::app, chrome, parse_id, words::say};
use lilo_core::{
    handler::tabs::format_id,
    outside::{Store, outside},
};
use lilo_store::tabs::Id;
use std::{
    io,
    path::Path,
    time::{Duration, Instant},
};
use stitch_sdk::window::{Secrets, WindowApp};

const ROUNDS: u32 = 600_000;

/// The name the passwords of a data folder go by: each build of the Swift app has its own.
fn service(root: &Path) -> &'static str {
    match root.file_name().and_then(|name| name.to_str()) {
        Some("Lilo") => "fr.arouillard.lilo.folder-lock",
        Some("Lilo-Nightly") => "fr.arouillard.lilo.nightly.folder-lock",
        Some("Lilo-Debug") => "fr.arouillard.lilo.debug.folder-lock",
        _ => "fr.arouillard.lilo.stitch.folder-lock",
    }
}

fn seal(password: &str) -> io::Result<Vec<u8>> {
    let salt = Secrets::random()?;
    let hash = Secrets::pbkdf2_sha256(password, &salt, ROUNDS);
    Ok([&salt[..], &hash].concat())
}

fn opens(password: &str, sealed: &[u8]) -> bool {
    let Some((salt, kept)) = sealed.split_first_chunk::<16>() else {
        return false;
    };
    if password.is_empty() || kept.len() != 32 {
        return false;
    }
    let hash = Secrets::pbkdf2_sha256(password, salt, ROUNDS);
    // Reads every byte, so that the time taken says nothing of the first that differs.
    hash.iter().zip(kept).fold(0, |all, (a, b)| all | (a ^ b)) == 0
}

impl App {
    pub fn lock_folders(&self) -> Result<()> {
        let mut hidden = Vec::new();
        for profile in self.profiles.opened() {
            hidden.extend(profile.core.lock_folders()?);
        }
        self.release(&hidden)
    }

    /// Locks the folders once the user has been idle for as long as the settings say. Waits only while one is open.
    pub fn guard_folders(&self) -> Result<()> {
        self.guard.set(None);
        let opened = self.profiles.opened();
        if !opened.iter().any(|it| it.core.has_unlocked_folder()) {
            return Ok(());
        }
        let minutes = |minutes: Option<&str>| minutes?.parse().ok();
        let minutes = self
            .profiles
            .home
            .settings
            .get("folderAutoLockMinutes", minutes);
        let limit = Duration::from_mins(minutes.unwrap_or(15));
        let left = limit.saturating_sub(outside().idle_time());
        if left.is_zero() {
            return self.lock_folders();
        }
        let at = Instant::now() + left;
        self.guard.set(Some(at));
        WindowApp::after(left, move || {
            if let Some(app) = app().filter(|app| app.guard.get() == Some(at)) {
                app.guard_folders().unwrap_or_else(Host::alert);
            }
        })?;
        Ok(())
    }
}

impl Host {
    fn tell_folder(&self, event: &str, id: Id) {
        let msg = format!(r#"{{"event":"{event}","id":"{}"}}"#, format_id(id));
        chrome::send(self.id, msg.as_bytes());
    }

    /// Has the user prove who they are, then runs `then` with the answer, if the window is still there.
    fn authenticate(
        &self,
        reason: &str,
        folder: &str,
        then: impl FnOnce(&Self, bool) -> Result<()> + 'static,
    ) -> Result<()> {
        let window = self.id;
        let done = move |granted| addons::with_window(window, |host| then(host, granted));
        outside().authenticate(&say(reason).replace("%@", folder), Box::new(done))?;
        Ok(())
    }

    /// Hashes and reaches the store on a thread of its own: both take long enough to be felt.
    fn with_secret<T: Send + 'static>(
        &self,
        id: Id,
        work: impl FnOnce(Store, &str, &str) -> T + Send + 'static,
        then: impl FnOnce(&Self, T) -> Result<()> + Send + 'static,
    ) -> Result<()> {
        let window = self.id;
        let service = service(&self.app.profiles.home.dir().canonicalize()?);
        let store = outside().secrets();
        std::thread::spawn(move || {
            let done = work(store, service, &format_id(id));
            WindowApp::post(move || addons::with_window(window, |host| then(host, done)));
        });
        Ok(())
    }

    fn check_password(
        &self,
        id: Id,
        password: &str,
        then: impl FnOnce(&Self, bool) -> Result<()> + Send + 'static,
    ) -> Result<()> {
        let password = password.to_owned();
        let check = move |store: Store, service: &str, key: &str| {
            let sealed = (store.read)(service, key)?;
            Ok(sealed.is_some_and(|sealed| opens(&password, &sealed)))
        };
        self.with_secret(id, check, |host, right: io::Result<bool>| {
            // Its form waits for an answer, whatever the store says.
            then(host, matches!(right, Ok(true)))?;
            right.map(|_| ()).map_err(Into::into)
        })
    }

    fn unlocked(&self, id: Id, granted: bool) -> Result<()> {
        if granted {
            self.core().unlock_folder(self.id, id)?;
            self.app.guard_folders()?;
        } else {
            self.tell_folder("folderUnlockFailed", id);
        }
        Ok(())
    }

    pub(super) fn folder_lock(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let text = |key| payload.get(key).and_then(Value::as_str);
        let Some((id, folder)) = text("id").and_then(parse_id).and_then(|id| {
            let folder = self.core().lockable_folder(self.id, id)?;
            Some((id, folder))
        }) else {
            return Ok(());
        };
        let password = text("password").unwrap_or_default();
        let biometrics = payload.get("allowsBiometrics").is_some_and(Value::truthy);
        let open = folder.lock.is_none() || folder.unlocked;
        match action {
            "beginTabFolderLockSetup" if open => self.tell_folder("beginFolderLockSetup", id),
            "changeTabFolderPassword" if open => {
                let reason = "Change the password of %@";
                self.authenticate(reason, &folder.name, move |host, granted| {
                    if granted {
                        host.tell_folder("beginFolderLockSetup", id);
                    }
                    Ok(())
                })?;
            }
            "removeTabFolderLock" if open => {
                let reason = "Remove the lock of %@";
                self.authenticate(reason, &folder.name, move |host, granted| {
                    if granted {
                        host.core().relock(host.id, id, None)?;
                        host.with_secret(
                            id,
                            |store, service, key| (store.remove)(service, key),
                            |_, removed| {
                                removed?;
                                Ok(())
                            },
                        )?;
                    }
                    Ok(())
                })?;
            }
            "setTabFolderLock" if open && !password.is_empty() => {
                let password = password.to_owned();
                let keep = move |store: Store, service: &str, key: &str| {
                    (store.write)(service, key, &seal(&password)?)
                };
                self.with_secret(id, keep, move |host, kept: io::Result<()>| {
                    kept?;
                    let biometrics = biometrics && outside().has_biometrics();
                    let hidden = host.core().protect_folder(host.id, id, biometrics)?;
                    host.app.release(&hidden)
                })?;
            }
            "setTabFolderBiometrics" if folder.unlocked && !biometrics => {
                self.core().relock(self.id, id, Some(false))?;
            }
            // Touch ID opens the folder to every enrolled finger: turning it on takes the password.
            "setTabFolderBiometrics" if folder.unlocked => {
                self.check_password(id, password, move |host, right| {
                    if right && outside().has_biometrics() {
                        host.core().relock(host.id, id, Some(true))?;
                    } else {
                        host.tell_folder("folderPasswordRejected", id);
                    }
                    Ok(())
                })?;
            }
            "unlockTabFolder" if folder.lock.is_some() => match text("method") {
                Some("biometrics" | "deviceOwner") if folder.lock == Some(false) => {
                    self.unlocked(id, false)?;
                }
                Some(method @ ("biometrics" | "deviceOwner")) => {
                    let forgotten = method == "deviceOwner";
                    self.authenticate("Unlock %@", &folder.name, move |host, granted| {
                        host.unlocked(id, granted)?;
                        if granted && forgotten {
                            host.tell_folder("beginFolderLockSetup", id);
                        }
                        Ok(())
                    })?;
                }
                _ => {
                    self.check_password(id, password, move |host, right| host.unlocked(id, right))?;
                }
            },
            _ => {}
        }
        Ok(())
    }
}

#[test]
fn a_password_opens_what_it_sealed_and_the_swift_apps_items() {
    let sealed = seal("open sesame").unwrap();
    assert_eq!(sealed.len(), 48);
    assert!(opens("open sesame", &sealed));
    assert!(!opens("open sesamf", &sealed) && !opens("", &sealed));
    assert!(!opens("open sesame", &sealed[..47]) && !opens("open sesame", &[]));
    // An item as the Swift app lays it out, its hash from another implementation.
    let mut kept: Vec<u8> = (0..16).collect();
    kept.extend(HASH);
    assert!(opens("correct horse", &kept));

    let named = |name: &str| service(&Path::new("/data").join(name));
    assert_eq!(named("Lilo"), "fr.arouillard.lilo.folder-lock");
    assert_eq!(
        named("Lilo-Nightly"),
        "fr.arouillard.lilo.nightly.folder-lock"
    );
    assert_ne!(named("copy"), named("Lilo"));
}

#[cfg(test)]
/// PBKDF2-HMAC-SHA256 of "correct horse" with the bytes 0 to 15, 600 000 rounds.
const HASH: [u8; 32] = [
    0x96, 0xa5, 0x90, 0x4c, 0x2e, 0x08, 0xc8, 0xda, 0x42, 0x30, 0x5d, 0xbc, 0xc5, 0xd7, 0xcf, 0x18,
    0xea, 0xd2, 0x63, 0x6d, 0x49, 0xf5, 0x95, 0x26, 0xb6, 0x06, 0xf2, 0x66, 0x96, 0x28, 0x14, 0x73,
];
