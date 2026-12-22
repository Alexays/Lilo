//! What the working tree of a repository changes, in a page of the app's own: over a terminal, or in a tab beside it.
pub mod git;

use git::Against;

use super::{
    App, Host, Id, Rc, Result, Surface, Value,
    addons::{list, object, string},
    chrome, page,
    served::{Served, empty, response},
    terminal::theme::{Look, css, home},
    words,
};
use lilo_store::{
    settings::Settings,
    tabs::{Field, MAX_PANES, Section, Tab},
};
use lilo_terminal::Rgb;
use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};
use stitch_sdk::{AppResponse, window::WindowApp};

/// What the page says.
const WORDS: &[&str] = &[
    "%@ files",
    "%d added, %d removed",
    "%d lines folded. Click to show.",
    "After",
    "Before",
    "Binary file, not shown",
    "Branch",
    "Cannot be shown",
    "Changes",
    "Changes too large to show",
    "Check that git is installed and the folder is a repository.",
    "Close",
    "Compare with Branch Base",
    "Comparison",
    "Conversation",
    "Deleted",
    "Diff Layout",
    "Generated file, %d lines folded. Click to show.",
    "Lilo could not read this repository.",
    "Modified",
    "New File",
    "No changes in this conversation",
    "No changes on this branch",
    "No main or master branch to compare with.",
    "No uncommitted changes",
    "Nothing differs from %@.",
    "Open in Split",
    "Renamed",
    "Show Uncommitted Changes",
    "Split",
    "Switch Worktree",
    "The project is as it was at the conversation's first prompt.",
    "The working tree matches the last commit.",
    "Uncommitted",
    "Unified",
    "against %@ from %@, uncommitted included",
    "renamed from %@",
];

/// The repository one page shows.
pub struct Changes {
    id: Id,
    settings: Arc<Settings>,
    root: Mutex<PathBuf>,
    /// The commit of the last diff, whose files the page can ask for.
    target: Mutex<String>,
    words: String,
    /// The color of its space.
    tint: Option<Rgb>,
    /// Whether it opens over a terminal, with what closes it or keeps it.
    over: bool,
    /// The first checkpoint of the conversation it shows the changes of.
    since: Option<String>,
}

impl std::fmt::Debug for Changes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Changes")
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

/// The value of `key` in a query.
fn parameter(query: &str, key: &str) -> Option<String> {
    let mut pairs = query.split('&').filter_map(|pair| pair.split_once('='));
    let value = pairs.find(|(name, _)| *name == key)?.1;
    // A path starts after the first slash, which this one gives.
    let path = super::terminal::session::decoded(&format!("/{value}"));
    Some(path.to_string_lossy().strip_prefix('/')?.to_owned())
}

impl Changes {
    pub fn new(
        id: Id,
        root: PathBuf,
        settings: &Arc<Settings>,
        tint: Option<Rgb>,
        over: bool,
        since: Option<String>,
    ) -> Arc<Self> {
        Arc::new(Self {
            id,
            settings: Arc::clone(settings),
            root: Mutex::new(root),
            target: Mutex::default(),
            words: words::catalog(WORDS),
            tint,
            over,
            since,
        })
    }

