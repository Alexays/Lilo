//! Where an agent's tabs go: a folder for each task in the Agents space of its profile, a private space for the
//! isolated ones, or the folder of the conversation it works for.
use super::{App, Id, Place, Rc, format_id, say};
use crate::profiles::Profile;
use lilo_core::{
    agents::{
        ToolError,
        page::Page,
        permissions,
        value::{self, Json},
    },
    handler::agents::shown,
    object, page,
};
use lilo_store::{import::host, tabs::Field};
use std::{collections::BTreeSet, fs, sync::Arc, time::Instant};
use stitch_sdk::{DataKinds, Navigate, json::Value};

type Done<T> = Result<T, ToolError>;

fn failed(error: impl std::fmt::Display) -> ToolError {
    ToolError::new(error.to_string())
}

impl App {
    /// The space the agent works in, made and emptied of past agents' work on its first use of the run.
    fn agent_place(self: &Rc<Self>, session: u64) -> Done<(Rc<Profile>, Id)> {
        let found = self
            .agents
            .with(session, |member| (member.conversation(), member.profile));
        let (conversation, profile) =
            found.ok_or_else(|| ToolError::new("The agent was stopped"))?;
        if let Some(tab) = conversation {
            let holder = self.holder(tab);
            let (profile, space, folder) =
                holder.ok_or_else(|| ToolError::new("The conversation's Space is gone"))?;
            self.agents.with(session, |member| {
                member.folders = folder.map(|folder| (None, folder)).into_iter().collect();
            });
            return Ok((profile, space));
        }
        self.agents_place(profile)
    }

    fn agents_place(self: &Rc<Self>, profile: Option<Id>) -> Done<(Rc<Profile>, Id)> {
        let home = &self.profiles.home;
        let own = profile.is_none();
        let id = profile.unwrap_or_else(|| home.make_agents_profile());
        let known = home.agents_space(id);
        let fresh = !known.is_some_and(|space| self.agents.cleaned.borrow().contains(&space));
        let closed = !self
            .profiles
            .opened()
            .iter()
            .any(|p| p.core.profile_id() == id);
        if fresh && own && closed && self.agents_alone_in(id) {
            // What a run that ended without its cleanup left.
            let _ = fs::remove_dir_all(home.profile_dir(id).join("Stitch"));
        }
        let profile = self.profiles.load(id, true).map_err(failed)?;
        let space = profile
            .core
            .make_agents_space(&say("Agents"))
            .map_err(failed)?;
        if fresh {
            self.agents.cleaned.borrow_mut().insert(space);
            let gone = profile.core.clean_agents_space(space).map_err(failed)?;
            self.release(&gone).map_err(failed)?;
            if own && closed && self.agents_alone_in(id) {
                profile.core.forget_visits().map_err(failed)?;
            }
        }
        Ok((profile, space))
    }

    /// Whether only agents have spaces in `profile`; a private one keeps nothing there.
    fn agents_alone_in(&self, profile: Id) -> bool {
        let agents = self.profiles.home.agents_spaces();
        let mut spaces = self.profiles.home.profile_spaces(profile).into_iter();
        spaces.all(|space| agents.contains(&space) || self.profiles.owns(space))
    }

    /// The folder of the agent's task, made with its first tab.
    fn agent_folder(
        self: &Rc<Self>,
        session: u64,
        create: bool,
    ) -> Done<(Rc<Profile>, Id, Option<Id>)> {
        let (profile, space) = self.agent_place(session)?;
        let (folder, name) = self
            .agents
            .with(session, |m| (m.folder(), m.folder_name()))
            .unwrap_or_default();
        let folder = folder.filter(|&folder| profile.core.folder_in(folder, space).is_some());
        if folder.is_some() || !create {
            return Ok((profile, space, folder));
        }
        let folder = profile
            .core
            .add_agent_folder(space, &name)
            .map_err(failed)?;
        self.agents.with(session, |member| {
            let title = member.title.clone();
            member.folders.retain(|(known, _)| *known != title);
            member.folders.push((title, folder));
        });
        Ok((profile, space, Some(folder)))
    }

    /// The task an agent names, whose folder its untitled calls use from then on: the untitled folder takes the first
    /// name. A conversation of Lilo's own keeps its one folder.
    pub(super) fn name_task(&self, session: u64, title: Option<&str>) {
        let title = title.map(str::trim).filter(|title| !title.is_empty());
        let title = title.map(|title| title.chars().take(60).collect::<String>());
        let renamed = self.agents.with(session, |member| {
            let title = title.filter(|_| member.conversation().is_none())?;
            member.title = Some(title.clone());
            if member.folder().is_some() {
                return None;
            }
            let untitled = member
                .folders
                .iter_mut()
                .find(|(known, _)| known.is_none())?;
            untitled.0 = Some(title.clone());
            Some((untitled.1, title))
        });
        if let Some((folder, title)) = renamed.flatten()
            && let Some((profile, ..)) = self.holder(folder)
        {
            let _ = profile.core.name_folder(folder, &title);
        }
    }

