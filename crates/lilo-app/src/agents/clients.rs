//! The agent apps Settings lists: each one's entry for Lilo in its configuration, and what it may do.
use super::{App, Host, Result, Value, post, say};
use crate::tabs::plain;
use lilo_core::{
    agents::{
        clients::{Harness, Known, Registry},
        log::private_folder,
        permissions,
        value::{self, Json},
    },
    chrome, object,
    outside::outside,
};
use lilo_store::import::base64;
use stitch_sdk::window::Shell;

/// The icon of an agent's application, or of the terminal its command-line tool runs in.
fn icon(known: &Known) -> Option<String> {
    let png = known.harness.app.and_then(|app| Shell::app_icon(app, 64));
    let png = png.or_else(|| Shell::app_icon("com.apple.Terminal", 64).filter(|_| known.tool))?;
    let mut url = b"data:image/png;base64,".to_vec();
    base64(&mut url, &png);
    String::from_utf8(url).ok()
}

impl App {
    /// The user's apps, and the helper of this Lilo each one starts.
    pub(crate) fn registry(&self) -> Registry {
        let folder = self.profiles.home.folder().file_name();
        let nightly = folder.is_some_and(|name| name == "Lilo-Nightly");
        Registry {
            home: self.imports.home.borrow().clone(),
            helper: self
                .profiles
                .helpers
                .join("lilo-mcp")
                .to_string_lossy()
                .into_owned(),
            name: if nightly { "lilo-nightly" } else { "lilo" },
        }
    }

    /// Removing the app also forgets the agents it connected as, and how they act on pages.
    fn forget_client(&self, harness: &Harness) {
        let settings = &self.profiles.home.settings;
        for name in permissions::allowed_clients(settings) {
            if Harness::by_client(&name).is_some_and(|known| known.id == harness.id) {
                self.revoke_agent(&name);
            }
        }
        permissions::set_client(settings, harness.id, &Json::Null);
    }

    fn revoke_agent(&self, name: &str) {
        permissions::revoke(&self.profiles.home.settings, name);
        let members = self.agents.members.borrow();
        let known = members
            .iter()
            .filter(|member| member.session.info().client == name);
        let known: Vec<_> = known
            .map(|member| std::sync::Arc::clone(&member.session))
            .collect();
        drop(members);
        for session in known {
            session.close();
            self.end_agent(session.id);
        }
    }
}

impl Host {
    fn agent_event(&self, event: &Json) {
        chrome::send(self.id, value::text(event).as_bytes());
    }

    fn agent_said(&self, action: &str, message: String, level: &str) {
        self.agent_event(&object! {
            "event" => "settingsActionCompleted", "action" => action, "message" => message, "level" => level,
        });
    }

    fn list_agent_clients(&self, registry: &Registry) {
        let known = registry.known().into_iter().map(|known| {
            object! {
                "id" => known.harness.id, "configured" => known.configured, "stale" => known.stale,
                "copyOnly" => known.copy_only, "icon" => icon(&known),
            }
        });
        let (allowed, permissions) = permissions::describe(&self.app.profiles.home.settings);
        self.agent_event(&object! {
            "event" => "agentClientsLoaded", "clients" => known.collect::<Vec<_>>(),
            "allowed" => allowed, "permissions" => permissions,
        });
    }

    pub(super) fn agent_clients(&self, action: &str, payload: &Value<'_>) -> Result<()> {
        let text = |key| payload.get(key).and_then(Value::as_str).unwrap_or_default();
        let settings = &self.app.profiles.home.settings;
        let harness = Harness::by_id(text("client"));
        let registry = self.app.registry();
        match (action, harness) {
            ("connectAgentClient" | "removeAgentClient", Some(harness)) => {
                let (window, remove) = (self.id, action == "removeAgentClient");
                // Claude Code's own tool can take seconds.
                std::thread::spawn(move || {
                    let done = if remove {
                        registry.remove(harness).map(|()| "Removed Lilo")
                    } else {
                        registry.connect(harness)
                    };
                    post(move |app| {
                        if remove && done.is_ok() {
                            app.forget_client(harness);
                        }
                        let (said, level) = match done {
                            Ok(done) => (say(done), "info"),
                            Err(failure) => (failure.say(say), "error"),
                        };
                        if let Some(host) = app.windows().into_iter().find(|host| host.id == window)
                        {
                            host.agent_said("connectAgentClient", said, level);
                            host.list_agent_clients(&registry);
                        }
                    });
                });
                return Ok(());
            }
            ("connectAgentClient", None) => {
                outside().copy(&plain(&registry.generic()))?;
                self.agent_said(action, say("Copied the MCP configuration"), "info");
            }
            ("previewAgentClient", Some(harness)) => {
                let remove = payload.get("remove").is_some_and(Value::truthy);
                let preview = registry.preview(harness, remove);
                let lines = preview.lines.into_iter().map(|line| {
                    object! { "number" => line.number, "removed" => line.removed, "text" => line.text }
                });
                self.agent_event(&object! {
                    "event" => "agentClientPreview", "client" => harness.id, "remove" => remove,
                    "path" => preview.path, "command" => preview.command, "snippet" => preview.snippet,
                    "blocked" => preview.blocked.map(|failure| failure.say(say)),
                    "lines" => lines.collect::<Vec<_>>(),
                });
                return Ok(());
            }
            ("copyAgentClientEntry", Some(harness)) => {
                outside().copy(&plain(&registry.snippet(harness)))?;
                self.agent_said(action, say("Copied Lilo's entry"), "info");
                return Ok(());
            }
            ("revealAgentClientConfig", Some(harness)) => {
                let file = registry.home.join(harness.path());
                outside().reveal(if file.exists() {
                    &file
                } else {
                    file.parent().unwrap_or(&file)
                })?;
                return Ok(());
            }
            ("revokeAgentClient", _) => self.app.revoke_agent(text("name")),
            ("setAgentClientPermission", _) => {
                permissions::set_client(settings, text("key"), payload);
            }
            ("getAgentActionLog", _) => {
                let log = lilo_core::agents::log::Log::new(
                    self.app.profiles.home.folder().join("Agents/Actions"),
                );
                self.agent_event(&log.tail(&permissions::allowed_clients(settings)));
                return Ok(());
            }
            ("openAgentActionLog", _) => {
                let folder = self.app.profiles.home.folder().join("Agents/Actions");
                private_folder(&folder)?;
                outside().open_path(&folder)?;
                return Ok(());
            }
            ("getAgentClients" | "removeAgentClient", _) => {}
            _ => return Ok(()),
        }
        self.list_agent_clients(&registry);
        Ok(())
    }
}
