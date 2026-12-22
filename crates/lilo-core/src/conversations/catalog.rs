//! The agents people can talk to, from the ACP registry and the user's own commands, and how to start each one. The
//! registry is fetched only when someone picks an agent, and kept on disk for a day.
use super::Trouble;
use crate::agents::{
    Failure,
    clients::{executable, run},
    sha256,
    value::{self, Json, string},
};
use lilo_store::settings::Settings;
use std::{
    collections::HashSet,
    env, fmt, fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};
use stitch_sdk::json::Value;

const REGISTRY: &str = "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";
const DAY: Duration = Duration::from_hours(24);
/// The user's own agents: a JSON list of `id`, `name`, `executable`, `arguments` and `environment`.
const COMMANDS: &str = "agentCommands";
const USUAL: &str = "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";
const LARGEST_REGISTRY: usize = 8 << 20;
const LARGEST_ICON: usize = 64 << 10;
const LARGEST_ARCHIVE: usize = 1 << 30;

/// Gets a file of the web, within a limit of bytes, waiting for it.
pub type Fetch = Box<dyn Fn(&str, usize) -> Option<Vec<u8>> + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Npx {
        package: String,
    },
    Uvx {
        package: String,
    },
    Binary {
        archive: String,
        program: String,
        sha256: String,
    },
    /// A program the user chose, with `KEY=value` lines for its environment.
    Command {
        program: String,
        environment: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agent {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub source: Source,
    pub arguments: Vec<String>,
}

/// The command that starts an agent, with what it adds to Lilo's own environment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Launch {
    pub program: PathBuf,
    pub arguments: Vec<String>,
    pub environment: Vec<(String, String)>,
}

/// Offered first, in this order; also what Lilo knows without the registry.
fn featured() -> Vec<Agent> {
    let agent = |id: &str, name: &str, package: &str, arguments: &[&str]| Agent {
        id: id.to_owned(),
        name: name.to_owned(),
        description: String::new(),
        version: String::new(),
        source: Source::Npx {
            package: package.to_owned(),
        },
        arguments: arguments.iter().map(|&word| word.to_owned()).collect(),
    };
    vec![
        agent(
            "claude-acp",
            "Claude Agent",
            "@agentclientprotocol/claude-agent-acp",
            &[],
        ),
        agent("codex-acp", "Codex", "@agentclientprotocol/codex-acp", &[]),
        agent("gemini", "Gemini CLI", "@google/gemini-cli", &["--acp"]),
        agent(
            "github-copilot-cli",
            "Copilot",
            "@github/copilot",
            &["--acp"],
        ),
    ]
}

fn words(list: Option<&Value<'_>>) -> Vec<String> {
    let list = list.and_then(Value::as_array).unwrap_or_default();
    let words = list.iter().filter_map(Value::as_str);
    words.map(str::to_owned).collect()
}

/// The agents of a registry this system can run, the featured ones first; none when `text` is no registry.
fn parse(text: &[u8]) -> Option<Vec<Agent>> {
    let registry = value::read(text)?;
    let system = match env::consts::OS {
        "macos" => "darwin",
        other => other,
    };
    let platform = format!("{system}-{}", env::consts::ARCH);
    let read = |entry: &Json| {
        let text = |key| string(entry, key).map(str::to_owned);
        let distribution = entry.get("distribution")?;
        let package = |kind: &str| {
            let kind = distribution.get(kind)?;
            Some((string(kind, "package")?.to_owned(), words(kind.get("args"))))
        };
        let binary = distribution.get("binary").and_then(|b| b.get(&platform));
        let binary = binary.and_then(|binary| {
            let archive = string(binary, "archive").filter(|url| url.starts_with("https://"))?;
            let source = Source::Binary {
                archive: archive.to_owned(),
                program: string(binary, "cmd")?.to_owned(),
                sha256: string(binary, "sha256")?.to_lowercase(),
            };
            Some((source, words(binary.get("args"))))
        });
        let npx = || package("npx").map(|(package, args)| (Source::Npx { package }, args));
        let uvx = || package("uvx").map(|(package, args)| (Source::Uvx { package }, args));
        let (source, arguments) = binary.or_else(npx).or_else(uvx)?;
        Some(Agent {
            id: text("id").filter(|id| is_name(id))?,
            name: text("name")?,
            description: text("description").unwrap_or_default(),
            version: text("version").unwrap_or_default(),
            source,
            arguments,
        })
    };
    let entries = registry.get("agents")?.as_array()?;
    let mut agents: Vec<_> = entries.iter().filter_map(read).collect();
    let first = featured();
    agents.sort_by_cached_key(|agent| {
        let place = first.iter().position(|known| known.id == agent.id);
        (place.unwrap_or(first.len()), agent.name.to_lowercase())
    });
    Some(agents)
}