    pub(super) fn agent_context(self: &Rc<Self>, session: u64, create: bool) -> Done<String> {
        let isolated = self.places(session).into_iter().any(|place| place.isolated);
        let (profile, space, folder) = self.agent_folder(session, create && !isolated)?;
        if folder.is_none() && !isolated {
            return Ok(
                "No tab group exists yet. Call tabs_context_mcp with createIfEmpty: true, or tabs_create_mcp.".to_owned(),
            );
        }
        let within = |app: &Self| {
            let mut places = app.places(session);
            let own = folder
                .map(|folder| profile.core.open_tabs_in(space, Some(folder)))
                .unwrap_or_default();
            places.retain(|place| place.isolated || own.contains(&place.tab));
            places
        };
        let mut places = within(self);
        if places.is_empty() && create {
            profile.core.add_agent_tab(space, folder).map_err(failed)?;
            places = within(self);
        }
        let entry = |place: Place| {
            let core = self.holder(place.tab).map(|(profile, ..)| profile);
            let known =
                core.and_then(|profile| profile.core.with_tabs(|tabs| shown(tabs, place.tab)));
            let (url, title) = known.unwrap_or_default();
            let mut entry = object! { "tabId" => self.agents.number(place.tab), "title" => title, "url" => url };
            if place.isolated {
                value::set(&mut entry, "isolated", true);
            }
            entry
        };
        let tabs: Vec<_> = places.into_iter().map(entry).collect();
        Ok(value::text(
            &object! { "availableTabs" => tabs, "tabGroupId" => folder.map(format_id) },
        ))
    }

    pub(super) fn new_agent_tab(self: &Rc<Self>, session: u64, isolated: bool) -> Done<String> {
        if !isolated {
            let (profile, space, folder) = self.agent_folder(session, true)?;
            let tab = profile.core.add_agent_tab(space, folder).map_err(failed)?;
            return Ok(format!(
                "Created new tab. Tab ID: {}",
                self.agents.number(tab)
            ));
        }
        let (known, name) = self
            .agents
            .with(session, |m| (m.isolated, m.folder_name()))
            .unwrap_or_default();
        let (profile, _) = self.agents_place(None)?;
        let space = if let Some(space) = known {
            space
        } else {
            let space = self.profiles.start(&profile.core).map_err(failed)?;
            self.profiles.sync_addons(&profile, false);
            profile.core.isolate(space, &name).map_err(failed)?;
            self.agents
                .with(session, |member| member.isolated = Some(space));
            space
        };
        let tab = profile.core.add_agent_tab(space, None).map_err(failed)?;
        Ok(format!(
            "Created new isolated tab, sharing no cookie or storage with your other tabs. Tab ID: {}",
            self.agents.number(tab)
        ))
    }

    pub(super) fn close_agent_tab(
        self: &Rc<Self>,
        session: u64,
        number: Option<&Value<'_>>,
    ) -> Done<String> {
        let (number, place) = self.agent_tab(session, number)?;
        let (profile, ..) = self
            .holder(place.tab)
            .ok_or_else(|| failed("The tab is gone"))?;
        profile
            .core
            .end_agent_tabs(place.space, &[place.tab])
            .map_err(failed)?;
        self.release(&[place.tab]).map_err(failed)?;
        if place.isolated && !self.places(session).iter().any(|place| place.isolated) {
            let space = self
                .agents
                .with(session, |member| member.isolated.take())
                .flatten();
            self.end_isolated(space);
        }
        self.mark_agents();
        Ok(format!("Closed tab {number}"))
    }

    fn places(&self, session: u64) -> Vec<Place> {
        let members = self.agents.members.borrow();
        let member = members.iter().find(|member| member.session.id == session);
        member
            .map(|member| self.agent_tabs(member))
            .unwrap_or_default()
    }

