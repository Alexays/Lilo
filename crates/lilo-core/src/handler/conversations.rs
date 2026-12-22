//! Agent tabs in the sidebar: a conversation is a folder that its tab heads, then the pages its agent opens.
use super::{Core, agents::COLOR};
use crate::conversations::{Row, now};
use lilo_store::tabs::{Field, Folder, Id, Insert, Node, Section, Tab, Tabs};
use std::{
    io,
    path::{Path, PathBuf},
};

pub fn is_agent(tabs: &Tabs, id: Id) -> bool {
    let tab = tabs.node(id).and_then(Node::tab);
    tab.is_some_and(|tab| tab.get(Field::Kind) == Some("agent"))
}

/// The agent tab at the head of a conversation's folder.
pub fn heading(tabs: &Tabs, folder: Id) -> Option<Id> {
    let folder = tabs.node(folder)?.folder()?;
    let first = folder.children.first().copied();
    first.filter(|&id| folder.split.is_none() && is_agent(tabs, id))
}

/// The folder of the conversation `id`.
fn folder_of(tabs: &Tabs, id: Id) -> Option<Id> {
    let folder = tabs.node(id)?.parent?;
    (heading(tabs, folder) == Some(id)).then_some(folder)
}

/// What closes when `id` does: a conversation's pages go first, so that it is the first to reopen.
pub(super) fn closing(tabs: &Tabs, id: Id) -> Vec<Id> {
    let mut ids = Vec::new();
    if let Some(folder) = folder_of(tabs, id) {
        tabs.walk_folder(folder, |page, node, _| {
            if page != id && node.open_tab() {
                ids.push(page);
            }
        });
    }
    ids.push(id);
    ids
}

/// Makes the folder a closed conversation returns to, where its pages follow it.
pub(super) fn make_room(tabs: &mut Tabs, entry: u64) -> io::Result<()> {
    let room = tabs
        .recently_closed()
        .find(|closed| closed.id == entry)
        .and_then(|closed| {
            let [placed] = &*closed.tabs else { return None };
            let gone = placed.parent.filter(|&id| tabs.node(id).is_none())?;
            let agent = placed.tab.get(Field::Kind) == Some("agent");
            let title = placed.tab.get(Field::Title).unwrap_or_default();
            agent.then(|| (placed.space, gone, folder(title)))
        });
    room.map_or(Ok(()), |(space, id, folder)| {
        tabs.create_folder(space, id, folder, Section::Unpinned, None)
    })
}

fn folder(name: &str) -> Folder {
    Folder {
        name: name.into(),
        color: COLOR.into(),
        collapsed: true,
        ..Folder::default()
    }
}

impl Core {
    /// Adds a conversation with `agent` to `space`, shown in `window` if there is one.
    pub fn add_conversation(
        &self,
        space: Id,
        agent: &str,
        project: &Path,
        title: &str,
        window: Option<u64>,
    ) -> io::Result<Id> {
        self.edit_tabs(|tabs, now| {
            let mut tab = Tab::default();
            tab.set(Field::Kind, Some("agent"));
            tab.set(Field::Title, Some(title));
            tab.set(Field::Cwd, project.to_str());
            tab.set(Field::AgentId, Some(agent));
            let holder = tabs.fresh_id();
            tabs.create_folder(space, holder, folder(title), Section::Unpinned, None)?;
            let id = tabs.fresh_id();
            tabs.create_tab(space, id, tab, Section::Unpinned, None, now)?;
            tabs.move_item(id, Some(holder), Section::Unpinned, Insert::Index(0), now)?;
            if let Some(window) = window {
                tabs.activate(window, space, id, now)?;
            }
            Ok(id)
        })
    }

    /// The conversations of the profile, those of private spaces aside, each with what it was and where it works.
    pub fn conversations(&self) -> Vec<(Id, Row, PathBuf)> {
        self.with_tabs(|tabs| {
            let mut found = Vec::new();
            for (space, _) in tabs.spaces().filter(|(_, space)| !space.props.private) {
                tabs.walk(space, |id, node, _| {
                    let Some(tab) = node.tab().filter(|_| node.open_tab()) else {
                        return;
                    };
                    if tab.get(Field::Kind) != Some("agent") {
                        return;
                    }
                    let text = |field| tab.get(field).unwrap_or_default().to_owned();
                    let row = Row {
                        agent: text(Field::AgentId),
                        session: tab.get(Field::AgentSessionId).map(str::to_owned),
                        title: text(Field::Title),
                        ..Row::default()
                    };
                    found.push((id, row, text(Field::Cwd).into()));
                });
            }
            found
        })
    }