/// Whether text from the registry can name a file or a folder of its own.
fn is_name(text: &str) -> bool {
    !text.is_empty() && !text.starts_with('.') && !text.contains(['/', '\\', '\0'])
}

fn home() -> PathBuf {
    env::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

/// `path` with a leading `~` made the user's folder.
pub fn expand(path: &str) -> PathBuf {
    match path.strip_prefix('~') {
        Some("") => home(),
        Some(rest) if rest.starts_with('/') => home().join(&rest[1..]),
        _ => PathBuf::from(path),
    }
}

/// An entry without an id or a command is skipped; whether a command can run is checked at its start.
fn commands(settings: &Settings) -> Vec<Agent> {
    let read = |text: &str| value::read(text.as_bytes());
    let list = settings.get(COMMANDS, |text| text.and_then(read));
    let list = list.as_ref().and_then(Value::as_array).unwrap_or_default();
    let agent = |entry: &Json| {
        let text = |key| string(entry, key).unwrap_or_default();
        let program = expand(text("executable").trim());
        let program = program.to_str().filter(|program| !program.is_empty())?;
        let name = match text("name").trim() {
            "" => Path::new(program).file_name()?.to_str()?,
            name => name,
        };
        let arguments = text("arguments").lines().filter(|line| !line.is_empty());
        Some(Agent {
            id: Some(text("id")).filter(|id| !id.is_empty())?.to_owned(),
            name: name.to_owned(),
            description: program.to_owned(),
            version: String::new(),
            source: Source::Command {
                program: program.to_owned(),
                environment: text("environment").to_owned(),
            },
            arguments: arguments.map(str::to_owned).collect(),
        })
    };
    list.iter().filter_map(agent).collect()
}

/// The `KEY=value` lines; blank ones and `#` comments are skipped.
fn environment(lines: &str, agent: &str) -> Result<Vec<(String, String)>, Failure> {
    let mut variables = Vec::new();
    for line in lines.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let named = |name: &str| {
            let plain = |c: char| c == '_' || c.is_ascii_alphanumeric();
            !name.is_empty()
                && !name.starts_with(|c: char| c.is_ascii_digit())
                && name.chars().all(plain)
        };
        let Some((name, value)) = line.split_once('=').filter(|(name, _)| named(name)) else {
            return Err(Failure::new(
                "%@ has an environment line that is not NAME=value: %@",
                &[agent, line],
            ));
        };
        variables.push((name.to_owned(), value.to_owned()));
    }
    Ok(variables)
}

fn find(name: &str, path: &str) -> Option<PathBuf> {
    let mut folders = path.split(':').filter(|folder| folder.starts_with('/'));
    folders.find_map(|folder| {
        let found = Path::new(folder).join(name);
        executable(&found).then_some(found)
    })
}

/// The command npx would run for the package `name` installed under `folder`.
fn package_program(name: &str, folder: &Path) -> Option<PathBuf> {
    let modules = folder.join("node_modules");
    let manifest = fs::read(modules.join(name).join("package.json")).ok()?;
    let manifest = value::read(&manifest)?;
    let short = name.rsplit('/').next()?;
    let program = match manifest.get("bin")? {
        Value::String(_) => short,
        Value::Object(programs) => match &programs[..] {
            [(only, _)] => only,
            _ => programs
                .iter()
                .find(|(name, _)| name == short)
                .map(|_| short)?,
        },
        _ => return None,
    };
    let program = modules
        .join(".bin")
        .join(Some(program).filter(|name| is_name(name))?);
    executable(&program).then_some(program)
}