    /// The tab of the agent's own that `number` names: it reaches no other.
    pub(super) fn agent_tab(&self, session: u64, number: Option<&Value<'_>>) -> Done<(i64, Place)> {
        let number = number.and_then(|n| n.as_i64().or_else(|| n.as_str()?.parse().ok()));
        let number = number.ok_or_else(|| ToolError::new("tabId is required"))?;
        let stopped = self.agents.with(session, |member| {
            member.active = Instant::now();
            member.session.closed()
        });
        if stopped != Some(false) {
            return Err(ToolError::new("The agent was stopped"));
        }
        let tab = self.agents.numbered(number);
        if let Some(place) = self
            .places(session)
            .into_iter()
            .find(|place| Some(place.tab) == tab)
        {
            return Ok((number, place));
        }
        Err(ToolError::new(
            if tab.is_some_and(|tab| self.agents.ended.borrow().contains(&tab)) {
                format!(
                    "Tab {number} closed with the conversation that opened it, whose connection to Lilo ended (lilo-mcp quit or stayed away over 35 s): use tabs_create_mcp for a new one"
                )
            } else {
                format!("Tab {number} not found: use tabs_context_mcp to list your tabs")
            },
        ))
    }

    /// The page of the agent's tab, whether it was made for it, and whether it is signed in as the user.
    pub(super) fn agent_page_of(
        self: &Rc<Self>,
        number: i64,
        place: Place,
    ) -> Done<(Arc<Page>, bool, bool)> {
        let (profile, ..) = self
            .holder(place.tab)
            .ok_or_else(|| failed("The tab is gone"))?;
        let core = &profile.core;
        let (private, web) = core.with_tabs(|tabs| {
            let private = tabs
                .space(place.space)
                .is_none_or(|space| space.props.private);
            let tab = tabs.node(place.tab).and_then(|node| node.tab());
            let web = tab.is_some_and(|tab| {
                tab.get(Field::Kind).is_none_or(|kind| kind == "web")
                    && !tab
                        .get(Field::Url)
                        .is_some_and(|url| url.starts_with("chrome-extension:"))
            });
            (private, web)
        });
        if private && !place.isolated {
            return Err(ToolError::new(format!(
                "Tab {number} is a private tab: agents never read or act on private browsing"
            )));
        }
        if !web {
            return Err(ToolError::new(format!(
                "Tab {number} shows no web page agents can drive"
            )));
        }
        let (page, made) = self.agent_page(core, place.tab).map_err(failed)?;
        let hung = page::view(place.tab)
            .is_some_and(|view| view.state().is_ok_and(|state| state.unresponsive()));
        if hung {
            return Err(ToolError::coded(
                format!(
                    "Tab {number} is not responding: its page is stuck. Ask the user to wait, reload or close it in Lilo, or close it with tabs_close_mcp"
                ),
                "needs_user",
            ));
        }
        self.agents
            .members
            .borrow_mut()
            .iter_mut()
            .for_each(|member| {
                if member
                    .session
                    .calls()
                    .iter()
                    .any(|call| call.tab() == Some(number))
                {
                    member.acted.insert(place.tab, Instant::now());
                }
            });
        let personal =
            !place.isolated && self.profiles.home.agents_profile() != Some(place.profile);
        Ok((page, made, personal))
    }

    pub(super) fn agent_hosts(&self, session: u64) -> Vec<String> {
        let places = self.places(session).into_iter();
        let hosts = places.filter_map(|place| host(page::view(place.tab)?.state().ok()?.url()));
        hosts.collect::<BTreeSet<_>>().into_iter().collect()
    }

    pub(super) fn agent_profiles(&self, session: u64) -> String {
        let home = &self.profiles.home;
        let agents = home.make_agents_profile();
        let current = self
            .agents
            .with(session, |member| member.profile)
            .flatten()
            .unwrap_or(agents);
        // A private space's browsing is not the agents' business, not even which profile it comes from.
        let front = self.front().filter(|front| front.private_space().is_none());
        let user = front.map(|front| front.core().profile_id());
        let entry = |(id, name): (Id, String)| {
            object! {
                "current" => id == current, "ephemeral" => id == agents, "id" => format_id(id),
                "name" => name, "usedByUser" => Some(id) == user,
            }
        };
        value::text(&Json::Array(
            home.named_profiles().into_iter().map(entry).collect(),
        ))
    }

    /// The profile `query` names, and whether the user is asked first; what to say instead when the agent is in it.
    pub(super) fn agent_profile(
        &self,
        session: u64,
        query: &str,
    ) -> Done<Result<(Id, String, bool), String>> {
        let home = &self.profiles.home;
        let agents = home.make_agents_profile();
        let named = |(id, name): &(Id, String)| {
            format_id(*id) == query || name.to_lowercase() == query.to_lowercase()
        };
        let Some((id, name)) = home.named_profiles().into_iter().find(named) else {
            return Err(ToolError::new(format!(
                "No profile \"{query}\": list_profiles gives their names"
            )));
        };
        let asks = self.agents.with(session, |member| {
            let info = member.session.info();
            let granted = member.granted.contains(&id)
                || permissions::profile_granted(
                    &home.settings,
                    &info.client,
                    &info.identity,
                    &format_id(id),
                );
            drop(info);
            (member.profile.unwrap_or(agents) != id).then_some(id != agents && !granted)
        });
        let asks = asks.ok_or_else(|| ToolError::new("The agent was stopped"))?;
        Ok(match asks {
            Some(asks) => Ok((id, name, asks)),
            None => Err(format!("Already in the profile {name}")),
        })
    }

