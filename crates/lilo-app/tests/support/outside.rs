//! The desktop of the test: nothing is copied, opened or asked on this machine, and a question gets the answer it was
//! told to expect.
use lilo_core::outside::{self, Outside};
use std::{
    cell::RefCell,
    collections::VecDeque,
    path::{Path, PathBuf},
    rc::Rc,
};
use stitch_sdk::{
    Result,
    window::{FileDialogOptions, MenuAction, MenuItem, Window},
};

/// Holds the system's place until it is dropped.
pub struct Desk {
    taken: Rc<Taken>,
    system: Rc<dyn Outside>,
}

#[derive(Default)]
struct Taken {
    heard: RefCell<Vec<String>>,
    answers: RefCell<VecDeque<Option<String>>>,
}

impl Desk {
    pub fn take() -> Self {
        let taken = Rc::<Taken>::default();
        let desk: Rc<dyn Outside> = Rc::<Taken>::clone(&taken);
        let system = outside::replace(desk);
        Self { taken, system }
    }

    /// Answers the next question: with the command of a menu, a path, the clipboard's text, or no.
    pub fn answer(&self, answer: Option<&str>) {
        self.taken
            .answers
            .borrow_mut()
            .push_back(answer.map(str::to_owned));
    }

    /// Whether all the questions expected were asked.
    pub fn asked(&self) -> bool {
        self.taken.answers.borrow().is_empty()
    }

    /// What was asked of the desktop since the last time.
    pub fn heard(&self) -> Vec<String> {
        self.taken.heard.take()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        outside::replace(Rc::clone(&self.system));
    }
}

impl Taken {
    fn hear(&self, what: String) {
        self.heard.borrow_mut().push(what);
    }

    fn ask(&self, what: String) -> Option<String> {
        let answer = self.answers.borrow_mut().pop_front();
        let answer = answer.unwrap_or_else(|| panic!("nobody expects {what}"));
        self.hear(what);
        answer
    }
}

impl Outside for Taken {
    fn copy(&self, items: &[(String, Vec<u8>, String)]) -> Result<()> {
        self.hear(format!("copy {}", String::from_utf8_lossy(&items[0].1)));
        Ok(())
    }
    fn paste(&self) -> Result<Vec<(String, Vec<u8>, String)>> {
        let text = self.ask("paste".into()).unwrap_or_default();
        Ok(vec![("text/plain".into(), text.into(), String::new())])
    }
    fn open_file(&self, options: &FileDialogOptions) -> Result<Vec<PathBuf>> {
        let folder = options.can_choose_directories;
        let chosen = self.ask(if folder { "folder" } else { "file" }.into());
        Ok(chosen.into_iter().map(PathBuf::from).collect())
    }
    fn confirm(&self, title: &str, text: &str, _: &str, _: &str) -> Result<bool> {
        Ok(self.ask(format!("confirm {title} {text}")).is_some())
    }
    fn alert(&self, title: &str, _: &str) -> Result<()> {
        self.hear(format!("alert {title}"));
        Ok(())
    }
    fn popup_menu(&self, _: &Window, items: &[MenuItem], _: f64, _: f64) -> Result<Option<String>> {
        let command = |item: &MenuItem| match item {
            MenuItem::Item {
                action: MenuAction::Command(command),
                enabled: true,
                ..
            } => Some(command.clone()),
            _ => None,
        };
        let commands: Vec<_> = items.iter().filter_map(command).collect();
        Ok(self.ask(format!("menu {}", commands.join(" "))))
    }
    fn open_path(&self, path: &Path) -> Result<bool> {
        self.hear(format!("open {}", path.display()));
        Ok(true)
    }
    fn reveal(&self, path: &Path) -> Result<()> {
        self.hear(format!("reveal {}", path.display()));
        Ok(())
    }
}
