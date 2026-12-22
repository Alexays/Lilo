//! Lilo replaced by the newer one its feed announces: looked for at launch, then at most hourly as a window takes the
//! focus, downloaded into the data folder, installed when asked or as Lilo quits.
use super::{
    Host, WindowApp, addons, chrome, json, onboarding::version, tabs::now, windows::App, words::say,
};
use lilo_core::update::{Installed, Release};
use lilo_store::settings::Settings;
use std::{fs, path::PathBuf, thread, time::Duration};
use stitch_sdk::{
    Fetched, OwnedProfile,
    json::Value,
    window::{Secrets, Updater},
};

/// On unless "false".
const AUTOMATIC: &str = "automaticUpdates";
/// When Lilo last asked the feed, in milliseconds since 1970.
const LOOKED: &str = "updateLastCheck";
const HOUR: i64 = 3_600_000;
/// The largest feed read, in bytes.
const FEED: usize = 1 << 20;
/// How long quitting waits for the installation.
const INSTALLING: Duration = Duration::from_mins(1);

#[derive(Default)]
pub(super) enum Updates {
    #[default]
    Idle,
    /// The session makes the requests. `asked` when someone waits for the answer.
    Looking {
        session: OwnedProfile,
        asked: bool,
    },
    /// Downloaded and verified. `shown` until its card is dismissed.
    Ready {
        version: String,
        shown: bool,
    },
    Installing {
        version: String,
    },
}

fn automatic(settings: &Settings) -> bool {
    settings.get(AUTOMATIC, |on| on != Some("false"))
}

fn looked(settings: &Settings) -> Option<i64> {
    settings.get(LOOKED, |at| at?.parse().ok())
}

/// Whether an hour passed since the last look, or the clock went back.
fn due(settings: &Settings, now: i64) -> bool {
    looked(settings).is_none_or(|at| !(0..HOUR).contains(&(now - at)))
}

fn status(settings: &Settings, available: bool) -> String {
    let (version, automatic) = (version(), automatic(settings));
    let last = looked(settings).map_or_else(|| "null".into(), |at| (at / 1000).to_string());
    format!(
        r#"{{"event":"updaterStatus","version":"{version}","webKitVersion":"","webKitFork":false,"available":{available},"automatic":{automatic},"lastCheck":{last}}}"#
    )
}

fn body(answer: Result<Fetched, impl Sized>) -> Option<Vec<u8>> {
    answer
        .ok()
        .filter(|answer| answer.status == 200)
        .map(|answer| answer.body)
}

/// Runs `work` on the app, on its thread, unless it is quitting.
pub(super) fn back(work: impl FnOnce(&App) + Send + 'static) {
    WindowApp::post(move || {
        if let Some(app) = addons::app().filter(|app| !app.closed.get()) {
            work(&app);
        }
    });
}

impl App {
    fn archive(&self) -> PathBuf {
        self.profiles.home.dir.join("Update.dmg")
    }

    /// The card of the downloaded update, or its end.
    pub(super) fn update_ready(&self) -> String {
        let mut out = br#"{"event":"updateReady","version":"#.to_vec();
        match &*self.updates.borrow() {
            Updates::Ready {
                version,
                shown: true,
            } => json::string(&mut out, version),
            _ => out.extend_from_slice(b"null"),
        }
        out.push(b'}');
        String::from_utf8(out).unwrap_or_default()
    }

    /// Asks the feed for a newer Lilo, and downloads it.
    pub(super) fn look_for_update(&self, asked: bool) -> super::Result<()> {
        let settings = &self.profiles.home.settings;
        let Some(installed) = self.package.installed.clone() else {
            return Ok(());
        };
        if !asked && !automatic(settings) {
            return Ok(());
        }
        let mut updates = self.updates.borrow_mut();
        match &mut *updates {
            Updates::Idle => {}
            Updates::Looking { asked: waits, .. } => {
                *waits |= asked;
                return Ok(());
            }
            Updates::Ready { shown, .. } if asked => {
                *shown = true;
                drop(updates);
                chrome::broadcast(self.update_ready().as_bytes());
                return Ok(());
            }
            _ => return Ok(()),
        }
        settings.set(LOOKED, Some(&now().to_string()));
        let session = self.profiles.tool(true)?;
        let feed = installed.feed.clone();
        session.handle().fetch(&feed, FEED, move |answer| {
            let feed = body(answer);
            back(move |app| app.read_feed(installed, feed));
        })?;
        *updates = Updates::Looking { session, asked };
        drop(updates);
        chrome::broadcast(status(settings, true).as_bytes());
        Ok(())
    }

    fn read_feed(&self, installed: Installed, feed: Option<Vec<u8>>) {
        let system = WindowApp::system_version();
        let found = feed.map(|feed| installed.check(&feed, &system, Secrets::verify_ed25519));
        match found {
            Some(Ok(Some(release))) => {
                let version = release.version.clone();
                if self.download(installed, release).is_err() {
                    return self.end_look(&say("Lilo could not download its update."));
                }
                if let Updates::Looking { asked: true, .. } = *self.updates.borrow() {
                    let text = say("Lilo %@ is downloading. It is installed when you quit Lilo.");
                    WindowApp::post(move || Host::alert(text.replace("%@", &version)));
                }
            }
            Some(Ok(None)) => {
                // What the update that just ran leaves.
                let _ = fs::remove_file(self.archive());
                self.end_look(&say("Lilo %@ is the newest version.").replace("%@", version()));
            }
            _ => self.end_look(&say("Lilo could not check for updates.")),
        }
    }

    /// Tells who asked how the look ended.
    fn end_look(&self, text: &str) {
        if let Updates::Looking { asked: true, .. } = self.updates.take() {
            Host::alert(text);
        }
    }

