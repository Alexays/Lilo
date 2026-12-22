//! Keeps the machine awake while a command of a terminal or an agent works, for as long as the settings allow. Nothing is
//! timed while none does.
use super::{
    super::{App, Host, Id, Result, chrome},
    Terminals, app,
    session::Session,
};
use crate::words::say;
use lilo_core::outside::outside;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};
use stitch_sdk::window::{KeepAwake, WindowApp};

/// A command that prints nothing works for this long, unless the user says it does until it is done.
const SILENT: Duration = Duration::from_mins(5);
const HOURS: f64 = 8.;

#[derive(Debug, Default)]
pub struct Awake {
    held: Option<(KeepAwake, Instant)>,
    working: HashSet<Id>,
    /// What works until it ends, however silent.
    until_done: HashSet<Id>,
    /// What worked when the user let the machine sleep: any other command ends that.
    released: Option<HashSet<Id>>,
    /// Whether it was held for as long as it may be: not again before all is done.
    spent: bool,
    due: Option<Instant>,
}

impl Awake {
    /// Takes how long each command and agent at work has been silent. Whether to stay awake for them, and when the first of them
    /// stops to count.
    fn follow(&mut self, silent: &HashMap<Id, Duration>) -> (bool, Option<Duration>) {
        self.until_done.retain(|id| silent.contains_key(id));
        self.working.clear();
        let mut next = None;
        for (&id, &silence) in silent {
            let left = SILENT.saturating_sub(silence);
            if self.until_done.contains(&id) {
                self.working.insert(id);
            } else if !left.is_zero() {
                self.working.insert(id);
                if !silence.is_zero() {
                    next = next.into_iter().chain([left]).min();
                }
            }
        }
        self.spent &= !self.working.is_empty();
        let working = &self.working;
        self.released.take_if(|known| !working.is_subset(known));
        if let Some(known) = &mut self.released {
            known.retain(|id| working.contains(id));
        }
        let wants = !working.is_empty() && self.released.is_none() && !self.spent;
        (wants, next)
    }
}

impl Terminals {
    /// The command of a terminal that keeps the machine awake until it is done, or could.
    pub fn until_done(&self, session: &Session) -> Option<bool> {
        let known = self.awake.borrow().until_done.contains(&session.id);
        session.silence().map(|_| known)
    }

    pub fn holds_awake(&self) -> bool {
        self.awake.borrow().held.is_some()
    }

    /// What works, in the order it was opened.
    pub fn working(&self) -> Vec<Id> {
        let mut working: Vec<Id> = self.awake.borrow().working.iter().copied().collect();
        working.sort_unstable();
        working
    }
}

impl App {
    /// Holds the machine awake or lets go, as what the terminals and the agents do asks for now.
    pub fn keep_awake(&self) -> Result<()> {
        let silent = self.terminals.sessions().into_iter();
        let silent = silent.filter_map(|session| Some((session.id, session.silence()?)));
        let silent = silent.chain(self.agents_at_work());
        let settings = &self.profiles.home.settings;
        let allowed = settings.get("terminalPreventSleep", |on| on != Some("false"));
        let hours = settings.get("terminalLidMaxHours", |hours| hours?.parse::<f64>().ok());
        let most = Duration::try_from_secs_f64(hours.unwrap_or(HOURS) * 3600.);
        let most = most.unwrap_or(Duration::MAX);
        let now = Instant::now();
        let mut awake = self.terminals.awake.borrow_mut();
        let (wants, mut next) = awake.follow(&silent.collect());
        let held = awake.held.is_some();
        if wants && allowed {
            let reason = "A command or an agent is working";
            let since = awake
                .held
                .get_or_insert_with(|| (KeepAwake::new(reason, false), now))
                .1;
            let left = most.saturating_sub(now - since);
            if left.is_zero() {
                (awake.held, awake.spent) = (None, true);
                let why = say("Commands kept the Mac awake for the maximum duration.");
                let _ = outside().notify("awake", &say("Sleep is back on"), &why, true, &[]);
            } else if left < Duration::MAX {
                next = next.into_iter().chain([left]).min();
            }
        } else {
            awake.held = None;
        }
        let holds = awake.held.is_some();
        let due = awake.due;
        drop(awake);
        if holds != held {
            self.show_status();
        }
        let Some(left) = next.filter(|_| holds) else {
            return Ok(());
        };
        let at = now + left;
        if due.is_some_and(|due| (now..=at).contains(&due)) {
            return Ok(());
        }
        self.terminals.awake.borrow_mut().due = Some(at);
        WindowApp::after(left, move || {
            if let Some(app) = app().filter(|app| app.terminals.awake.borrow().due == Some(at)) {
                app.terminals.awake.borrow_mut().due = None;
                app.keep_awake().unwrap_or_else(Host::alert);
            }
        })?;
        Ok(())
    }
}

