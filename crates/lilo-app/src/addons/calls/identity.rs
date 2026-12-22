//! `chrome.identity`: the sign-in page of an extension's own service, in a small window or out of sight, until it
//! comes to the address it ends on, which is the extension's to read and never loads.
use super::{
    Answer, App, Caller, NULL, Profile, Value, Who, answer_reply, failed, manifest, object, string,
};
use crate::{
    page::{self, web_url},
    pages::escaped,
    terminal::session::percent_decoded,
};
use lilo_core::outside::outside;
use lilo_store::import::host;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};
use stitch_sdk::{PageState, ViewConfig, ViewState, ViewVisibility, window::WindowApp};

const GOOGLE: &str = "https://accounts.google.com/o/oauth2/v2/auth";
pub const CANCELED: &str = "The user did not approve access.";
const NEEDS_USER: &str = "User interaction required.";
const UNREACHED: &str = "Authorization page could not be loaded.";
/// How long a page out of sight has, unless its extension says, and at most.
const HIDDEN: Duration = Duration::from_secs(30);
const LONGEST: Duration = Duration::from_hours(1);
/// A token this close to its end is no longer given.
const MARGIN: Duration = Duration::from_mins(1);

/// What a flow's extension waits for.
enum Wanted {
    Address,
    Token(Vec<String>),
}

struct Flow {
    id: u64,
    who: Who,
    reply: u64,
    wanted: Wanted,
    /// Its page, when it is out of sight; else a window has it.
    page: Option<page::Hosted>,
}

struct Token {
    who: Who,
    scopes: Vec<String>,
    text: String,
    until: Instant,
}

#[derive(Default)]
pub struct State {
    flows: RefCell<Vec<Flow>>,
    last: Cell<u64>,
    /// Google's, good for an hour and gone when Lilo quits.
    tokens: RefCell<Vec<Token>>,
}

/// What a page out of sight may do.
struct Unseen {
    time: Duration,
    /// Whether a page that loads is one that waits for the user.
    ends_on_load: bool,
}

/// Whether a flow of the extension `origin` that starts on `start` ends on `url`: the extension's own address, or
/// another of this machine's.
fn ends(origin: &str, start: &str, url: &str) -> bool {
    let at = host(url).unwrap_or_default();
    at.strip_suffix(".chromiumapp.org") == Some(origin)
        || matches!(&*at, "localhost" | "127.0.0.1" | "[::1]") && host(start) != Some(at)
}

/// The fields of a form, as an address has them after its `#`.
fn field(form: &str, name: &str) -> Option<String> {
    let mut fields = form.split('&').filter_map(|field| field.split_once('='));
    let value = fields.find(|(key, _)| *key == name)?.1.replace('+', " ");
    Some(String::from_utf8_lossy(&percent_decoded(&value)).into_owned())
}

fn token(text: &str, scopes: &[String]) -> String {
    let scopes = scopes.iter().map(|scope| string(scope)).collect();
    object(vec![
        ("token", string(text)),
        ("grantedScopes", Value::Array(scopes)),
    ])
    .to_string()
}

/// Follows the page of flow `id`: ends it on the address `origin` waits for, or where it can go no further.
pub fn watch(
    (id, origin): (u64, String),
    start: &str,
    ends_on_load: bool,
) -> impl FnMut(&PageState) + Send + use<> {
    let start = start.to_owned();
    let (mut loads, mut over) = (false, false);
    move |page| {
        loads |= page.loading();
        // Its extension's address leads nowhere: the page fails to go there.
        let at = [page.url(), page.failed_url()];
        let end = if let Some(url) = at.iter().find(|url| ends(&origin, &start, url)) {
            Ok((*url).to_owned())
        } else if loads && !page.loading() && page.error_domain() != 0 {
            Err(UNREACHED)
        } else if loads && !page.loading() && ends_on_load {
            Err(NEEDS_USER)
        } else {
            return;
        };
        if !std::mem::replace(&mut over, true) {
            // The page cannot go inside its own event.
            WindowApp::post(move || {
                if let Some(app) = super::app() {
                    app.end_flow(id, end);
                }
            });
        }
    }
}

