//! The interface's side of conversations: starting one, prompting, answering, and what the Ask bar and the Agents
//! popover show.
use super::{
    super::{Host, Result, Value, parse_id, terminal::theme::home, tools::back, words::say},
    Id, format_id, object, post, prompt, send, set, value,
};
use lilo_core::{
    agents::sha256,
    conversations::{
        self as talks,
        catalog::{Catalog, Source, expand},
        checkpoints::plain,
    },
    handler::conversations::heading,
    outside::outside,
};
use lilo_store::tabs::{Field, Node, Tabs};
use std::{
    fs,
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    sync::Arc,
};
use stitch_sdk::window::FileDialogOptions;

/// Projects offered, the home folder aside.
const PROJECTS: usize = 7;
/// What the Ask bar shows of the page's selection.
const SELECTION: usize = 200;
/// The files that open, by their extension: an app or a script an agent names is only shown.
const DOCUMENTS: &[&str] = &[
    "c", "cc", "conf", "cpp", "cs", "css", "csv", "diff", "gif", "go", "h", "heic", "hpp", "htm",
    "html", "ini", "java", "jpeg", "jpg", "js", "json", "jsx", "kt", "less", "lock", "log", "m",
    "md", "mdx", "mm", "patch", "pdf", "php", "plist", "png", "rb", "rs", "rst", "rtf", "scss",
    "sql", "svelte", "svg", "swift", "tex", "tiff", "toml", "ts", "tsv", "tsx", "txt", "vue",
    "webp", "xml", "yaml", "yml", "zig",
];

/// `path` without the line, and column, that follow it.
fn without_line(path: &str) -> &str {
    let mut path = path;
    for _ in 0..2 {
        match path.rsplit_once(':') {
            Some((rest, line))
                if !line.is_empty() && line.bytes().all(|byte| byte.is_ascii_digit()) =>
            {
                path = rest;
            }
            _ => break,
        }
    }
    path
}

fn opens(file: &Path) -> bool {
    let plain = fs::metadata(file)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 == 0);
    let extension = file.extension().and_then(|extension| extension.to_str());
    plain
        && extension.is_some_and(|extension| DOCUMENTS.contains(&&*extension.to_ascii_lowercase()))
}

impl Host {
    pub(crate) fn agents_enabled(&self) -> bool {
        let settings = &self.app.profiles.home.settings;
        settings.get("agentsEnabled", |on| on == Some("true")) && self.private_space().is_none()
    }

