//! The card of the calendar's event about to start. Off, no calendar is read and nothing waits.
use super::{App, Field, Host, Rc, Result, WindowApp, chrome, host, json, tabs::open_tabs};
use lilo_core::outside::outside;
use lilo_store::tabs::Node;
use std::{
    cell::RefCell,
    time::{Duration, SystemTime},
};
use stitch_sdk::window::{Calendar, CalendarAccess, CalendarEvent};

pub(super) const ENABLED: &str = "meetingCard";
/// The card shows from this long before the start until `GRACE` after.
const LEAD: Duration = Duration::from_mins(10);
const GRACE: Duration = Duration::from_mins(5);
/// How far ahead one read of the calendars looks.
const AHEAD: Duration = Duration::from_hours(24);

#[derive(Clone, Debug, PartialEq, Eq)]
struct Meeting {
    /// Of one occurrence: those of a repeated event share the event's.
    id: String,
    title: String,
    start: SystemTime,
    url: Option<String>,
}

#[derive(Default)]
struct State {
    calendar: Option<Rc<Calendar>>,
    /// Those of the last read, sorted by start.
    known: Vec<Meeting>,
    dismissed: Vec<String>,
    shown: Option<Meeting>,
    /// The end of the last read.
    until: Option<SystemTime>,
    /// When the calendars are read again.
    next: Option<SystemTime>,
}

#[derive(Default)]
pub(super) struct Meetings(RefCell<State>);

/// The link to join: the event's own address, else the first https one of its place, then of its notes.
fn link(event: &CalendarEvent) -> Option<String> {
    let secure = |url: &str| {
        let scheme = url.get(..8);
        scheme.is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://")) && host(url).is_some()
    };
    if let Some(url) = event.url.as_deref().filter(|url| secure(url)) {
        return Some(url.to_owned());
    }
    let texts = [&event.location, &event.notes].into_iter().flatten();
    let mut words = texts.flat_map(|text| {
        text.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '`'))
    });
    words.find_map(|word| {
        let url = &word[word.to_ascii_lowercase().find("http")?..];
        let url = url.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}']);
        secure(url).then(|| url.to_owned())
    })
}

fn epoch(time: SystemTime) -> Duration {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
}

/// The meetings the user goes to.
fn meetings(events: &[CalendarEvent]) -> Vec<Meeting> {
    let attended = events
        .iter()
        .filter(|event| !event.all_day && !event.canceled && !event.declined);
    let meetings = attended.map(|event| Meeting {
        id: format!("{}@{}", event.id, epoch(event.start).as_secs()),
        title: event.title.clone(),
        start: event.start,
        url: link(event),
    });
    meetings.collect()
}

/// The meeting to show at `now`, and when that changes: the soonest to come, else the last that started.
fn pick(state: &State, now: SystemTime, until: SystemTime) -> (Option<&Meeting>, SystemTime) {
    let (mut coming, mut started, mut next) = (None, None, until);
    for meeting in &state.known {
        let (from, to) = (meeting.start - LEAD, meeting.start + GRACE);
        if state.dismissed.contains(&meeting.id) || to <= now {
            continue;
        }
        if from > now {
            next = next.min(from);
        } else if meeting.start > now {
            next = next.min(meeting.start);
            coming = coming.or(Some(meeting));
        } else {
            next = next.min(to);
            started = Some(meeting);
        }
    }
    (coming.or(started), next)
}

