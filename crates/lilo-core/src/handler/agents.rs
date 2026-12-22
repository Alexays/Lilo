//! Where agents work: a space of their own in each profile they are let into, with one folder for each task.
use super::{
    Core, PoisonError,
    app::{AppCore, new_props},
    tabs::{format_id, parse_id},
};
use crate::{chrome, object};
use lilo_store::tabs::{Field, Folder, Id, Insert, Section, Tab, Tabs};
use std::io;

const SPACES: &str = "agentsSpaceId";
const PROFILE: &str = "agentsProfileId";
pub(super) const COLOR: &str = "#6a56ee";

impl AppCore {
    /// Where every Lilo keeps this folder's data.
    pub fn folder(&self) -> &std::path::Path {
        &self.dir
    }

    /// The agents' own profile, once one worked here.
    pub fn agents_profile(&self) -> Option<Id> {
        let known = self.settings.get(PROFILE, |id| id.and_then(parse_id));
        known.filter(|&id| self.has_profile(id))
    }

    /// The agents' own profile, made for the first of them.
    pub fn make_agents_profile(&self) -> Id {
        self.agents_profile().unwrap_or_else(|| {
            let (id, created) = self.create_profile("Agents", None);
            self.settings.set(PROFILE, Some(&format_id(id)));
            chrome::broadcast(&created);
            id
        })
    }

    pub fn agents_spaces(&self) -> Vec<Id> {
        self.settings.get(SPACES, |ids| {
            let ids = ids.unwrap_or_default().split(',');
            ids.filter_map(parse_id).collect()
        })
    }

    pub fn agents_space(&self, profile: Id) -> Option<Id> {
        let mut spaces = self.agents_spaces().into_iter();
        spaces.find(|&space| self.space_profile(space) == Some(profile))
    }

    /// Each profile with its name, in the order the interface lists them.
    pub fn named_profiles(&self) -> Vec<(Id, String)> {
        let named = |id: Id| (id, self.profile_name(id));
        self.profiles().into_iter().map(named).collect()
    }
}

fn open_tabs(tabs: &Tabs, space: Id, folder: Option<Id>) -> Vec<Id> {
    let within = tabs
        .children(space, folder, Section::Unpinned)
        .iter()
        .copied();
    let open = |id: &Id| {
        tabs.node(*id)
            .is_some_and(|node| node.space == space && node.open_tab())
    };
    within.filter(open).collect()
}

impl Core {
    /// Adds a space no window shows yet; `private` is one whose session is open.
    fn found_space(&self, private: Option<Id>, name: &str, icon: &str) -> io::Result<Id> {
        let props = object! {
            "name" => name, "icon" => icon, "color" => COLOR, "isPrivate" => private.is_some(),
        };
        let mut created = Vec::new();
        let id = self.edit_tabs(|tabs, now| {
            self.sync_spaces(tabs);
            let id = private.unwrap_or_else(|| tabs.fresh_id());
            created = self.add_space(tabs, id, new_props(&props, now));
            Ok(id)
        })?;
        chrome::broadcast(&created);
        Ok(id)
    }

    /// The Agents space of this profile, made for the first agent that works here.
    pub fn make_agents_space(&self, name: &str) -> io::Result<Id> {
        if let Some(space) = self.home.agents_space(self.profile) {
            return Ok(space);
        }
        let space = self.found_space(None, name, "🤖")?;
        let mut spaces = self.home.agents_spaces();
        spaces.retain(|&known| self.home.space_profile(known).is_some());
        spaces.push(space);
        let ids: Vec<_> = spaces.into_iter().map(format_id).collect();
        self.settings.set(SPACES, Some(&ids.join(",")));
        Ok(space)
    }

    /// A private space for an agent's isolated tabs.
    pub fn isolate(&self, space: Id, name: &str) -> io::Result<Id> {
        self.found_space(Some(space), name, "🕶️")
    }

    /// Takes the folders of past agents out of an Agents space, and the blank tabs no window shows. What the user made
    /// or locked stays. Returns the pages to release.
    pub fn clean_agents_space(&self, space: Id) -> io::Result<Vec<Id>> {
        let mut gone = Vec::new();
        self.edit_tabs(|tabs, now| {
            let shown = tabs.shown().any(|(_, shown)| shown == space);
            for id in tabs.children(space, None, Section::Unpinned).to_vec() {
                let Some(node) = tabs.node(id) else { continue };
                let blank = |tab: &Tab| {
                    tab.get(Field::Kind).is_none_or(|kind| kind == "web")
                        && tab.get(Field::Url).is_none_or(str::is_empty)
                };
                if node
                    .folder()
                    .is_some_and(|f| f.agent_owned && f.lock.is_none())
                {
                    gone.extend(open_tabs(tabs, space, Some(id)));
                    tabs.delete_folder(id, true, now)?;
                } else if !shown && node.tab().is_some_and(blank) {
                    gone.push(id);
                    tabs.close(id, false, &[], now)?;
                }
            }
            Ok(())
        })?;
        self.forget_all(space, &gone)?;
        Ok(gone)
    }

