//! Import from the other browsers of this computer. Each kind of each profile is one step on the main loop, with a turn
//! between two for the interface to show its progress. Extensions come from the store, one after the other.
use super::{
    App, Host, Id, Rc, RefCell, Result, Value, WindowApp, addons, chrome, json, profiles::Profile,
};
use crate::words::say;
use lilo_core::outside::outside;
use lilo_store::import::scan::{Source, pinned, scan};
use std::{cell::Cell, io::Write as _, path::PathBuf, time::Duration};
use stitch_sdk::window::Secrets;

/// Long enough for the interface to paint a step before the next one holds the main loop.
const PAINT: Duration = Duration::from_millis(32);

pub(super) struct Imports {
    /// Whose browsers are looked for.
    pub home: RefCell<PathBuf>,
    /// What the interface offers, until the import ends or closes.
    sources: RefCell<Vec<Source>>,
    running: Cell<bool>,
    /// The window whose import brings extensions, until the user closes it.
    pub covers: Cell<Option<u64>>,
}

struct Step {
    selection: usize,
    source: Source,
    /// The profile's place in `source`.
    profile: usize,
    kind: &'static str,
    /// The ids to install, for that kind.
    extensions: Vec<String>,
}

/// An import under way, and the window that shows it.
struct Import {
    window: u64,
    steps: std::vec::IntoIter<Step>,
    /// The first selection goes to the window's space, each other one to a profile of its own.
    target: (usize, Rc<Profile>, Id),
    summary: Vec<u8>,
}

impl Imports {
    pub fn new() -> Self {
        Self {
            home: RefCell::new(std::env::home_dir().unwrap_or_default()),
            sources: RefCell::default(),
            running: Cell::default(),
            covers: Cell::default(),
        }
    }
}

fn field(out: &mut Vec<u8>, key: &str, value: &str) {
    if !matches!(out.last(), Some(b'{' | b'[')) {
        out.push(b',');
    }
    json::string(out, key);
    out.push(b':');
    json::string(out, value);
}