#[derive(Debug, Default)]
struct Known {
    agents: Vec<Agent>,
    at: Option<Instant>,
    /// The PATH of the user's shell: an app opened from the desktop has none of what their profile adds, where node and
    /// the agents usually are.
    path: Option<String>,
    /// Folders of versions started or being installed this run: a conversation may still use them.
    used: HashSet<PathBuf>,
}

pub struct Catalog {
    folder: PathBuf,
    settings: Arc<Settings>,
    fetch: Fetch,
    known: Mutex<Known>,
    /// Held while the registry loads, then while an agent installs: a second start waits for the first.
    loading: Mutex<()>,
    installing: Mutex<()>,
}

impl fmt::Debug for Catalog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Catalog").field(&self.folder).finish()
    }
}

impl Catalog {
    pub fn new(folder: PathBuf, settings: Arc<Settings>, fetch: Fetch) -> Self {
        let known = Known {
            agents: featured(),
            ..Known::default()
        };
        Self {
            folder,
            settings,
            fetch,
            known: Mutex::new(known),
            loading: Mutex::default(),
            installing: Mutex::default(),
        }
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn agent(&self, id: &str) -> Option<Agent> {
        let known = self
            .known()
            .agents
            .iter()
            .find(|agent| agent.id == id)
            .cloned();
        known.or_else(|| {
            commands(&self.settings)
                .into_iter()
                .find(|agent| agent.id == id)
        })
    }

    pub fn featured(agent: &Agent) -> bool {
        matches!(agent.source, Source::Command { .. })
            || featured().iter().any(|known| known.id == agent.id)
    }

    /// Reads the registry kept on disk when it is recent, else gets it again. Waits on the network.
    pub fn load(&self) {
        let _one = self.loading.lock().unwrap_or_else(PoisonError::into_inner);
        if self.known().at.is_some_and(|at| at.elapsed() < DAY) {
            return;
        }
        let file = self.folder.join("registry.json");
        let modified = fs::metadata(&file).and_then(|kept| kept.modified()).ok();
        let recent = modified.is_some_and(|at| at.elapsed().is_ok_and(|age| age < DAY));
        let fresh = if recent {
            None
        } else {
            (self.fetch)(REGISTRY, LARGEST_REGISTRY).filter(|text| parse(text).is_some())
        };
        if let Some(text) = &fresh {
            let _ = fs::create_dir_all(&self.folder).and_then(|()| replace(&file, text));
            self.save_icons(text);
        }
        let agents = fresh.or_else(|| fs::read(&file).ok());
        let agents = agents.and_then(|text| parse(&text));
        let mut known = self.known();
        if let Some(agents) = agents {
            known.agents = agents;
        }
        known.at = Some(Instant::now());
    }

    fn save_icons(&self, registry: &[u8]) {
        let registry = value::read(registry);
        let entries = registry.as_ref().and_then(|r| r.get("agents")?.as_array());
        let folder = self.folder.join("icons");
        let _ = fs::create_dir_all(&folder);
        std::thread::scope(|scope| {
            for entry in entries.unwrap_or_default() {
                let id = string(entry, "id").filter(|id| is_name(id));
                let icon = string(entry, "icon").filter(|url| url.starts_with("https://"));
                let (Some(id), Some(icon)) = (id, icon) else {
                    continue;
                };
                let file = folder.join(format!("{id}.svg"));
                scope.spawn(move || {
                    if let Some(icon) = (self.fetch)(icon, LARGEST_ICON) {
                        let _ = replace(&file, &icon);
                    }
                });
            }
        });
    }

    /// The icon the registry ships, which the interface can show without a request.
    pub fn icon(&self, id: &str) -> Option<String> {
        let icon = fs::read(self.folder.join("icons").join(format!("{id}.svg"))).ok()?;
        let icon = crate::agents::page::base64(&icon);
        Some(format!("data:image/svg+xml;base64,{icon}"))
    }

    fn path(&self) -> String {
        if let Some(path) = &self.known().path {
            return path.clone();
        }
        let mark = "__LILO_PATH__";
        let print = format!("printf '{mark}%s{mark}' \"$PATH\"");
        let shell = env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_owned());
        let said = run(&shell, &["-ilc", &print], Duration::from_secs(5));
        let said = said.map(|(_, said)| said).unwrap_or_default();
        let found = said.split(mark).nth(1).filter(|path| !path.is_empty());
        let path = found.map_or_else(|| USUAL.to_owned(), |path| format!("{path}:{USUAL}"));
        self.known().path = Some(path.clone());
        path
    }