    fn forget_all(&self, space: Id, tabs: &[Id]) -> io::Result<()> {
        tabs.iter()
            .try_for_each(|&tab| self.forget_history(space, tab))
    }

    /// Adds an agent's folder; its folders outlive no run.
    pub fn add_agent_folder(&self, space: Id, name: &str) -> io::Result<Id> {
        self.edit_tabs(|tabs, _| {
            let id = tabs.fresh_id();
            let folder = Folder {
                name: name.into(),
                color: COLOR.into(),
                agent_owned: true,
                ..Folder::default()
            };
            tabs.create_folder(space, id, folder, Section::Unpinned, None)?;
            Ok(id)
        })
    }

    pub fn name_folder(&self, id: Id, name: &str) -> io::Result<()> {
        self.edit_tabs(|tabs, _| tabs.edit_folder(id, |folder| folder.name = name.into()))
    }

    /// The folder's name while it is in `space`.
    pub fn folder_in(&self, id: Id, space: Id) -> Option<String> {
        self.with_tabs(|tabs| {
            let node = tabs.node(id).filter(|node| node.space == space)?;
            Some(node.folder()?.name.to_string())
        })
    }

    /// The open tabs of a folder, or of the space's top level, in the sidebar's order.
    pub fn open_tabs_in(&self, space: Id, folder: Option<Id>) -> Vec<Id> {
        self.with_tabs(|tabs| open_tabs(tabs, space, folder))
    }

    /// Adds a tab behind the others of `folder`, which unfolds for its first page.
    pub fn add_agent_tab(&self, space: Id, folder: Option<Id>) -> io::Result<Id> {
        self.edit_tabs(|tabs, now| {
            let id = tabs.fresh_id();
            tabs.create_tab(space, id, Tab::default(), Section::Unpinned, None, now)?;
            if let Some(folder) = folder {
                let agent = |id: &Id| {
                    let tab = tabs.node(*id).and_then(lilo_store::tabs::Node::tab);
                    tab.and_then(|tab| tab.get(Field::Kind)) == Some("agent")
                };
                if open_tabs(tabs, space, Some(folder)).iter().all(agent) {
                    tabs.edit_folder(folder, |folder| folder.collapsed = false)?;
                }
                tabs.move_item(
                    id,
                    Some(folder),
                    Section::Unpinned,
                    Insert::Index(usize::MAX),
                    now,
                )?;
            }
            Ok(id)
        })
    }

    /// Closes tabs whichever window shows them, out of the recently closed. Returns the pages to release.
    pub fn end_agent_tabs(&self, space: Id, ids: &[Id]) -> io::Result<()> {
        self.edit_tabs(|tabs, now| {
            for &id in ids {
                if tabs
                    .node(id)
                    .is_some_and(|node| node.space == space && node.open_tab())
                {
                    tabs.close(id, false, &[], now)?;
                }
            }
            Ok(())
        })?;
        self.forget_all(space, ids)
    }

    /// Ends an agent's folder and returns the pages to release. While a window shows the space only an empty one goes:
    /// its tabs stay under the user's eyes until the next run cleans the space.
    pub fn end_agent_folder(&self, space: Id, folder: Id) -> io::Result<Vec<Id>> {
        let gone = self.edit_tabs(|tabs, now| {
            let within = open_tabs(tabs, space, Some(folder));
            let shown = tabs.shown().any(|(_, shown)| shown == space);
            let here = tabs.node(folder).is_some_and(|node| node.space == space);
            if !here || shown && !within.is_empty() {
                return Ok(Vec::new());
            }
            tabs.delete_folder(folder, true, now)?;
            Ok(within)
        })?;
        self.forget_all(space, &gone)?;
        Ok(gone)
    }