    /// Moves the agent, its folders and their tabs to another profile, which it was let into.
    pub(super) fn move_agent(self: &Rc<Self>, session: u64, to: Id) -> Done<()> {
        let home = &self.profiles.home;
        let own = home.agents_profile() == Some(to);
        let (target, space) = self.agents_place((!own).then_some(to))?;
        let moved = self.agents.with(session, |member| {
            let info = member.session.info();
            permissions::grant_profile(
                &home.settings,
                &info.client,
                &info.identity,
                &format_id(to),
            );
            drop(info);
            member.granted.push(to);
            let folders = if member.conversation().is_some() {
                Vec::new()
            } else {
                member.folders.clone()
            };
            (member.profile, folders)
        });
        let Some((from, folders)) = moved else {
            return Ok(());
        };
        if let Some((source, _)) = self.agent_space(from) {
            for (_, folder) in folders {
                let gone = source
                    .core
                    .hand_folder(&target.core, folder, space)
                    .map_err(failed)?;
                self.release(&gone).map_err(failed)?;
            }
        }
        self.agents
            .with(session, |member| member.profile = (!own).then_some(to));
        self.mark_agents();
        Ok(())
    }

    /// `profile` goes away: its agents return to their own, and its Agents space goes.
    pub fn return_agents(self: &Rc<Self>, profile: Id) -> crate::Result<()> {
        let Some(space) = self.profiles.home.agents_space(profile) else {
            return Ok(());
        };
        if self.profiles.home.agents_profile() != Some(profile) {
            let members = self.agents.members.borrow();
            let there = members
                .iter()
                .filter(|member| member.profile == Some(profile));
            let there: Vec<_> = there.map(|member| member.session.id).collect();
            drop(members);
            let own = self.profiles.home.make_agents_profile();
            for session in there {
                self.move_agent(session, own)
                    .map_err(|error| error.message)?;
            }
        }
        self.front()
            .map_or(Ok(()), |front| front.delete_space(space))
    }

    /// Starts the agents' profile over once no other agent has tabs there; `last` tells who does instead of false.
    pub(super) fn reset_agents(self: &Rc<Self>, session: u64, last: bool) -> Done<bool> {
        let home = &self.profiles.home;
        if let Some(profile) = self.agents.with(session, |member| member.profile).flatten() {
            return Err(ToolError::new(format!(
                "You are in the user's profile {}, which is never reset: switch_profile to Agents first",
                home.profile_name(profile)
            )));
        }
        let members = self.agents.members.borrow();
        let others = members.iter().filter(|m| {
            m.session.id != session && m.profile.is_none() && m.conversation().is_none()
        });
        let holders: Vec<_> = others
            .filter(|member| self.agent_tabs(member).iter().any(|place| !place.isolated))
            .map(|member| {
                let (own, idle) = (member.folder_name(), member.active.elapsed().as_secs());
                format!("\"{own}\" (last active {idle} s ago)")
            })
            .collect();
        drop(members);
        if !holders.is_empty() {
            return if last {
                Err(ToolError::new(format!(
                    "Another agent is working in the Agents profile: {}. It holds it until it closes its tabs or disconnects: pass wait (seconds) to wait for that",
                    holders.join(", ")
                )))
            } else {
                Ok(false)
            };
        }
        self.agent_place(session)?;
        if !self.wipe_agents() {
            return Err(ToolError::new(
                "The Agents profile holds a space of the user's, so it is not reset",
            ));
        }
        Ok(true)
    }

    /// Forgets all that agents left in their profile, never while the user has a space there, then loads their tabs
    /// again.
    pub(super) fn wipe_agents(&self) -> bool {
        let Some((profile, space)) = self.agent_space(None) else {
            return true;
        };
        if !self.agents_alone_in(profile.core.profile_id()) {
            return false;
        }
        let views = move |app: &Self| {
            let members = app.agents.members.borrow();
            let places = members.iter().flat_map(|member| app.agent_tabs(member));
            let own = places.filter(|place| place.space == space);
            own.filter_map(|place| page::view(place.tab))
                .collect::<Vec<_>>()
        };
        let cleared = profile
            .web
            .handle()
            .clear_data(DataKinds::ALL, None, 0, move |_| {
                super::post(move |app| {
                    for view in views(app) {
                        let _ = view.navigate(Navigate::Reload);
                    }
                });
            });
        cleared.is_ok() && profile.core.forget_visits().is_ok()
    }
}