fn offered(sources: &[Source]) -> Vec<u8> {
    let mut out = br#"{"event":"importSourcesLoaded","sources":["#.to_vec();
    for (at, source) in sources.iter().enumerate() {
        out.extend_from_slice(if at > 0 { b",{" } else { b"{" });
        for (key, value) in [
            ("id", source.id),
            ("name", source.name),
            ("family", source.family),
            ("iconDataURL", ""),
        ] {
            field(&mut out, key, value);
        }
        let _ = write!(
            out,
            r#","needsFullDiskAccess":{},"profiles":["#,
            source.locked
        );
        for (at, profile) in source.profiles.iter().enumerate() {
            out.extend_from_slice(if at > 0 { b",{" } else { b"{" });
            field(&mut out, "id", &profile.id);
            field(&mut out, "name", &profile.name);
            let _ = write!(out, r#","kinds":{:?},"extensions":["#, profile.kinds);
            for (at, (id, name)) in profile.extensions.iter().enumerate() {
                out.extend_from_slice(if at > 0 { b",{" } else { b"{" });
                field(&mut out, "id", id);
                field(&mut out, "name", name);
                out.push(b'}');
            }
            out.extend_from_slice(b"]}");
        }
        out.extend_from_slice(b"]}");
    }
    out.extend_from_slice(b"]}");
    out
}

fn list<'v>(value: &'v Value<'v>, key: &str) -> &'v [Value<'v>] {
    value.get(key).and_then(Value::as_array).unwrap_or_default()
}

/// The steps of `{selections:[{sourceId, profileId, kinds, extensionIds}]}`, what the profile does not have left out.
fn steps(sources: &[Source], payload: &Value<'_>) -> Vec<Step> {
    let mut steps = Vec::new();
    for (selection, wanted) in list(payload, "selections").iter().enumerate() {
        let id = |key| wanted.get(key).and_then(Value::as_str);
        let kinds = list(wanted, "kinds");
        let Some(source) = sources.iter().find(|s| Some(s.id) == id("sourceId")) else {
            continue;
        };
        let named = |p: &lilo_store::import::scan::Profile| Some(p.id.as_str()) == id("profileId");
        let Some(profile) = source.profiles.iter().position(named) else {
            continue;
        };
        let ids = list(wanted, "extensionIds");
        let chosen = |id: &String| ids.iter().any(|wanted| wanted.as_str() == Some(id));
        for kind in &source.profiles[profile].kinds {
            if kinds.iter().any(|wanted| wanted.as_str() == Some(kind)) {
                let extensions = source.profiles[profile].extensions.iter();
                let extensions = extensions.map(|(id, _)| id.clone()).filter(chosen);
                let extensions = if *kind == "extensions" {
                    extensions.collect()
                } else {
                    Vec::new()
                };
                steps.push(Step {
                    selection,
                    source: source.clone(),
                    profile,
                    kind,
                    extensions,
                });
            }
        }
    }
    steps
}

/// The password a Chromium browser keeps in the Keychain, which asks the user before it hands it over.
fn cookie_password(source: &Source) -> std::result::Result<String, String> {
    let account = match source.id {
        "edge" => "Microsoft Edge",
        _ => source.name,
    };
    let found = Secrets::read(&format!("{account} Safe Storage"), account);
    let found = found.map_err(|_| "keychain")?.ok_or("other")?;
    String::from_utf8(found).map_err(|_| "other".into())
}

impl Import {
    /// `"sourceId", "profileId", "kind"` of a step.
    fn name(out: &mut Vec<u8>, step: &Step) {
        field(out, "sourceId", step.source.id);
        field(out, "profileId", &step.source.profiles[step.profile].id);
        field(out, "kind", step.kind);
    }

    fn next(mut self, app: &Rc<App>) -> Result<()> {
        let Some(step) = self.steps.next() else {
            app.imports.running.set(false);
            app.imports.sources.take();
            self.summary.extend_from_slice(b"]}");
            chrome::send(self.window, &self.summary);
            return Ok(());
        };
        if step.kind == "extensions" {
            self.install(app, step, Vec::new(), 0);
            return Ok(());
        }
        self.tell(&step, 0);
        let weak = Rc::downgrade(app);
        WindowApp::after(PAINT, move || {
            let Some(app) = weak.upgrade().filter(|app| !app.closed.get()) else {
                return;
            };
            let imported = self.run(&app, &step);
            let error = imported.as_ref().err().map(String::as_str);
            self.sum(&step, imported.as_ref().copied().unwrap_or_default(), error);
            app.settle().unwrap_or_else(Host::alert);
            self.next(&app).unwrap_or_else(Host::alert);
        })?;
        Ok(())
    }

    /// Tells the interface that `step` is at `done` of its extensions, or began.
    fn tell(&self, step: &Step, done: usize) {
        let mut progress = br#"{"event":"importProgress""#.to_vec();
        Self::name(&mut progress, step);
        let total = step.extensions.len();
        let _ = write!(progress, r#","done":{done},"total":{total}}}"#);
        chrome::send(self.window, &progress);
    }

    /// Adds how `step` ended to the summary.
    fn sum(&mut self, step: &Step, imported: usize, error: Option<&str>) {
        let comma = !self.summary.ends_with(b"[");
        self.summary
            .extend_from_slice(if comma { b",{" } else { b"{" });
        Self::name(&mut self.summary, step);
        let _ = write!(self.summary, r#","imported":{imported}"#);
        if let Some(cause) = error {
            field(&mut self.summary, "error", cause);
        }
        self.summary.push(b'}');
    }

    /// Installs the extensions of `step` from the one at `at` on, then pins those its browser had pinned.
    fn install(mut self, app: &Rc<App>, step: Step, mut taken: Vec<String>, at: usize) {
        let next = step.extensions.get(at).cloned();
        let target = self.aim(app, &step).map(|()| Rc::clone(&self.target.1));
        let (Some(id), Ok(profile)) = (next, target) else {
            self.pin(app, &step, &taken);
            let all = taken.len() == step.extensions.len();
            self.sum(&step, taken.len(), (!all).then_some("other"));
            return self.next(app).unwrap_or_else(Host::alert);
        };
        self.tell(&step, at);
        let own = id.clone();
        let done = move |error: Option<&str>| {
            if error.is_none() {
                taken.push(own);
            }
            if let Some(app) = addons::app() {
                self.install(&app, step, taken, at + 1);
            }
        };
        app.install_from_store(&profile, &id, false, Box::new(done));
    }

    fn pin(&self, app: &App, step: &Step, taken: &[String]) {
        let settings = &app.profiles.home.settings;
        let mut pins: Vec<String> = settings.get("pinnedExtensions", |pins| {
            let pins = pins.unwrap_or_default().split(',');
            pins.filter(|id| !id.is_empty())
                .map(str::to_owned)
                .collect()
        });
        let before = pins.len();
        for id in pinned(&step.source.profiles[step.profile].dir) {
            if taken.contains(&id) && !pins.contains(&id) {
                pins.push(id);
            }
        }
        if pins.len() > before {
            settings.set("pinnedExtensions", Some(&pins.join(",")));
            chrome::broadcast(&self.target.1.core.handle(br#"{"action":"getSettings"}"#));
        }
    }

    /// Has the import go on in the profile and the space the selection of `step` goes to.
    fn aim(&mut self, app: &App, step: &Step) -> std::result::Result<(), String> {
        let source = &step.source;
        let profile = &source.profiles[step.profile];
        if self.target.0 != step.selection {
            let name = format!("{} {}", source.name, profile.name);
            let own = app.own_profile(&name, &profile.name);
            let (own, space) = own.map_err(|_| "other")?;
            self.target = (step.selection, own, space);
        }
        Ok(())
    }

    fn run(&mut self, app: &App, step: &Step) -> std::result::Result<usize, String> {
        self.aim(app, step)?;
        let source = &step.source;
        let profile = &source.profiles[step.profile];
        let (_, target, space) = &self.target;
        let others = say("Other Bookmarks (%@)").replace("%@", source.name);
        let home = app.imports.home.borrow().clone();
        target
            .core
            .bring(&home, (source, profile), step.kind, *space, &others, || {
                cookie_password(source)
            })
    }
}

impl App {
    /// The Lilo profile and space named so. An earlier import's are used again.
    fn own_profile(&self, name: &str, space: &str) -> Result<(Rc<Profile>, Id)> {
        let home = &self.profiles.home;
        let id = home.profile_named(name).unwrap_or_else(|| {
            let (id, event) = home.create_profile(name, None);
            chrome::broadcast(&event);
            id
        });
        let profile = self.profiles.load(id, self.started.get())?;
        let space = profile.core.space_named(space)?;
        Ok((profile, space))
    }
}

impl Host {
    pub(super) fn import(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let imports = &self.app.imports;
        match action {
            "scanImportSources" => self.scan_imports(),
            "runImport" if !imports.running.get() => {
                let steps = steps(&imports.sources.borrow(), payload);
                let extends = steps.iter().any(|step| !step.extensions.is_empty());
                let shown = self.space().filter(|_| self.private_space().is_none());
                let home = &self.app.profiles.home;
                let Some(space) = shown.or_else(|| home.other_space(self.space()?)) else {
                    return Ok(());
                };
                let owner = home.space_profile(space);
                let owner = owner.unwrap_or_else(|| self.core().profile_id());
                let profile = self.app.profiles.load(owner, self.app.started.get())?;
                let import = Import {
                    window: self.id,
                    target: (
                        steps.first().map_or(0, |step| step.selection),
                        profile,
                        space,
                    ),
                    steps: steps.into_iter(),
                    summary: br#"{"event":"importFinished","summary":["#.to_vec(),
                };
                imports.running.set(true);
                if extends {
                    imports.covers.set(Some(self.id));
                }
                import.next(&self.app)?;
            }
            "closeImport" => {
                imports.sources.take();
                imports.covers.take();
            }
            "openFullDiskAccessSettings" => {
                outside().open_url(
                    "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_AllFiles",
                )?;
            }
            _ => {}
        }
        Ok(())
    }

    fn scan_imports(&self) {
        let imports = &self.app.imports;
        let home = imports.home.borrow();
        let mut sources = scan(
            &home,
            &[&home.join("Applications"), "/Applications".as_ref()],
        );
        drop(home);
        for source in sources.iter_mut().filter(|s| s.family == "chromium") {
            for profile in &mut source.profiles {
                profile.extensions = addons::kept_in(&profile.dir);
                if !profile.extensions.is_empty() {
                    profile.kinds.push("extensions");
                }
            }
        }
        chrome::send(self.id, &offered(&sources));
        imports.sources.replace(sources);
    }

    /// The user comes back, maybe from System Settings: a browser that was refused can be open to Lilo now.
    pub(super) fn recheck_imports(&self) {
        let imports = &self.app.imports;
        let locked = imports.sources.borrow().iter().any(|source| source.locked);
        if locked && !imports.running.get() {
            self.scan_imports();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lilo_store::import::scan::Profile;

    fn source(id: &'static str, profiles: &[(&str, &[&'static str])]) -> Source {
        let profiles = profiles.iter().map(|(id, kinds)| Profile {
            id: (*id).into(),
            name: format!("{id} \"name\""),
            dir: PathBuf::new(),
            kinds: kinds.to_vec(),
            extensions: ["x", "y"]
                .map(|id| (id.into(), format!("Name of {id}")))
                .to_vec(),
        });
        Source {
            id,
            name: "Browser",
            family: "chromium",
            locked: id == "safari",
            profiles: profiles.collect(),
        }
    }

    #[test]
    fn import_sources_loaded_is_json_with_each_profiles_kinds() {
        let sources = [
            source("chrome", &[("Default", &["bookmarks", "tabs"]), ("P", &[])]),
            source("safari", &[]),
        ];
        let event = json::parse(&offered(&sources)).unwrap().into_owned();
        let sources = event.get("sources").unwrap().as_array().unwrap();
        let profiles = sources[0].get("profiles").unwrap().as_array().unwrap();
        assert_eq!(
            profiles[0].get("name").unwrap().as_str(),
            Some("Default \"name\"")
        );
        assert_eq!(
            profiles[0].get("kinds").unwrap().as_array().unwrap().len(),
            2
        );
        let extensions = profiles[0].get("extensions").unwrap().to_string();
        assert_eq!(
            extensions,
            r#"[{"id":"x","name":"Name of x"},{"id":"y","name":"Name of y"}]"#
        );
        assert!(sources[1].get("needsFullDiskAccess").unwrap().truthy());
        assert_eq!(sources[1].get("iconDataURL").unwrap().as_str(), Some(""));
    }

    #[test]
    fn run_import_takes_only_what_was_offered_in_the_readers_order() {
        let sources = [source(
            "chrome",
            &[
                ("A", &["bookmarks", "history"]),
                ("B", &["tabs", "extensions"]),
            ],
        )];
        let payload = json::parse(
            r#"{"selections":[
                {"sourceId":"gone","profileId":"A","kinds":["tabs"]},
                {"sourceId":"chrome","profileId":"A","kinds":["history","cookies","bookmarks"]},
                {"sourceId":"chrome","profileId":"C","kinds":["tabs"]},
                {"sourceId":"chrome","profileId":"B","kinds":["extensions","tabs"],"extensionIds":["z","y"]}]}"#,
        )
        .unwrap();
        let steps = steps(&sources, &payload);
        assert_eq!(steps[3].extensions, ["y"]);
        assert!(steps[2].extensions.is_empty());
        let steps: Vec<_> = steps
            .iter()
            .map(|step| (step.selection, step.profile, step.kind))
            .collect();
        assert_eq!(
            steps,
            [
                (1, 0, "bookmarks"),
                (1, 0, "history"),
                (3, 1, "tabs"),
                (3, 1, "extensions")
            ]
        );
    }
}
