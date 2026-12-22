//! The Shortcuts actions and the Focus filter of intents.json, answered by the window the user last worked in. Private
//! spaces are neither offered nor told of.
use super::{App, Rc, Result, WindowApp, parse_id};
use lilo_core::handler::{agents::shown, tabs::format_id};
use stitch_sdk::window::{Intent, IntentValue};

impl App {
    pub(super) fn follow_intents(self: &Rc<Self>, runtime: &WindowApp) {
        let app = Rc::downgrade(self);
        runtime.on_intent(move |intent, reply| {
            if let Some(app) = app.upgrade().filter(|app| !app.closed.get()) {
                match app.intent(&intent) {
                    Ok(value) => reply.answer(Ok(value)),
                    Err(error) => reply.answer(Err(&error.to_string())),
                }
            }
        });
    }

    pub fn intent(self: &Rc<Self>, intent: &Intent) -> Result<IntentValue> {
        let text = |name: &str| {
            let mut given = intent.arguments.iter();
            given.find_map(|(key, value)| match value {
                IntentValue::Text(text) if key == name => Some(&**text),
                _ => None,
            })
        };
        let home = &self.profiles.home;
        let space = || {
            let id = text("space").and_then(parse_id);
            id.filter(|&id| {
                let index = home.index();
                index.space(id).is_some_and(|space| !space.props.private)
            })
        };
        match &*intent.id {
            "space" => {
                let index = home.index();
                let regular = index.spaces().iter().filter(|space| !space.props.private);
                let choices = regular.map(|space| {
                    let title = format!("{} {}", space.props.icon, space.props.name);
                    (format_id(space.id), title)
                });
                let choices = choices.collect();
                drop(index);
                return Ok(IntentValue::Choices(choices));
            }
            "openURLInLilo" => self.open_link(text("url").unwrap_or_default())?,
            "openSpace" => {
                let space = space().ok_or("Lilo no longer has this space.")?;
                self.window_on(space)?;
            }
            "getCurrentTab" => {
                let front = self.front();
                let front = front.filter(|front| front.private_space().is_none());
                let url = front.and_then(|front| {
                    let id = front.active()?;
                    let seen = front
                        .core()
                        .with_tabs(|tabs| shown(tabs, id).filter(|_| !tabs.locked(id)));
                    seen.map(|(url, _)| url).filter(|url| !url.is_empty())
                });
                return Ok(url.map_or(IntentValue::None, IntentValue::Text));
            }
            // Without a space as the Focus ends: the shown one stays.
            "focus" => {
                if let (Some(space), Some(front)) = (space(), self.front())
                    && front.space() != Some(space)
                {
                    front.go_to_space(space)?;
                }
            }
            id => return Err(format!("Lilo has no action {id}.").into()),
        }
        self.settle()?;
        Ok(IntentValue::None)
    }
}