    /// Gets the archive of `release`, unless an earlier run left it.
    fn download(&self, installed: Installed, release: Release) -> super::Result<()> {
        let session = match &*self.updates.borrow() {
            Updates::Looking { session, .. } => session.handle(),
            _ => return Ok(()),
        };
        let archive = self.archive();
        let length = release.length.try_into()?;
        let (version, url) = (release.version.clone(), release.url.clone());
        let ended = move |done: bool| {
            back(move |app| {
                if !done {
                    return app.end_look(&say("Lilo could not download its update."));
                }
                let shown = true;
                app.updates.replace(Updates::Ready { version, shown });
                chrome::broadcast(app.update_ready().as_bytes());
            });
        };
        // Reading, verifying and writing take a while: off the app's thread and the engine's.
        thread::Builder::new().spawn(move || {
            let accepts =
                move |bytes: &[u8]| installed.accepts(&release, bytes, Secrets::verify_ed25519);
            if fs::read(&archive).is_ok_and(|kept| accepts(&kept)) {
                return ended(true);
            }
            let (send, receive) = std::sync::mpsc::channel();
            let asked = session.fetch(&url, length, move |answer| drop(send.send(body(answer))));
            let bytes = asked.ok().and_then(|()| receive.recv().ok()?);
            ended(bytes.is_some_and(|new| accepts(&new) && fs::write(&archive, new).is_ok()));
        })?;
        Ok(())
    }

    /// Puts the downloaded Lilo in place of this one, then opens it if `relaunch`.
    pub(super) fn install_update(&self, relaunch: bool) {
        let version = match &*self.updates.borrow() {
            Updates::Ready { version, .. } => version.clone(),
            _ => return,
        };
        self.updates.replace(Updates::Installing { version });
        let started = Updater::install(&self.archive(), move |done| {
            if let Some(app) = addons::app() {
                app.update_installed(relaunch, done.map_err(|error| error.to_string()));
            }
        });
        if let Err(error) = started {
            self.update_installed(relaunch, Err(error.to_string()));
        }
    }

    fn update_installed(&self, relaunch: bool, done: Result<(), String>) {
        let Updates::Installing { version } = self.updates.take() else {
            return;
        };
        if let Err(error) = done {
            let shown = true;
            self.updates.replace(Updates::Ready { version, shown });
            if !self.closed.get() {
                chrome::broadcast(self.update_ready().as_bytes());
                let text = say("The update could not be installed: %@");
                Host::alert(text.replace("%@", &error));
            }
            return;
        }
        let _ = fs::remove_file(self.archive());
        if relaunch {
            Updater::relaunch().unwrap_or_else(Host::alert);
            if let Some(runtime) = self.runtime() {
                runtime.stop();
            }
        }
    }

    /// Ends a look, or installs what it found, as the app starts to quit.
    pub(super) fn quit_updates(&self) {
        let looking = matches!(*self.updates.borrow(), Updates::Looking { .. });
        if looking {
            self.updates.take();
        }
        self.install_update(false);
    }

    pub(super) fn wait_for_update(&self) {
        let installing = || matches!(*self.updates.borrow(), Updates::Installing { .. });
        if installing()
            && let Some(runtime) = self.runtime()
        {
            runtime.run_until(INSTALLING, || !installing());
        }
    }
}

impl Host {
    pub(super) fn update(&self, action: &str, payload: &Value<'_>) -> super::Result<()> {
        let app = &self.app;
        let settings = &app.profiles.home.settings;
        let available = app.package.installed.is_some();
        match action {
            "checkForUpdates" => app.look_for_update(true)?,
            "installUpdate" => app.install_update(true),
            "dismissUpdate" => {
                if let Updates::Ready { shown, .. } = &mut *app.updates.borrow_mut() {
                    *shown = false;
                }
                chrome::broadcast(app.update_ready().as_bytes());
            }
            "setAutomaticUpdates" => {
                let on = payload.get("enabled").is_some_and(Value::truthy);
                settings.set(AUTOMATIC, (!on).then_some("false"));
                chrome::broadcast(status(settings, available).as_bytes());
            }
            _ => chrome::send(self.id, status(settings, available).as_bytes()),
        }
        Ok(())
    }

    /// Looks again as the window takes the focus, once the launch has.
    pub(super) fn recheck_updates(&self) {
        let app = &self.app;
        if app.started.get() && due(&app.profiles.home.settings, now()) {
            app.look_for_update(false).unwrap_or_else(Self::alert);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_is_due_after_an_hour_and_the_switch_is_on_until_turned_off() {
        let (dir, shortcuts) = crate::shortcuts::tests::open("updates");
        let settings = &shortcuts.settings;
        let status = |available| {
            let status = status(settings, available);
            let status = json::parse(&status).unwrap().into_owned();
            assert_eq!(status.get("event").unwrap().as_str(), Some("updaterStatus"));
            assert_eq!(status.get("version").unwrap().as_str(), Some(version()));
            let on = |key| status.get(key).unwrap().truthy();
            let last = status.get("lastCheck").unwrap().as_i64();
            (on("available"), on("automatic"), last)
        };
        assert!(due(settings, 5));
        assert_eq!(status(false), (false, true, None));
        settings.set(LOOKED, Some("7200000"));
        settings.set(AUTOMATIC, Some("false"));
        assert_eq!(status(true), (true, false, Some(7200)));
        assert!(!due(settings, 7_200_000 + HOUR - 1));
        assert!(due(settings, 7_200_000 + HOUR));
        assert!(due(settings, 7_199_999));
        lilo_store::drain();
        fs::remove_dir_all(dir).unwrap();
    }
}
