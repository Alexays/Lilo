//! Links other apps hand over: the user's rules send each to a space or to a Little window.
use super::{App, Host, Id, Rc, Result, Value, chrome, host, json, parse_id, web_url};

#[derive(Debug, PartialEq, Eq)]
enum Destination {
    /// The space on screen.
    Shown,
    Little,
    Space(Id),
}

/// What a window opens from outside: pages of the web and local files.
pub(super) fn opens(url: &str) -> bool {
    web_url(url) || url.starts_with("file://")
}

/// The first of `rules` (`[{match, pattern, destination}]`) that takes `url`, else `fallback`. One that names a space
/// that is gone counts for nothing.
fn destination(
    url: &str,
    rules: Option<&str>,
    fallback: Option<&str>,
    known: impl Fn(Id) -> bool,
) -> Destination {
    let resolve = |name: Option<&str>| match name? {
        "little" => Some(Destination::Little),
        id => parse_id(id).filter(|&id| known(id)).map(Destination::Space),
    };
    let site = host(url).unwrap_or_default();
    let url = url.to_lowercase();
    let rules = rules.and_then(|rules| json::parse(rules).ok());
    let rule = rules.as_ref().and_then(Value::as_array).and_then(|rules| {
        rules.iter().find(|rule| {
            let text = |key| rule.get(key).and_then(Value::as_str).unwrap_or_default();
            let pattern = text("pattern").trim().to_lowercase();
            if pattern.is_empty() {
                false
            } else if text("match") == "host" {
                let parent = site.strip_suffix(&pattern);
                parent.is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
            } else {
                url.contains(&pattern)
            }
        })
    });
    let named = rule.and_then(|rule| rule.get("destination")?.as_str());
    let ruled = resolve(named).or_else(|| resolve(fallback));
    ruled.unwrap_or(Destination::Shown)
}

impl App {
    /// The space links open in: the one on screen, unless it is private.
    pub fn link_space(&self) -> Option<Id> {
        let shown = self.front().and_then(|front| front.space());
        let shown = shown.filter(|&space| !self.profiles.owns(space));
        shown.or_else(|| {
            let index = self.profiles.home.index();
            let regular = index.spaces().iter().find(|space| !space.props.private);
            let id = regular.map(|space| space.id);
            drop(index);
            id
        })
    }

    /// Brings forward a window on `space`: one that shows it, else the front one.
    pub fn window_on(&self, space: Id) -> Result<Option<Rc<Host>>> {
        let Some(host) = self.showing(space).pop().or_else(|| self.front()) else {
            return Ok(None);
        };
        if host.space() != Some(space) {
            host.go_to_space(space)?;
        }
        host.window.focus();
        Ok(Some(host))
    }

    pub fn open_link(self: &Rc<Self>, url: &str) -> Result<()> {
        if !opens(url) {
            return Ok(());
        }
        let settings = &self.profiles.home.settings;
        let known = |id| self.profiles.home.space_profile(id).is_some();
        let rules = settings.get("externalLinkRules", |rules| rules.map(str::to_owned));
        let fallback = settings.get("externalLinkDefault", |to| to.map(str::to_owned));
        let space = match destination(url, rules.as_deref(), fallback.as_deref(), known) {
            Destination::Little => return self.open_little(Some(url)),
            Destination::Space(id) => Some(id),
            Destination::Shown => self.link_space(),
        };
        let host = space.map(|space| self.window_on(space)).transpose()?;
        let Some(host) = host.flatten() else {
            return Ok(());
        };
        chrome::send(host.id, br#"{"event":"closeCommandBarAfterNavigation"}"#);
        match host.blank_tab() {
            Some(tab) => host.navigate_tab(tab, url)?,
            None => host.new_tab(url, false)?,
        }
        self.settle()
    }
}

#[test]
fn a_link_goes_where_the_first_rule_that_takes_it_says() {
    use lilo_core::handler::tabs::format_id;
    let (work, gone) = (format_id(5), format_id(6));
    let rules = format!(
        r#"[{{"match":"host","pattern":" ","destination":"little"}},
        {{"match":"host","pattern":" Example.com ","destination":"{work}"}},
        {{"match":"url","pattern":"/Invite/","destination":"little"}},
        {{"match":"host","pattern":"gone.example","destination":"{gone}"}}]"#
    );
    let to = |url, rules, fallback| destination(url, rules, fallback, |id| id == 5);
    let ruled = |url| to(url, Some(&*rules), None);
    assert_eq!(ruled("https://example.com/invite/1"), Destination::Space(5));
    assert_eq!(
        ruled("https://docs.EXAMPLE.com:8080/"),
        Destination::Space(5)
    );
    assert_eq!(ruled("https://notexample.com/"), Destination::Shown);
    assert_eq!(ruled("https://calls.example/invite/1"), Destination::Little);
    assert_eq!(ruled("https://gone.example/"), Destination::Shown);
    let gone = "https://gone.example/";
    assert_eq!(to(gone, Some(&*rules), Some("little")), Destination::Little);
    assert_eq!(
        to(gone, Some("[broken"), Some(&*work)),
        Destination::Space(5)
    );
    assert_eq!(to(gone, None, None), Destination::Shown);
}