    /// The agents this machine can start: those of npx or uvx need it on the user's PATH.
    pub fn runnable(&self) -> Vec<Agent> {
        let path = self.path();
        let (npx, uvx) = (find("npx", &path).is_some(), find("uvx", &path).is_some());
        let mut agents = self.known().agents.clone();
        agents.retain(|agent| match agent.source {
            Source::Npx { .. } => npx,
            Source::Uvx { .. } => uvx,
            Source::Binary { .. } | Source::Command { .. } => true,
        });
        agents.extend(commands(&self.settings));
        agents
    }

    /// The command that starts `agent`, which is installed first when it has to be: it can wait for minutes.
    pub fn launch(&self, agent: &Agent) -> Result<Launch, Trouble> {
        let path = self.path();
        let node = "%@ needs Node.js: install it from nodejs.org, then try again.";
        let needs = |key| Failure::new(key, &[&agent.name]);
        let mut launch = Launch {
            environment: vec![("PATH".to_owned(), path.clone())],
            ..Launch::default()
        };
        match &agent.source {
            Source::Npx { package } => {
                let pinned = package.strip_suffix(&agent.version);
                let pinned = pinned.and_then(|name| name.strip_suffix('@'));
                if let Some(name) = pinned.filter(|_| is_name(&agent.version)) {
                    launch.program = self.install_package(agent, package, name, &path)?;
                } else {
                    launch.program = find("npx", &path).ok_or_else(|| needs(node))?;
                    // An empty prefix keeps npx from reading the tree of the project the agent works in.
                    let prefix = self.folder.join("npx");
                    let _ = fs::create_dir_all(&prefix);
                    let prefix = prefix.to_string_lossy().into_owned();
                    launch.arguments =
                        vec!["--yes".into(), "--prefix".into(), prefix, package.clone()];
                }
            }
            Source::Uvx { package } => {
                let uv = "%@ needs uv: install it from astral.sh/uv, then try again.";
                launch.program = find("uvx", &path).ok_or_else(|| needs(uv))?;
                launch.arguments = vec![package.clone()];
            }
            Source::Binary {
                archive,
                program,
                sha256,
            } => launch.program = self.install_archive(agent, archive, program, sha256)?,
            Source::Command {
                program,
                environment: lines,
            } => {
                if !program.starts_with('/') || !executable(Path::new(program)) {
                    let key = "%@ must be the full path of an executable file: %@";
                    return Err(Failure::new(key, &[&agent.name, program]).into());
                }
                launch.program = PathBuf::from(program);
                launch.environment.extend(environment(lines, &agent.name)?);
            }
        }
        launch.arguments.extend(agent.arguments.iter().cloned());
        Ok(launch)
    }

    /// Installs a pinned npm agent once for each version: npx would ask the registry, load the project's tree and keep
    /// its own node alive on every start.
    fn install_package(
        &self,
        agent: &Agent,
        package: &str,
        name: &str,
        path: &str,
    ) -> Result<PathBuf, Failure> {
        let _one = self
            .installing
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let versions = self.folder.join("npm").join(&agent.id);
        let target = versions.join(&agent.version);
        self.known().used.insert(target.clone());
        if let Some(program) = package_program(name, &target) {
            self.prune(&versions);
            return Ok(program);
        }
        let npm = find("npm", path).ok_or_else(|| {
            let key = "%@ needs Node.js: install it from nodejs.org, then try again.";
            Failure::new(key, &[&agent.name])
        })?;
        let failed = || Failure::new("%@ could not be installed.", &[&agent.name]);
        self.prune(&versions);
        // Installed aside then moved, so that an install cut short never passes for a whole one.
        let staging = versions.join(format!(".{}", agent.version));
        fs::create_dir_all(&staging).map_err(|_| failed())?;
        let (npm, prefix) = (npm.to_string_lossy(), staging.to_string_lossy());
        let environment = format!("PATH={path}");
        let arguments = [
            &*environment,
            &npm,
            "install",
            "--prefix",
            &prefix,
            "--no-audit",
            "--no-fund",
            "--loglevel=error",
            package,
        ];
        let installed = run("/usr/bin/env", &arguments, Duration::from_mins(10));
        let installed =
            installed.is_some_and(|(ok, _)| ok) && package_program(name, &staging).is_some();
        let moved = installed && {
            let _ = fs::remove_dir_all(&target);
            fs::rename(&staging, &target).is_ok()
        };
        let _ = fs::remove_dir_all(&staging);
        package_program(name, &target)
            .filter(|_| moved)
            .ok_or_else(failed)
    }