    pub(crate) fn conversation_action(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        match action {
            "chooseConversationProject" => return self.choose_project(),
            "askAgent" => return self.ask_agent(),
            _ => {}
        }
        let text = |key| payload.get(key).and_then(Value::as_str).unwrap_or_default();
        let given = |key| payload.get(key).is_some_and(Value::truthy);
        let checkpoint = || {
            let index = payload.get("checkpoint").and_then(Value::as_i64);
            index.and_then(|index| usize::try_from(index).ok())
        };
        let Some(host) = self.app.conversations.host() else {
            return Ok(());
        };
        let tab = parse_id(text("tabId")).unwrap_or_default();
        let request = text("requestId");
        match action {
            "startConversation" => self.start_conversation(&host, payload),
            "sendConversationPrompt" => {
                self.prompt(&host, tab, payload, given("interrupt"));
            }
            "cancelConversation" => host.cancel(tab),
            "answerConversation" => {
                let option = payload.get("optionId").and_then(Value::as_str);
                host.answer(tab, request, option);
            }
            "answerConversationQuestion" => {
                let mut answer = text("action");
                // Accepting a page is the consent to open it.
                if answer == "accept"
                    && let Some(url) = host.asked_page(tab, request)
                    && self.new_tab(&url, false).is_err()
                {
                    answer = "cancel";
                }
                let values = payload.get("content").cloned().map(Value::into_owned);
                host.answer_question(tab, request, answer, values);
            }
            "setConversationMode" => host.set_mode(tab, text("modeId")),
            "setConversationConfig" => {
                if let Some(choice) = payload.get("value") {
                    host.set_option(tab, text("configId"), choice.clone().into_owned());
                }
            }
            "showConversation" => {
                let visible = payload.get("visible").is_none_or(Value::truthy);
                self.show_conversation(tab, visible);
            }
            "restoreConversation" => {
                if let Some(checkpoint) = checkpoint() {
                    host.restore(tab, checkpoint);
                }
            }
            "undoConversationFile" => {
                if let Some(checkpoint) = checkpoint() {
                    host.undo(tab, text("path"), checkpoint);
                }
            }
            "loadAgentCatalog" => self.load_agents(host, given("refresh")),
            "checkAgent" => host.check(text("agentId"), None),
            "signInAgent" => host.sign_in_agent(text("agentId"), text("methodId")),
            "loadConversations" => {
                self.app.register_conversations();
                send(self.id, &self.app.conversation_list());
            }
            "searchConversationFiles" => {
                let (window, cwd) = (self.id, text("cwd").to_owned());
                let query = text("query").to_owned();
                std::thread::spawn(move || {
                    let files = host.search_files(&query, Path::new(&cwd));
                    let event = object! {
                        "event" => "conversationFiles", "cwd" => cwd, "query" => query, "files" => files,
                    };
                    post(move |_| send(window, &event));
                });
            }
            "previewConversationArtifact" => {
                self.preview_artifact(tab, text("code"), text("language") == "svg")?;
            }
            "authenticateConversation" => host.authenticate(tab, text("methodId")),
            "answerConversationSignIn" => self.app.answer_sign_in(tab, text("text")),
            "openConversationSignInTerminal" => host.move_sign_in(tab),
            "loadConversationCommands" => host.load_commands(tab),
            "switchConversationAgent" => host.switch_agent(tab, text("agentId")),
            "openConversationChanges" if host.row(tab).is_some() => {
                self.show_changes(Some(tab), host.first_checkpoint(tab))?;
            }
            "openConversationFile" => {
                let Some(folder) = host.working_folder(tab) else {
                    return Ok(());
                };
                let file = plain(&folder.join(expand(without_line(text("path")))));
                if file.exists() {
                    if opens(&file) && !given("reveal") {
                        outside().open_path(&file)?;
                    } else {
                        outside().reveal(&file)?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn choose_project(&self) -> Result<()> {
        let chosen = outside().open_file(&FileDialogOptions {
            can_choose_directories: true,
            ..FileDialogOptions::default()
        })?;
        if let Some(folder) = chosen.first() {
            let path = folder.to_string_lossy().into_owned();
            send(
                self.id,
                &object! { "event" => "conversationProjectChosen", "path" => path },
            );
        }
        Ok(())
    }

    /// Opens the Ask bar, with the start of what is selected in the page.
    fn ask_agent(&self) -> Result<()> {
        if !self.agents_enabled() {
            return Ok(());
        }
        let open = |window: &Self, selection: &str| {
            let event = object! { "event" => "openAskBar", "selection" => selection };
            window.ask(value::text(&event).as_bytes())
        };
        let web = self.active().and_then(lilo_core::page::view);
        let Some(view) = web else {
            return open(self, "");
        };
        let window = self.id;
        view.evaluate("String(getSelection()).trim()", move |selection| {
            let selection = selection.ok();
            let read = selection
                .as_deref()
                .and_then(|text| value::read(text.as_bytes()));
            let selected = read.as_ref().and_then(Value::as_str).unwrap_or_default();
            let start: String = selected.chars().take(SELECTION).collect();
            back(window, move |window| open(window, &start));
        })?;
        Ok(())
    }

    /// The folders a conversation can work in, most likely first: the active tab's, those of terminals, then those of
    /// other conversations, and the home folder.
    fn projects(&self, host: &talks::Host) -> Vec<String> {
        let core = self.core();
        let folder = |tabs: &Tabs, id: Id| {
            let tab = tabs.node(id)?.tab()?;
            let known = matches!(tab.get(Field::Kind), Some("terminal" | "agent"));
            tab.get(Field::Cwd)
                .filter(|folder| known && !folder.is_empty())
                .map(str::to_owned)
        };
        let active = self.active();
        let mut found: Vec<_> = active
            .and_then(|id| core.with_tabs(|tabs| folder(tabs, id)))
            .into_iter()
            .collect();
        for profile in self.app.profiles.opened() {
            profile.core.with_tabs(|tabs| {
                let terminals = self.app.terminals.ids().into_iter();
                found.extend(terminals.filter_map(|id| folder(tabs, id)));
            });
        }
        let own = self.app.profiles.home.folder();
        for tab in host.tabs() {
            let folder = host.working_folder(tab);
            let folder = folder.filter(|folder| !folder.starts_with(own));
            found.extend(folder.map(|folder| folder.to_string_lossy().into_owned()));
        }
        let mut folders: Vec<String> = Vec::new();
        for folder in found {
            if folders.len() < PROJECTS && !folders.contains(&folder) {
                folders.push(folder);
            }
        }
        let home = home().to_string_lossy().into_owned();
        if !folders.contains(&home) {
            folders.push(home);
        }
        folders
    }

    /// Sends the window the agents this machine can start. What is asked waits on the user's shell, or on the network.
    fn load_agents(&self, host: Arc<talks::Host>, refresh: bool) {
        let (window, projects) = (self.id, self.projects(&host));
        std::thread::spawn(move || {
            if refresh {
                host.catalog.load();
            }
            let agents = host.catalog.runnable().into_iter().map(|agent| {
                let mut row = object! {
                    "id" => &agent.id, "name" => &agent.name, "description" => &agent.description,
                };
                if Catalog::featured(&agent) {
                    set(&mut row, "featured", true);
                }
                if matches!(agent.source, Source::Command { .. }) {
                    set(&mut row, "command", true);
                }
                if let Some(icon) = host.catalog.icon(&agent.id) {
                    set(&mut row, "icon", icon);
                }
                let known = host.readiness(&agent.id);
                if let Some(readiness) = known.get("readiness") {
                    set(&mut row, "readiness", readiness.clone());
                }
                if known.get("checking").is_some_and(Value::truthy) {
                    set(&mut row, "checking", true);
                }
                row
            });
            let event = object! {
                "event" => "agentCatalog", "agents" => agents.collect::<Vec<_>>(), "projects" => projects,
                "home" => home().to_string_lossy().into_owned(),
            };
            post(move |_| send(window, &event));
        });
    }

    /// Starts a conversation in the window's space. On screen, it opens as a card over the active page unless the
    /// setting says a tab. Its folder can be a new checkout: found off the main thread, which then checks again.
    fn start_conversation(&self, host: &Arc<talks::Host>, payload: &Value<'_>) {
        let text = |key| payload.get(key).and_then(Value::as_str).unwrap_or_default();
        let (agent, project) = (text("agentId").to_owned(), text("cwd").to_owned());
        let Some(space) = self
            .space()
            .filter(|_| self.agents_enabled() && !agent.is_empty())
        else {
            return;
        };
        // The Ask bar's model, which the session opens with.
        let record = host.record(&agent);
        let config = record
            .as_ref()
            .and_then(|record| value::string(record, "modelConfigId"));
        if let (Some(model), Some(config)) = (payload.get("model"), config) {
            host.remember(&agent, config, Some(model.clone().into_owned()));
        }
        let (window, host) = (self.id, Arc::clone(host));
        let payload = payload.clone().into_owned();
        std::thread::spawn(move || {
            let placed = host.place(&project);
            post(move |app| {
                let window = app.windows().into_iter().find(|known| known.id == window);
                let Some(window) = window.filter(|window| window.agents_enabled()) else {
                    return;
                };
                let started = placed.map_err(Into::into).and_then(|folder| {
                    window.add_conversation(&host, space, &agent, &folder, &payload)
                });
                started.unwrap_or_else(Self::alert);
            });
        });
    }

    fn add_conversation(
        &self,
        host: &Arc<talks::Host>,
        space: Id,
        agent: &str,
        folder: &Path,
        payload: &Value<'_>,
    ) -> Result<()> {
        let core = self.core();
        let behind = payload.get("background").is_some_and(Value::truthy);
        let shown = !behind && self.space() == Some(space);
        let settings = &self.app.profiles.home.settings;
        let card = settings.get("agentConversationPlacement", |place| place != Some("tab"));
        let source = self.active().filter(|&tab| {
            let agent =
                core.with_tabs(|tabs| lilo_core::handler::conversations::is_agent(tabs, tab));
            shown && card && !agent
        });
        let window = (shown && source.is_none()).then_some(self.id);
        let title = say("New Conversation");
        let tab = core.add_conversation(space, agent, folder, &title, window)?;
        self.app.register_conversations();
        self.app.follow_conversation(tab);
        if let Some(source) = source {
            let event = object! {
                "event" => "openConversationCard", "tabId" => format_id(tab), "sourceTabId" => format_id(source),
            };
            send(self.id, &event);
        } else if window.is_some() {
            self.show()?;
        }
        self.prompt(host, tab, payload, false);
        self.app.settle()
    }

    /// Shows an HTML or SVG block of the thread as the page it is, among the conversation's. Its file is named after
    /// its content: the same block comes back to its page.
    fn preview_artifact(&self, tab: Id, code: &str, svg: bool) -> Result<()> {
        let folder = self.app.profiles.home.folder().join("Agents/Artifacts");
        let name = sha256::hex(code.as_bytes());
        let kind = if svg { "svg" } else { "html" };
        let file = folder.join(format!("{}.{kind}", &name[..16]));
        let url = prompt::file_url(&file);
        let core = self.core();
        let space = self.space();
        let open = core.with_tabs(|tabs| {
            let mut ids = super::super::tabs::open_tabs(tabs, space?).into_iter();
            ids.find(|&id| {
                let tab = tabs.node(id).and_then(Node::tab);
                tab.is_some_and(|tab| tab.get(Field::Url) == Some(&url))
            })
        });
        if let Some(open) = open {
            return self.select(open);
        }
        lilo_core::agents::log::private_folder(&folder)?;
        talks::catalog::replace(&file, code.as_bytes())?;
        let parent = core.with_tabs(|tabs| tabs.node(tab)?.parent);
        let Some(space) = space else { return Ok(()) };
        let id = core.add_agent_tab(space, parent)?;
        core.edit_tabs(|tabs, _| tabs.update(id, &[(Field::Url, Some(&url))]))?;
        self.select(id)
    }

    /// The menu of a conversation, which is one row: none of its folder's.
    pub(crate) fn conversation_menu(&self, menu: &mut crate::context::Menu, folder: Id) -> bool {
        let core = self.core();
        let found = core.with_tabs(|tabs| {
            let tab = heading(tabs, folder)?;
            let project = tabs.node(tab)?.tab()?.get(Field::Cwd).map(PathBuf::from);
            let folder = tabs.node(folder)?.folder()?;
            Some((tab, project, folder.children.len(), folder.collapsed))
        });
        let Some((tab, project, items, collapsed)) = found else {
            return false;
        };
        let key = format_id(tab);
        let on = |action| super::super::tabs::message(action, &[("tabId", &key)]);
        let host = self.app.conversations.host();
        let row = host.and_then(|host| host.row(tab));
        let busy = row.is_some_and(|row| row.state == talks::State::Busy);
        if busy {
            menu.add("Stop", on("cancelConversation"));
        }
        let versioned = project.is_some_and(|project| talks::checkpoints::root(&project).is_some());
        if versioned {
            menu.add("Review Changes", on("openConversationChanges"));
        }
        if items > 1 {
            let toggle = format!(
                r#"{{"action":"setTabFolderCollapsed","payload":{{"id":"{}","collapsed":{}}}}}"#,
                format_id(folder),
                !collapsed
            );
            menu.add(
                if collapsed {
                    "Show Pages"
                } else {
                    "Hide Pages"
                },
                toggle,
            );
        }
        if busy || versioned || items > 1 {
            menu.line();
        }
        let close = super::super::tabs::message("closeTab", &[("id", &key)]);
        menu.add("Close Conversation", close);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_an_agent_names_opens_only_as_a_document() {
        assert_eq!(without_line("src/main.rs:12:3"), "src/main.rs");
        assert_eq!(without_line("src/main.rs:12"), "src/main.rs");
        assert_eq!(without_line("notes:draft"), "notes:draft");
        let folder = std::env::temp_dir().join(format!("lilo-named-{}", std::process::id()));
        fs::create_dir_all(folder.join("bundle.html")).unwrap();
        for name in ["notes.md", "run.html", "tool.command", "plain"] {
            fs::write(folder.join(name), "").unwrap();
        }
        fs::set_permissions(folder.join("run.html"), fs::Permissions::from_mode(0o755)).unwrap();
        let open = |name: &str| opens(&folder.join(name));
        assert!(open("notes.md"));
        for name in [
            "run.html",
            "tool.command",
            "plain",
            "bundle.html",
            "gone.md",
        ] {
            assert!(!open(name), "{name}");
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