/// The part that holds with the lid closed needs a helper with more rights, which this build has not: the interface then
/// leaves its settings out.
const STATE: &[u8] = br#"{"event":"keepAwakeChanged","helperStatus":"unsigned"}"#;

impl Host {
    pub(super) fn awake_action(&self, action: &str, of: Option<Arc<Session>>) -> Result<()> {
        let terminals = &self.app.terminals;
        match action {
            "getKeepAwakeState" => {
                chrome::send(self.id, STATE);
                terminals.told.borrow_mut().remove(&self.id);
                self.app.tell_activity();
            }
            "keepAwakeUntilDone" => {
                if let Some(session) = of {
                    terminals.awake.borrow_mut().until_done.insert(session.id);
                    self.app.keep_awake()?;
                }
            }
            _ => {
                let mut awake = terminals.awake.borrow_mut();
                awake.released = Some(awake.working.clone());
                drop(awake);
                self.app.keep_awake()?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn minutes(n: u64) -> Duration {
        Duration::from_mins(n)
    }

    #[test]
    fn a_silent_command_counts_for_a_while_and_one_marked_until_it_is_done() {
        let mut awake = Awake::default();
        assert_eq!(awake.follow(&HashMap::new()), (false, None));
        let printing = HashMap::from([(1, Duration::ZERO)]);
        assert_eq!(awake.follow(&printing), (true, None));
        let silent = HashMap::from([(1, minutes(2)), (2, minutes(4))]);
        assert_eq!(awake.follow(&silent), (true, Some(minutes(1))));
        let long = HashMap::from([(1, minutes(5))]);
        assert_eq!(awake.follow(&long), (false, None));
        // What `keepAwakeUntilDone` does.
        awake.until_done.insert(1);
        assert_eq!(awake.follow(&long), (true, None));
        awake.follow(&HashMap::new());
        assert_eq!(awake.follow(&long), (false, None));
    }

    #[test]
    fn let_sleep_lasts_until_another_command_starts() {
        let mut awake = Awake::default();
        let one = HashMap::from([(1, Duration::ZERO)]);
        let two = HashMap::from([(1, Duration::ZERO), (2, Duration::ZERO)]);
        awake.follow(&one);
        awake.released = Some(awake.working.clone());
        assert!(!awake.follow(&one).0);
        assert!(awake.follow(&two).0 && awake.follow(&one).0);
        // The same terminal's next command is another one.
        awake.released = Some(awake.working.clone());
        assert!(!awake.follow(&HashMap::new()).0);
        assert!(awake.follow(&one).0);
        // The longest hold is over until all is done.
        awake.spent = true;
        assert!(!awake.follow(&two).0);
        awake.follow(&HashMap::new());
        assert!(awake.follow(&two).0);
    }

    #[test]
    fn the_interface_learns_that_the_lid_is_out_of_reach() {
        let state = std::str::from_utf8(STATE).unwrap();
        assert!(state.contains("keepAwakeChanged") && state.contains("unsigned"));
    }
}