    /// Removes the versions of an agent nothing started this run, and what an install cut short left: each can weigh
    /// hundreds of megabytes.
    fn prune(&self, versions: &Path) {
        let used = self.known().used.clone();
        for old in fs::read_dir(versions).into_iter().flatten().flatten() {
            if !used.contains(&old.path()) {
                let _ = fs::remove_dir_all(old.path());
            }
        }
    }

    /// Gets the agent's archive once for each version, and unpacks it only when it is the one the registry vouches for.
    fn install_archive(
        &self,
        agent: &Agent,
        archive: &str,
        program: &str,
        sha256: &str,
    ) -> Result<PathBuf, Failure> {
        let _one = self
            .installing
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let fail = |key| Failure::new(key, &[&agent.name]);
        let failed = || fail("%@ could not be installed.");
        let versions = self.folder.join("bin").join(&agent.id);
        let version = if agent.version.is_empty() {
            sha256
        } else {
            &agent.version
        };
        let target = versions.join(
            Some(version)
                .filter(|name| is_name(name))
                .ok_or_else(failed)?,
        );
        let inside = Path::new(program.trim_start_matches("./"));
        let plain = |part| matches!(part, std::path::Component::Normal(_));
        if !inside.components().all(plain) {
            return Err(failed());
        }
        let program = target.join(inside);
        self.known().used.insert(target.clone());
        self.prune(&versions);
        if executable(&program) {
            return Ok(program);
        }
        let bytes = (self.fetch)(archive, LARGEST_ARCHIVE)
            .ok_or_else(|| fail("%@ could not be downloaded."))?;
        if sha256::hex(&bytes) != sha256 {
            return Err(fail("%@ did not match its checksum and was not installed."));
        }
        let _ = fs::remove_dir_all(&target);
        let unpack = || {
            fs::create_dir_all(&target).ok()?;
            let file = target.with_extension("download");
            fs::write(&file, &bytes).ok()?;
            let (from, to) = (file.to_string_lossy(), target.to_string_lossy());
            let done = if archive.to_lowercase().ends_with(".zip") {
                run(
                    "/usr/bin/unzip",
                    &["-q", "-o", &from, "-d", &to],
                    Duration::from_mins(2),
                )
            } else {
                run(
                    "/usr/bin/tar",
                    &["-xf", &from, "-C", &to],
                    Duration::from_mins(2),
                )
            };
            let _ = fs::remove_file(&file);
            done.filter(|(ok, _)| *ok)
        };
        if unpack().is_none() || !executable(&program) {
            let _ = fs::remove_dir_all(&target);
            return Err(failed());
        }
        Ok(program)
    }
}