    fn root(&self) -> PathBuf {
        self.root
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The terminal's colors, for both looks of the system, and its font.
    fn style(&self) -> String {
        let mut out = String::new();
        for dark in [true, false] {
            let look = Look::read(&self.settings, &home(), dark, self.tint);
            let colors = &look.colors;
            let family = look.font.replace(['"', '\\', '<', '\n'], "");
            let _ = write!(
                out,
                "{}:root{{color-scheme:{};--bg:{};--fg:{};--selection:{};--red:{};--green:{};--size:{}px;{}}}{}",
                if dark {
                    ""
                } else {
                    "@media(prefers-color-scheme:light){"
                },
                if dark { "dark" } else { "light" },
                css(colors.background),
                css(colors.foreground),
                css(colors.selection),
                css(colors.palette[1]),
                css(colors.palette[2]),
                look.size,
                if family.is_empty() {
                    String::new()
                } else {
                    format!("--family:\"{family}\";")
                },
                if dark { "" } else { "}" },
            );
        }
        out
    }

    /// Answers the page, on a thread of its own: git takes the time it wants.
    pub fn answer(self: &Arc<Self>, route: &str, query: &str, ask: &Value<'_>) -> AppResponse {
        match route {
            "" => {
                let page = include_str!("changes/page.html");
                let page = page.replace("{style}", &self.style());
                let page = page.replace("{peek}", if self.over { "" } else { "hidden" });
                let first = match self.since {
                    Some(_) => "Conversation",
                    None => "Uncommitted",
                };
                let page = page.replace("{first}", first);
                // Nothing in the words can end the element they are in.
                let page = page.replace("{words}", &self.words.replace('<', "\\u003c"));
                response("text/html; charset=utf-8", page)
            }
            "diff" => response("application/json", self.diff(ask).to_string()),
            "image" => {
                let path = parameter(query, "path").unwrap_or_default();
                let old = parameter(query, "old").is_some();
                let target = self
                    .target
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone();
                let kind = match path
                    .rsplit('.')
                    .next()
                    .map(str::to_ascii_lowercase)
                    .as_deref()
                {
                    Some("jpg" | "jpeg") => "image/jpeg",
                    Some("gif") => "image/gif",
                    Some("webp") => "image/webp",
                    Some("avif") => "image/avif",
                    Some("svg") => "image/svg+xml",
                    Some("ico") => "image/x-icon",
                    _ => "image/png",
                };
                let bytes = git::version(&self.root(), &path, old.then_some(&*target));
                bytes.map_or_else(|| empty(404), |bytes| response(kind, bytes))
            }
            "do" => {
                let action = ask.get("action").and_then(Value::as_str).map(str::to_owned);
                let id = self.id;
                WindowApp::post(move || super::terminal::changes_action(id, action.as_deref()));
                empty(204)
            }
            _ => empty(404),
        }
    }

    /// The diff the page asks for: `{"against":"Branch","root":"another worktree"}`.
    fn diff(&self, ask: &Value<'_>) -> Value<'static> {
        if let Some(asked) = ask.get("root").and_then(Value::as_str)
            && git::worktrees(&self.root())
                .iter()
                .any(|known| known == asked)
        {
            *self.root.lock().unwrap_or_else(PoisonError::into_inner) = asked.into();
        }
        let root = self.root();
        let mut fields = vec![
            ("style", string(&self.style())),
            ("root", string(&root.to_string_lossy())),
            (
                "name",
                string(&root.file_name().unwrap_or_default().to_string_lossy()),
            ),
            ("branch", string(&git::branch(&root).unwrap_or_default())),
            ("worktrees", list(&git::worktrees(&root))),
        ];
        let against = match (ask.get("against").and_then(Value::as_str), &self.since) {
            (Some("Branch"), _) => Against::Branch,
            (Some("Conversation"), Some(tree)) => Against::Tree(tree),
            _ => Against::Head,
        };
        if let Some(diff) = git::diff(&root, against) {
            self.target
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone_from(&diff.target);
            let files = diff.untracked.into_iter().map(|(path, text)| {
                let text = text
                    .map(|text| Value::String(String::from_utf8_lossy(&text).into_owned().into()));
                Value::Array(vec![
                    Value::String(path.into()),
                    text.unwrap_or(Value::Null),
                ])
            });
            fields.extend([
                (
                    "patch",
                    Value::String(String::from_utf8_lossy(&diff.patch).into_owned().into()),
                ),
                ("target", string(&diff.target)),
                ("base", string(&diff.base)),
                ("untracked", Value::Array(files.collect())),
                ("large", Value::Bool(diff.too_large)),
            ]);
        }
        object(fields)
    }
}

impl App {
    /// The window with the changes `id` over a terminal.
    pub fn peeking(&self, id: Id) -> Option<Rc<Host>> {
        let mut windows = self.windows().into_iter();
        windows.find(|window| window.shown_changes().is_some_and(|(_, shown)| shown == id))
    }
}

impl Host {
    /// The changes over the page and the terminal they are of, unless something took their place.
    fn shown_changes(&self) -> Option<(Id, Id)> {
        let (terminal, id, view) = self.changes.get()?;
        (self.peek.view() == Some(view)).then_some((terminal, id))
    }

    /// Shows the changes of a terminal's or a conversation's repository over it, or closes them. Those of a conversation
    /// start at the checkpoint `since`.
    pub(super) fn show_changes(&self, tab: Option<Id>, since: Option<String>) -> Result<()> {
        let Some(tab) = tab.or_else(|| self.active()) else {
            return Ok(());
        };
        if self
            .shown_changes()
            .is_some_and(|(terminal, _)| terminal == tab)
        {
            return self.dismiss(&self.peek, Self::PEEK_CLOSED, Some(self.page()));
        }
        let folder = self.core().with_tabs(|tabs| {
            let folder = tabs.node(tab)?.tab()?.get(Field::Cwd)?;
            Some(git::root(Path::new(folder))?.to_owned())
        });
        let Some(root) = folder else { return Ok(()) };
        if self.active() != Some(tab) {
            self.go_to_tab(tab)?;
        }
        if let Some((_, old, _)) = self.changes.take() {
            self.app.profiles.pages.forget(old);
        }
        let id = self.core().with_tabs(lilo_store::tabs::Tabs::fresh_id);
        let served = Served::Changes(Changes::new(
            id,
            root,
            &self.app.profiles.home.settings,
            self.app.tint(tab),
            true,
            since,
        ));
        let state = self.view_context(None)?.1;
        let view = self.app.profiles.own_page(id, served, state)?;
        self.changes.set(Some((tab, id, view.handle())));
        if self.peek.show(self, view)? {
            chrome::send(self.id, br#"{"event":"peekChanged","visible":true}"#);
        }
        self.focus(&self.peek)?;
        Ok(())
    }

    /// Keeps the changes shown over a terminal in a tab beside it; false when the peek is a web page's.
    pub(super) fn keep_changes(&self) -> Result<bool> {
        let Some((terminal, id)) = self.shown_changes() else {
            return Ok(false);
        };
        self.changes.set(None);
        let title = words::say("Changes");
        let window = self.id;
        self.core().edit_tabs(|tabs, now| {
            let Some(space) = tabs.shown_space(window) else {
                return Ok(());
            };
            let mut tab = Tab::default();
            tab.set(Field::Kind, Some("changes"));
            tab.set(Field::Title, Some(&title));
            let folder = tabs
                .node(terminal)
                .and_then(|node| node.tab()?.get(Field::Cwd));
            let folder = folder.and_then(|folder| git::root(Path::new(folder))?.to_str());
            tab.set(Field::Cwd, folder);
            tabs.create_tab(space, id, tab, Section::Unpinned, None, now)?;
            if tabs
                .split_of(terminal)
                .is_none_or(|(_, _, ids)| ids.len() < MAX_PANES)
            {
                tabs.split(id, terminal, false, false, tabs.fresh_id(), now)?;
            }
            tabs.activate(window, space, id, now)
        })?;
        self.adopt_peek(id)?;
        Ok(true)
    }

    /// Has the changes on screen read the repository and the look again.
    pub(super) fn refresh_changes(&self) {
        let tab = self.active_kind("changes").and_then(page::any);
        let over = self.shown_changes().and_then(|_| self.peek.view());
        for page in tab.into_iter().chain(over) {
            let _ = page.evaluate("dispatchEvent(new Event('focus'))", |_| {});
        }
    }

    pub(super) fn close_changes(&self, id: Id) -> Result<()> {
        if self.shown_changes().is_some_and(|(_, shown)| shown == id) {
            self.dismiss(&self.peek, Self::PEEK_CLOSED, Some(self.page()))
        } else {
            self.close_tabs(Some(id))
        }
    }
}

impl Surface {
    /// Shows a page made for it. True when nothing was shown before.
    pub(super) fn show(&self, host: &Host, page: page::Hosted) -> Result<bool> {
        let old = self.replace(host, Some(page.handle()))?;
        self.own(page);
        Ok(old.is_none())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_gets_its_diff_its_words_and_its_images() {
        let root = git::tests::repository("page");
        let dir = root.join("settings");
        std::fs::create_dir(&dir).unwrap();
        let settings = Arc::new(Settings::open(&dir, "settings").unwrap().0);
        words::speak(Some("en"));
        let changes = Changes::new(1, root.clone(), &settings, None, false, None);
        let page = String::from_utf8(changes.answer("", "", &Value::Null).body).unwrap();
        assert!(page.contains(r#""Before":"Before""#) && page.contains(r#""one":"%@ file""#));
        assert!(page.contains("--green:#"));
        let reply = changes.answer("diff", "", &Value::Null).body;
        let reply = stitch_sdk::json::parse(&reply).unwrap();
        let text = |key| reply.get(key).and_then(Value::as_str).unwrap();
        assert_eq!(text("branch"), "main");
        assert!(text("patch").contains("+four"));
        let files = reply.get("untracked").and_then(Value::as_array).unwrap();
        let named = |name: &str| {
            files
                .iter()
                .any(|file| file.as_array().unwrap()[0].as_str() == Some(name))
        };
        assert!(named("new.txt"));
        // Any file of the repository, as it is or was, and none outside.
        assert_eq!(
            changes
                .answer("image", "path=src%2Fone.txt&old=1", &Value::Null)
                .body,
            b"one\ntwo\nthree\n"
        );
        assert_eq!(
            changes.answer("image", "path=two.txt", &Value::Null).body,
            b"kept\n"
        );
        assert_eq!(
            changes
                .answer("image", "path=..%2F..%2Fetc%2Fhosts", &Value::Null)
                .status,
            404
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