    /// Moves an agent's folder to the space `to` of `target`, another profile, and returns the pages to release: its
    /// tabs load again there, with that profile's sign-ins.
    pub fn hand_folder(&self, target: &Self, folder: Id, to: Id) -> io::Result<Vec<Id>> {
        let found = self.with_tabs(|tabs| {
            let node = tabs.node(folder)?;
            let within = open_tabs(tabs, node.space, Some(folder));
            Some((node.space, node.section, tabs.subtree(folder)?, within))
        });
        let Some((from, section, node, tabs)) = found else {
            return Ok(Vec::new());
        };
        target.edit_tabs(|other, now| {
            target.sync_spaces(other);
            other.adopt(to, node, section, true, true, now)
        })?;
        target.with_tabs(Tabs::sync)?;
        self.edit_tabs(|own, now| {
            own.remove_node(folder, now);
            Ok(())
        })?;
        self.forget_all(from, &tabs)?;
        Ok(tabs)
    }

    /// Marks a tab an agent drives, in the sidebar and for the sleep of hidden tabs.
    pub fn set_agent_controlled(&self, tab: Id, controlled: bool) {
        self.patch_runtime(tab, |out| {
            let mut runtime = self.runtime.lock().unwrap_or_else(PoisonError::into_inner);
            runtime.change(tab, out, |state| state.is_agent_controlled = controlled);
        });
    }

    /// Forgets every page visited in this profile.
    pub fn forget_visits(&self) -> io::Result<()> {
        let mut history = self.history.lock().unwrap_or_else(PoisonError::into_inner);
        history.clear_all()
    }
}

/// The address and title the sidebar has for a tab.
pub fn shown(tabs: &Tabs, id: Id) -> Option<(String, String)> {
    let tab = tabs.node(id)?.tab()?;
    let field = |field| tab.get(field).unwrap_or_default().to_owned();
    Some((field(Field::Url), field(Field::Title)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{agents::scratch::Scratch, handler::Opening};
    use std::sync::Arc;

    #[test]
    fn agents_get_a_space_of_their_own_that_keeps_nothing_of_past_ones() {
        let folder = Scratch::new();
        let home = Arc::new(AppCore::open(&folder.0).unwrap());
        let user = home.first_profile();
        let core = Core::open_profile(&home, user, |_| {}).unwrap();
        core.open_window(1, Opening::Last).unwrap();
        let profile = home.make_agents_profile();
        assert_eq!(home.make_agents_profile(), profile);
        let own = Core::open_profile(&home, profile, |_| {}).unwrap();
        let space = own.make_agents_space("Agents").unwrap();
        assert_eq!(own.make_agents_space("Agents").unwrap(), space);
        assert_eq!(home.agents_space(profile), Some(space));
        // The user's last space is not deleted for the agents' to be all there is.
        assert_eq!(home.other_space(space), Some(1));
        assert_eq!(home.other_space(1), None);

        let task = own.add_agent_folder(space, "Signup").unwrap();
        let first = own.add_agent_tab(space, Some(task)).unwrap();
        let second = own.add_agent_tab(space, Some(task)).unwrap();
        assert_eq!(own.open_tabs_in(space, Some(task)), [first, second]);
        own.set_agent_controlled(first, true);
        assert!(
            own.runtime
                .lock()
                .unwrap()
                .get(first)
                .unwrap()
                .is_agent_controlled
        );

        let theirs = core.make_agents_space("Agents").unwrap();
        assert_eq!(
            own.hand_folder(&core, task, theirs).unwrap(),
            [first, second]
        );
        assert_eq!(own.folder_in(task, space), None);
        assert_eq!(core.folder_in(task, theirs).as_deref(), Some("Signup"));
        assert_eq!(core.open_tabs_in(theirs, Some(task)).len(), 2);
        assert_eq!(core.clean_agents_space(theirs).unwrap().len(), 2);
        assert_eq!(core.folder_in(task, theirs), None);
        assert_eq!(home.agents_spaces(), [space, theirs]);
        drop((core, own));
        lilo_store::drain();
    }

    #[test]
    fn an_agents_folder_stays_while_a_window_shows_its_tabs() {
        let folder = Scratch::new();
        let home = Arc::new(AppCore::open(&folder.0).unwrap());
        let core = Core::open_profile(&home, home.first_profile(), |_| {}).unwrap();
        let space = core.make_agents_space("Agents").unwrap();
        let task = core.add_agent_folder(space, "Report").unwrap();
        let tab = core.add_agent_tab(space, Some(task)).unwrap();
        core.open_window(1, Opening::Space(space)).unwrap();
        assert!(core.end_agent_folder(space, task).unwrap().is_empty());
        core.close_window(1, false).unwrap();
        assert_eq!(core.end_agent_folder(space, task).unwrap(), [tab]);
        assert!(core.open_tabs_in(space, None).is_empty());
        drop(core);
        lilo_store::drain();
    }
}