/// Writes a file whole or not at all.
pub fn replace(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut fresh = file.as_os_str().to_owned();
    fresh.push(".new");
    fs::write(&fresh, bytes)?;
    fs::rename(&fresh, file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::scratch::Scratch;

    fn settings(text: &str) -> Arc<Settings> {
        let settings = Settings::default();
        settings.set(COMMANDS, Some(text));
        Arc::new(settings)
    }

    #[test]
    fn a_registry_gives_the_agents_this_system_can_run() {
        let platform = format!("darwin-{}", env::consts::ARCH);
        let registry = format!(
            r#"{{"agents":[
                {{"id":"zeta","name":"Zeta","distribution":{{"uvx":{{"package":"zeta","args":["acp"]}}}}}},
                {{"id":"alpha","name":"alpha","version":"1.0","distribution":{{"binary":{{"{platform}":{{"archive":"https://example.com/a.zip","cmd":"./a","sha256":"AB"}}}},"npx":{{"package":"a"}}}}}},
                {{"id":"gemini","name":"Gemini CLI","distribution":{{"npx":{{"package":"@google/gemini-cli"}}}}}},
                {{"id":"plain","name":"Plain","distribution":{{"binary":{{"{platform}":{{"archive":"http://example.com/a.zip","cmd":"a","sha256":"AB"}}}}}}}},
                {{"id":"../up","name":"Up","distribution":{{"npx":{{"package":"up"}}}}}}
            ]}}"#
        );
        let agents = parse(registry.as_bytes()).unwrap();
        let ids: Vec<_> = agents.iter().map(|agent| &*agent.id).collect();
        assert_eq!(ids, ["gemini", "alpha", "zeta"]);
        let Source::Binary { sha256, .. } = &agents[1].source else {
            panic!("the binary comes before npx");
        };
        assert_eq!(sha256, "ab");
        assert_eq!(agents[2].arguments, ["acp"]);
        assert!(parse(b"<html>").is_none());
    }

    #[test]
    fn the_users_own_commands_start_with_their_variables() {
        let folder = Scratch::new();
        let program = folder.program("agent", "#!/bin/sh\n");
        let program = program.to_str().unwrap();
        let list = format!(
            r##"[{{"id":"mine","executable":"{program}","arguments":"--acp\n\n-v","environment":"# key\nA_1=b=c\n"}},
                {{"id":"bad","name":"Bad","executable":"{program}","environment":"1A=b"}},
                {{"id":"gone","name":"Gone","executable":"nowhere"}},{{"executable":"{program}"}}]"##
        );
        let fetch: Fetch = Box::new(|_, _| None);
        let catalog = Catalog::new(folder.0.join("Agents"), settings(&list), fetch);
        catalog.known().path = Some("/bin".into());
        let launch = |id| catalog.launch(&catalog.agent(id).unwrap());
        let mine = launch("mine").unwrap();
        assert_eq!(catalog.agent("mine").unwrap().name, "agent");
        assert_eq!(mine.arguments, ["--acp", "-v"]);
        let variable = |key: &str, value: &str| (key.to_owned(), value.to_owned());
        assert_eq!(
            mine.environment,
            [variable("PATH", "/bin"), variable("A_1", "b=c")]
        );
        for (id, said) in [("bad", "1A=b"), ("gone", "nowhere")] {
            let Err(Trouble::Lilo(failure)) = launch(id) else {
                panic!("{id} starts");
            };
            assert_eq!(failure.args[1], said);
        }
        let runnable: Vec<_> = catalog
            .runnable()
            .into_iter()
            .map(|agent| agent.id)
            .collect();
        assert_eq!(runnable, ["mine", "bad", "gone"]);
    }

    #[test]
    fn an_archive_is_unpacked_only_when_its_checksum_is_right() {
        let folder = Scratch::new();
        folder.program("a/run", "#!/bin/sh\n");
        let (archive, from) = (folder.0.join("a.tar"), folder.0.join("a"));
        let (file, from) = (archive.to_str().unwrap(), from.to_str().unwrap());
        run(
            "/usr/bin/tar",
            &["-cf", file, "-C", from, "run"],
            Duration::from_secs(10),
        )
        .unwrap();
        let bytes = fs::read(&archive).unwrap();
        let digest = sha256::hex(&bytes);
        let fetch: Fetch = Box::new(move |_, _| Some(bytes.clone()));
        let catalog = Catalog::new(folder.0.join("Agents"), settings("[]"), fetch);
        let install = |version: &str, sha256: &str, program: &str| {
            let agent = Agent {
                version: version.to_owned(),
                ..featured().remove(0)
            };
            catalog.install_archive(&agent, "https://example.com/a.tar", program, sha256)
        };
        assert!(install("1", "00", "run").is_err());
        assert!(!folder.0.join("Agents/bin/claude-acp/1").exists());
        assert!(install("1", &digest, "../run").is_err());
        let old = folder.0.join("Agents/bin/claude-acp/0/run");
        folder.write("Agents/bin/claude-acp/0/run", "");
        let program = install("1", &digest, "./run").unwrap();
        assert!(executable(&program) && !old.exists());
        assert_eq!(install("1", "00", "run").unwrap(), program);
    }
}