impl Caller<'_> {
    pub(super) fn identity(&self, method: &str, args: &[Value<'_>], reply: u64) -> Answer {
        let details = args.first().unwrap_or(&Value::Null);
        let held = &self.app.addons.held.identity;
        let who = self.who();
        let interactive = details.get("interactive") == Some(&Value::Bool(true));
        match method {
            "identity.launchWebAuthFlow" => {
                let url = details.get("url").and_then(Value::as_str);
                let url = url.filter(|url| web_url(url)).ok_or("Invalid URL.")?;
                let time = details
                    .get("timeoutMsForNonInteractive")
                    .and_then(Value::as_f64);
                let time = time.map(|ms| Duration::try_from_secs_f64(ms / 1000.));
                let on_load = details.get("abortOnLoadForNonInteractive");
                let unseen = (!interactive).then(|| Unseen {
                    time: time.map_or(HIDDEN, |time| time.unwrap_or_default().min(LONGEST)),
                    ends_on_load: on_load != Some(&Value::Bool(false)),
                });
                self.sign_in(url, Wanted::Address, unseen, reply)
            }
            "identity.getAuthToken" => {
                let catalog = self.profile.addons.borrow();
                let addon = catalog
                    .get(&self.id)
                    .and_then(|addon| addon.manifest.as_ref());
                let (client, own) = addon.map(|addon| addon.oauth.clone()).unwrap_or_default();
                drop(catalog);
                let asked = manifest::strings(details.get("scopes"));
                let scopes = if asked.is_empty() { own } else { asked };
                if client.is_empty() {
                    return Err("Invalid OAuth2 Client ID.".into());
                }
                if scopes.is_empty() {
                    return Err("Invalid OAuth2 scopes.".into());
                }
                let known = held.tokens.borrow();
                let known = known.iter().find(|token| {
                    token.who == who && token.scopes == scopes && token.until > Instant::now()
                });
                if let Some(known) = known {
                    return Ok(Some(token(&known.text, &scopes)));
                }
                // Lilo has no account of its own: the user signs in on the page.
                if !interactive {
                    return Err("The user is not signed in.".into());
                }
                let url = format!(
                    "{GOOGLE}?client_id={}&response_type=token&redirect_uri={}&scope={}",
                    escaped(&client, b'-'),
                    escaped(&format!("https://{}.chromiumapp.org/", self.origin), b'-'),
                    escaped(&scopes.join(" "), b'-'),
                );
                let url = outside().address(&url);
                self.sign_in(&url, Wanted::Token(scopes), None, reply)
            }
            "identity.removeCachedAuthToken" => {
                let text = details.get("token").and_then(Value::as_str);
                let mut tokens = held.tokens.borrow_mut();
                tokens.retain(|token| token.who != who || Some(&*token.text) != text);
                Ok(Some(NULL.into()))
            }
            "identity.clearAllCachedAuthTokens" => {
                held.tokens.borrow_mut().retain(|token| token.who != who);
                Ok(Some(NULL.into()))
            }
            "identity.getProfileUserInfo" => Ok(Some(r#"{"email":"","id":""}"#.into())),
            "identity.getAccounts" => Ok(Some("[]".into())),
            _ => Err(format!("{method} is not available")),
        }
    }

    /// Shows `url` to the user, or loads it `unseen`. A new flow of the extension takes the place of its last of the kind.
    fn sign_in(&self, url: &str, wanted: Wanted, unseen: Option<Unseen>, reply: u64) -> Answer {
        let held = &self.app.addons.held.identity;
        let who = self.who();
        let last = held.flows.borrow().iter().find_map(|flow| {
            (flow.who == who && flow.page.is_some() == unseen.is_some()).then_some(flow.id)
        });
        if let Some(last) = last {
            self.app.end_flow(last, Err(CANCELED));
        }
        let id = held.last.get() + 1;
        held.last.set(id);
        let page = if let Some(unseen) = &unseen {
            let session = self.app.profiles.session(self.profile, self.private);
            let mut state = ViewState::new(520., 640., 1.);
            state.visibility = ViewVisibility::Hidden;
            let config = ViewConfig::new(session.map_err(failed)?, url, state);
            let mut follow = watch((id, self.origin.clone()), url, unseen.ends_on_load);
            let follow = Box::new(move |_: &_, page: &PageState| follow(page));
            // It is in no window, so what it would ask the user goes unanswered.
            let owner = page::Owner {
                window: 0,
                private: self.private,
            };
            let page = page::Hosted::owned(&self.profile.core, &config, Some(owner), Some(follow));
            Some(page.map_err(failed)?)
        } else {
            None
        };
        held.flows.borrow_mut().push(Flow {
            id,
            who,
            reply,
            wanted,
            page,
        });
        let shown = match unseen {
            Some(unseen) => WindowApp::after(unseen.time, move || {
                if let Some(app) = super::app() {
                    app.end_flow(id, Err(NEEDS_USER));
                }
            })
            .map_err(failed),
            None => self.show_flow(url, id),
        };
        if let Err(error) = shown {
            self.app.end_flow(id, Err(&error));
        }
        Ok(None)
    }

    fn show_flow(&self, url: &str, id: u64) -> Result<(), String> {
        let app = super::app().ok_or("Lilo is closing")?;
        let window = self.window().ok_or("No window is open")?;
        let space = window.space().ok_or("No window is open")?;
        let (profile, over): (_, _) = (Rc::<Profile>::clone(self.profile), window.window.frame());
        let shown = app.open_flow(profile, space, over, url, (id, self.origin.clone()));
        shown.map_err(failed)
    }
}

impl App {
    /// Answers flow `id`, and closes its page. One that ended is no longer there.
    pub(crate) fn end_flow(&self, id: u64, end: Result<String, &str>) {
        let held = &self.addons.held.identity;
        let mut flows = held.flows.borrow_mut();
        let at = flows.iter().position(|flow| flow.id == id);
        let Some(flow) = at.map(|at| flows.swap_remove(at)) else {
            return;
        };
        drop(flows);
        self.close_flow(id);
        let answer = end
            .map_err(str::to_owned)
            .and_then(|url| match &flow.wanted {
                Wanted::Address => Ok(string(&url).to_string()),
                Wanted::Token(scopes) => self.keep_token(&flow.who, scopes, &url),
            });
        match answer {
            Ok(answer) => answer_reply(flow.reply, true, &answer),
            Err(error) => answer_reply(flow.reply, false, &error),
        };
    }

    /// Keeps the token the address `url` brings, as what the extension asked for.
    fn keep_token(&self, who: &Who, scopes: &[String], url: &str) -> Result<String, String> {
        let form = url.split_once('#').map_or("", |(_, form)| form);
        let Some(text) = field(form, "access_token").filter(|text| !text.is_empty()) else {
            let why = field(form, "error").unwrap_or_else(|| "no token".into());
            return Err(format!("OAuth2 request failed: {why}"));
        };
        let time = field(form, "expires_in").and_then(|time| time.parse().ok());
        let time = Duration::from_secs(time.unwrap_or(3600)).min(LONGEST);
        let mut tokens = self.addons.held.identity.tokens.borrow_mut();
        tokens.retain(|token| token.who != *who || token.scopes != scopes);
        tokens.push(Token {
            who: who.clone(),
            scopes: scopes.to_vec(),
            text: text.clone(),
            until: Instant::now() + time.saturating_sub(MARGIN),
        });
        drop(tokens);
        let granted = field(form, "scope").filter(|scope| !scope.is_empty());
        let granted = granted.map(|scope| scope.split(' ').map(str::to_owned).collect());
        Ok(token(&text, &granted.unwrap_or_else(|| scopes.to_vec())))
    }

    pub(super) fn release_identity(&self, runs: impl Fn(&Who) -> bool) {
        let held = &self.addons.held.identity;
        held.tokens.borrow_mut().retain(|token| runs(&token.who));
        let gone = held
            .flows
            .borrow()
            .iter()
            .filter(|flow| !runs(&flow.who))
            .map(|flow| flow.id)
            .collect::<Vec<_>>();
        for id in gone {
            self.end_flow(id, Err(CANCELED));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flow_ends_on_its_own_address_or_this_machine_s() {
        let own = "abcdefghijklmnopabcdefghijklmnop";
        for url in [
            &*format!("https://{own}.chromiumapp.org/done?code=1"),
            "http://localhost:4000/",
            "http://127.0.0.1/#a=b",
        ] {
            assert!(ends(own, "https://example.com/", url), "{url}");
        }
        let local = "http://localhost:4000/";
        assert!(
            !ends(own, local, local),
            "the service may be on this machine"
        );
        for url in [
            "https://ponmlkjihgfedcbaponmlkjihgfedcba.chromiumapp.org/",
            "https://chromiumapp.org/",
            "https://example.com/?to=localhost",
            "",
        ] {
            assert!(!ends(own, "https://example.com/", url), "{url}");
        }
    }

    #[test]
    fn a_form_gives_its_fields() {
        let form = "access_token=a%2Fb&scope=one+two&error=";
        assert_eq!(field(form, "access_token").as_deref(), Some("a/b"));
        assert_eq!(field(form, "scope").as_deref(), Some("one two"));
        assert_eq!(field(form, "token"), None);
    }
}
