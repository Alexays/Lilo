//! `chrome.notifications`, shown as Lilo's own. Each is kept until the user answers it or its extension stops.
use super::{Answer, App, Caller, Value, Who, extensions, manifest, string};
use lilo_core::outside::outside;
use lilo_store::import::unbase64;
use std::cell::{Cell, RefCell};
use stitch_sdk::window::{Notification, NotificationAnswer, NotificationButton};

/// Starts the system's ids of the notifications of extensions.
pub const NOTIFICATION: &str = "extension.";
/// Chrome shows no more buttons.
const BUTTONS: usize = 2;
/// What a notification needs, and what its later changes may leave out.
const NEEDED: [&str; 4] = ["type", "iconUrl", "title", "message"];

struct Shown {
    who: Who,
    /// The extension's own id of it.
    id: String,
    /// What the system knows it by, after `NOTIFICATION`.
    number: u64,
    options: Value<'static>,
}

#[derive(Default)]
pub struct State {
    shown: RefCell<Vec<Shown>>,
    last: Cell<u64>,
}

fn text<'a>(options: &'a Value<'_>, key: &str) -> &'a str {
    options.get(key).and_then(Value::as_str).unwrap_or_default()
}

impl Caller<'_> {
    pub(super) fn notices(&self, method: &str, args: &[Value<'_>]) -> Answer {
        let held = &self.app.addons.held.notices;
        let who = self.who();
        let id = args.first().and_then(Value::as_str).unwrap_or_default();
        let options = args.iter().rfind(|arg| arg.as_object().is_some());
        let options = options.unwrap_or(&Value::Null);
        let mut shown = held.shown.borrow_mut();
        let known = shown.iter().position(|n| n.who == who && n.id == id);
        match method {
            "notifications.create" => {
                if NEEDED.iter().any(|key| options.get(key).is_none()) {
                    let missing = "Some of the required properties are missing: type, iconUrl, title and message.";
                    return Err(missing.into());
                }
                held.last.set(held.last.get() + 1);
                let number = known.map_or_else(|| held.last.get(), |at| shown.remove(at).number);
                let notice = Shown {
                    id: if id.is_empty() {
                        format!("lilo-{number}")
                    } else {
                        id.to_owned()
                    },
                    who,
                    number,
                    options: options.clone().into_owned(),
                };
                self.post(&notice)?;
                let answer = string(&notice.id).to_string();
                shown.push(notice);
                Ok(Some(answer))
            }
            "notifications.update" => {
                let Some(at) = known else {
                    return Ok(Some("false".into()));
                };
                let notice = &mut shown[at];
                for (key, value) in options.as_object().unwrap_or_default() {
                    let value = value.clone().into_owned();
                    super::super::put(&mut notice.options, key, Some(value));
                }
                self.post(notice)?;
                Ok(Some("true".into()))
            }
            "notifications.clear" => {
                let gone = known.map(|at| shown.remove(at));
                drop(shown);
                if let Some(gone) = &gone {
                    let _ = outside().withdraw(&format!("{NOTIFICATION}{}", gone.number));
                    gone.tell("onClosed", Value::Bool(false));
                }
                Ok(Some(gone.is_some().to_string()))
            }
            "notifications.getAll" => {
                let own = shown.iter().filter(|notice| notice.who == who);
                let own = own.map(|notice| (notice.id.clone().into(), Value::Bool(true)));
                Ok(Some(Value::Object(own.collect()).to_string()))
            }
            // The system drops those the user refuses, and says so to no app that asks before it posts.
            "notifications.getPermissionLevel" => Ok(Some(string("granted").to_string())),
            _ => Err(format!("{method} is not available")),
        }
    }

    fn post(&self, notice: &Shown) -> Result<(), String> {
        let options = &notice.options;
        let titles = options.get("buttons").and_then(Value::as_array);
        let titles = titles.unwrap_or_default().iter().take(BUTTONS);
        let ids: Vec<String> = (0..BUTTONS).map(|at| at.to_string()).collect();
        let buttons: Vec<_> = titles
            .zip(&ids)
            .map(|(button, id)| NotificationButton {
                id,
                title: text(button, "title"),
                reply: None,
            })
            .collect();
        let context = text(options, "contextMessage");
        let mut body = text(options, "message").to_owned();
        if !context.is_empty() {
            body = format!("{body}\n{context}");
        }
        outside()
            .notify(&Notification {
                id: &format!("{NOTIFICATION}{}", notice.number),
                title: text(options, "title"),
                body: &body,
                sound: options.get("silent") != Some(&Value::Bool(true)),
                buttons: &buttons,
                image: &self.image(text(options, "iconUrl")).unwrap_or_default(),
            })
            .map_err(super::failed)
    }

    /// The bytes of an address of the extension's own: a file of its folder, or the address itself.
    fn image(&self, url: &str) -> Option<Vec<u8>> {
        if let Some(data) = url.strip_prefix("data:") {
            let (kind, data) = data.split_once(',')?;
            return kind.ends_with(";base64").then(|| unbase64(data)).flatten();
        }
        let own = format!("chrome-extension://{}/", self.origin);
        let file = url.strip_prefix(&own).unwrap_or(url);
        let file = file.split(['?', '#']).next()?;
        let catalog = self.profile.addons.borrow();
        manifest::read(catalog.get(&self.id)?.path(), file)
    }
}

impl Shown {
    fn tell(&self, event: &str, with: Value<'static>) {
        let mut args = vec![string(&self.id)];
        args.extend(Some(with).filter(|with| *with != Value::Null));
        let args = Value::Array(args).to_string();
        extensions::send_event(
            self.who.0,
            &self.who.1,
            &format!("notifications.{event}"),
            &args,
        );
    }
}

impl App {
    /// The user answered the notification the system knows by `id`, which is off its list then.
    pub fn answer_notice(&self, id: &str, answer: NotificationAnswer<'_>) {
        let number = id.strip_prefix(NOTIFICATION).and_then(|id| id.parse().ok());
        let mut shown = self.addons.held.notices.shown.borrow_mut();
        let at = shown
            .iter()
            .position(|notice| Some(notice.number) == number);
        let Some(notice) = at.map(|at| shown.remove(at)) else {
            return;
        };
        drop(shown);
        match answer {
            NotificationAnswer::Clicked => notice.tell("onClicked", Value::Null),
            NotificationAnswer::Button(at, _) => {
                notice.tell(
                    "onButtonClicked",
                    Value::Int(at.parse().unwrap_or_default()),
                );
            }
            NotificationAnswer::Dismissed => notice.tell("onClosed", Value::Bool(true)),
        }
    }

    pub(super) fn release_notices(&self, runs: impl Fn(&Who) -> bool) {
        let mut shown = self.addons.held.notices.shown.borrow_mut();
        for gone in shown.extract_if(.., |notice| !runs(&notice.who)) {
            let _ = outside().withdraw(&format!("{NOTIFICATION}{}", gone.number));
        }
    }
}