    /// Has the tab `id` show and keep what its conversation tells; `asks` when it waits on the user.
    pub fn follow_conversation(&self, id: Id, row: &Row, asks: bool) -> io::Result<()> {
        #[expect(clippy::cast_precision_loss, reason = "a time")]
        let now = now() as f64;
        self.patch_runtime(id, |out| {
            self.runtime().change(id, out, |state| {
                row.state.name().clone_into(&mut state.terminal_state);
                state.has_unread_output = row.unread;
                if !asks {
                    state.awaiting_input_since = 0.;
                } else if state.awaiting_input_since == 0. {
                    state.awaiting_input_since = now;
                }
            });
        });
        let mut fields = vec![
            (Field::AgentId, Some(&*row.agent)),
            (Field::AgentSessionId, row.session.as_deref()),
        ];
        if !row.title.is_empty() {
            fields.push((Field::Title, Some(&row.title)));
        }
        let stale = self.with_tabs(|tabs| {
            let tab = tabs.node(id).and_then(Node::tab);
            tab.is_some_and(|tab| fields.iter().any(|&(field, value)| tab.get(field) != value))
        });
        if stale {
            self.edit_tabs(|tabs, _| tabs.update(id, &fields))?;
        }
        Ok(())
    }

    /// The lines a conversation changed in its project, and the branch it is on.
    pub fn count_conversation(&self, id: Id, lines: (i64, i64), branch: Option<&str>) {
        self.patch_runtime(id, |out| {
            self.runtime().change(id, out, |state| {
                (state.diff_added, state.diff_removed) = lines;
                branch.unwrap_or_default().clone_into(&mut state.git_branch);
            });
        });
    }

    /// The folder takes its conversation's title: the tab strip and extensions' tab groups show it.
    pub fn name_conversation(&self, id: Id, title: &str) -> io::Result<()> {
        let folder = self.with_tabs(|tabs| folder_of(tabs, id));
        folder.map_or(Ok(()), |folder| self.name_folder(folder, title))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{agents::scratch::Scratch, conversations::State, handler::Opening};

    #[test]
    fn a_conversation_closes_with_its_pages_and_comes_back_before_them() {
        let folder = Scratch::new();
        let core = Core::open(&folder.0, |_| {}).unwrap();
        core.open_window(1, Opening::Last).unwrap();
        let space = core.with_tabs(|tabs| tabs.shown_space(1)).unwrap();
        let id = core
            .add_conversation(space, "fake", Path::new("/project"), "New", Some(1))
            .unwrap();
        let folder = core.with_tabs(|tabs| folder_of(tabs, id)).unwrap();
        let page = core.add_agent_tab(space, Some(folder)).unwrap();
        let url = Some("https://example.com/");
        core.edit_tabs(|tabs, _| tabs.update(page, &[(Field::Url, url)]))
            .unwrap();
        let mut row = core.conversations().pop().unwrap().1;
        assert_eq!((&*row.agent, &*row.title), ("fake", "New"));
        (row.state, row.title) = (State::Busy, "Fix the build".into());
        row.session = Some("s1".into());
        core.follow_conversation(id, &row, true).unwrap();
        core.name_conversation(id, &row.title).unwrap();
        core.count_conversation(id, (3, 1), Some("main"));
        let runtime = core.runtime();
        let state = runtime.get(id).unwrap();
        assert_eq!((state.diff_added, &*state.terminal_state), (3, "busy"));
        assert!(state.awaiting_input_since > 0.);
        drop(runtime);
        let named = |tabs: &Tabs| {
            tabs.node(folder)
                .unwrap()
                .folder()
                .unwrap()
                .name
                .to_string()
        };
        assert_eq!(core.with_tabs(named), "Fix the build");

        let (_, closed) = core.close_tabs(1, [id]).unwrap().unwrap();
        assert_eq!(closed, [page, id]);
        assert!(core.with_tabs(|tabs| tabs.node(folder).is_none()));
        core.restore_closed(1, None).unwrap().unwrap();
        assert_eq!(core.with_tabs(|tabs| heading(tabs, folder)), Some(id));
        let (_, back, project) = core.conversations().pop().unwrap();
        assert_eq!(back.session.as_deref(), Some("s1"));
        assert_eq!(project, Path::new("/project"));
        core.restore_closed(1, None).unwrap().unwrap();
        let parent = core.with_tabs(|tabs| tabs.node(page).unwrap().parent);
        assert_eq!(parent, Some(folder));
    }
}