fn event(shown: Option<&Meeting>) -> Vec<u8> {
    let mut out = br#"{"event":"meetingChanged","meeting":"#.to_vec();
    if let Some(meeting) = shown {
        out.extend_from_slice(br#"{"id":"#);
        json::string(&mut out, &meeting.id);
        out.extend_from_slice(br#","title":"#);
        json::string(&mut out, &meeting.title);
        out.extend_from_slice(
            format!(r#","start":{}"#, epoch(meeting.start).as_millis()).as_bytes(),
        );
        out.extend_from_slice(br#","url":"#);
        match &meeting.url {
            Some(url) => json::string(&mut out, url),
            None => out.extend_from_slice(b"null"),
        }
        out.push(b'}');
    } else {
        out.extend_from_slice(b"null");
    }
    out.push(b'}');
    out
}

impl App {
    /// Follows the setting. The system asks the user only when they just turned it on: `asked`.
    pub fn follow_meetings(self: &Rc<Self>, asked: bool) {
        let settings = &self.profiles.home.settings;
        if settings.get(ENABLED, |on| on != Some("true")) {
            return self.end_meetings();
        }
        let access = outside().calendar_access();
        if access == CalendarAccess::Granted || asked && access == CalendarAccess::NotAsked {
            let app = Rc::downgrade(self);
            let answered = outside().authorize_calendar(Box::new(move |calendar| {
                if let Some(app) = app.upgrade().filter(|app| !app.closed.get()) {
                    app.start_meetings(calendar);
                }
            }));
            if answered.is_err() {
                self.refuse_meetings();
            }
        } else if asked {
            // Refused before: only the system's settings can allow it now.
            self.refuse_meetings();
            let privacy =
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Calendars";
            if let Err(error) = outside().open_url(privacy) {
                Host::alert(error);
            }
        }
    }

    fn start_meetings(self: &Rc<Self>, calendar: Option<Calendar>) {
        let settings = &self.profiles.home.settings;
        if settings.get(ENABLED, |on| on != Some("true")) {
            return;
        }
        let Some(calendar) = calendar else {
            return self.refuse_meetings();
        };
        let app = Rc::downgrade(self);
        calendar.on_change(move || {
            if let Some(app) = app.upgrade() {
                app.read_calendar();
            }
        });
        if let Some(runtime) = self.runtime() {
            let app = Rc::downgrade(self);
            runtime.on_wake(move || {
                if let Some(app) = app.upgrade() {
                    // The wait set before the sleep ends late.
                    app.meetings.0.borrow_mut().next = None;
                    app.read_calendar();
                }
            });
        }
        self.meetings.0.borrow_mut().calendar = Some(Rc::new(calendar));
        self.read_calendar();
    }

    /// Without the calendars the setting goes back off.
    fn refuse_meetings(&self) {
        self.profiles.home.settings.set(ENABLED, Some("false"));
        self.end_meetings();
        if let Some(front) = self.front() {
            chrome::broadcast(&front.core().handle(br#"{"action":"getSettings"}"#));
        }
    }

    fn end_meetings(&self) {
        let ended = self.meetings.0.take();
        if ended.shown.is_some() {
            chrome::broadcast(&event(None));
        }
    }

    fn read_calendar(self: &Rc<Self>) {
        let calendar = self.meetings.0.borrow().calendar.clone();
        if let Some(calendar) = calendar {
            let now = SystemTime::now();
            self.show_events(&calendar.events(now - GRACE, now + AHEAD), now);
        }
    }

    /// `events` are those of the calendars from `now`.
    pub fn show_events(self: &Rc<Self>, events: &[CalendarEvent], now: SystemTime) {
        let mut state = self.meetings.0.borrow_mut();
        let known = meetings(events);
        let still = |id: &String| known.iter().any(|meeting| meeting.id == *id);
        state.dismissed.retain(still);
        state.known = known;
        state.until = Some(now + AHEAD);
        drop(state);
        self.show_meeting(now);
    }

    fn show_meeting(self: &Rc<Self>, now: SystemTime) {
        let mut state = self.meetings.0.borrow_mut();
        let (shown, next) = pick(&state, now, state.until.unwrap_or(now));
        let shown = shown.cloned();
        let changed = (state.shown != shown).then(|| event(shown.as_ref()));
        state.shown = shown;
        let waits = state.next.replace(next) != Some(next);
        drop(state);
        if let Some(event) = changed {
            chrome::broadcast(&event);
        }
        if waits {
            let app = Rc::downgrade(self);
            let delay = next.duration_since(now).unwrap_or_default();
            let read = move || {
                let Some(app) = app.upgrade() else { return };
                let mut state = app.meetings.0.borrow_mut();
                let due = state.next == Some(next);
                if due {
                    state.next = None;
                }
                drop(state);
                if due {
                    app.read_calendar();
                }
            };
            WindowApp::after(delay, read).unwrap_or_else(Host::alert);
        }
    }
}

impl Host {
    /// A window that opens gets the card on show.
    pub(super) fn tell_meeting(&self) {
        let state = self.app.meetings.0.borrow();
        let event = state.shown.as_ref().map(|shown| event(Some(shown)));
        drop(state);
        if let Some(event) = event {
            chrome::send(self.id, &event);
        }
    }

    /// Hides the card of the meeting `id`, on show. Joining opens its link, in the tab of the space that has it.
    pub(super) fn answer_meeting(&self, action: &str, id: &str) -> Result<()> {
        let mut state = self.app.meetings.0.borrow_mut();
        let Some(meeting) = state.shown.clone().filter(|shown| shown.id == id) else {
            return Ok(());
        };
        state.dismissed.push(meeting.id);
        drop(state);
        self.app.show_meeting(SystemTime::now());
        let Some(url) = meeting.url.filter(|_| action == "joinMeeting") else {
            return Ok(());
        };
        let known = self.space().and_then(|space| {
            self.core().with_tabs(|tabs| {
                let shows = |&id: &super::Id| {
                    let tab = tabs.node(id).and_then(Node::tab);
                    tab.is_some_and(|tab| tab.get(Field::Url) == Some(&url))
                };
                open_tabs(tabs, space).into_iter().find(shows)
            })
        });
        match known {
            Some(tab) => self.select(tab),
            None => self.new_tab(&url, false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: SystemTime = SystemTime::UNIX_EPOCH;

    fn at(minutes: u64) -> SystemTime {
        NOW + Duration::from_mins(minutes)
    }

    fn event(id: &str, start: u64) -> CalendarEvent {
        CalendarEvent {
            id: id.into(),
            title: format!("The {id}"),
            start: at(start),
            end: at(start + 30),
            all_day: false,
            url: None,
            location: None,
            notes: None,
            canceled: false,
            declined: false,
        }
    }

    #[test]
    fn a_meeting_shows_ten_minutes_before_it_starts_until_five_after() {
        let mut state = State {
            known: meetings(&[event("review", 100), event("planning", 112)]),
            ..State::default()
        };
        let shows = |now, name: Option<&str>, next| {
            let (shown, changes) = pick(&state, at(now), at(1000));
            let title = shown.map(|meeting| &*meeting.title);
            assert_eq!((title, changes), (name, at(next)), "at {now}");
        };
        shows(0, None, 90);
        shows(90, Some("The review"), 100);
        shows(100, Some("The review"), 102);
        shows(103, Some("The planning"), 105);
        shows(112, Some("The planning"), 117);
        shows(117, None, 1000);
        state.dismissed.push("planning@6720".into());
        assert_eq!(pick(&state, at(112), at(1000)), (None, at(1000)));
    }

    #[test]
    fn only_meetings_the_user_goes_to_are_known() {
        let mut events = ["all-day", "canceled", "declined", "kept"].map(|id| event(id, 60));
        events[0].all_day = true;
        events[1].canceled = true;
        events[2].declined = true;
        let known = meetings(&events);
        assert_eq!(known.len(), 1);
        assert_eq!(known[0].id, "kept@3600");
        assert_eq!(
            String::from_utf8(super::event(Some(&known[0]))).unwrap(),
            r#"{"event":"meetingChanged","meeting":{"id":"kept@3600","title":"The kept","start":3600000,"url":null}}"#
        );
        assert_eq!(
            super::event(None),
            br#"{"event":"meetingChanged","meeting":null}"#
        );
    }

    #[test]
    fn the_link_comes_from_the_address_then_the_place_then_the_notes() {
        let mut event = event("call", 60);
        assert_eq!(link(&event), None);
        event.notes =
            Some("See http://example.com/plain, then (https://example.com/notes).".into());
        assert_eq!(link(&event).unwrap(), "https://example.com/notes");
        event.location = Some("Room 4".into());
        assert_eq!(link(&event).unwrap(), "https://example.com/notes");
        event.location = Some("<a href=\"HTTPS://example.com/place\">Join</a>".into());
        assert_eq!(link(&event).unwrap(), "HTTPS://example.com/place");
        event.url = Some("http://example.com/event".into());
        assert_eq!(link(&event).unwrap(), "HTTPS://example.com/place");
        event.url = Some("https://example.com/event".into());
        assert_eq!(link(&event).unwrap(), "https://example.com/event");
    }
}
