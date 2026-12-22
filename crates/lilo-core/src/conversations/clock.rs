//! What conversations do later: one thread that sleeps until the next of them, and for good when there is none.
use super::Later;
use lilo_store::tabs::Id;
use std::{
    collections::HashMap,
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

type Key = (Id, Later);

/// Dropped, it ends its thread.
#[derive(Debug)]
pub struct Clock(mpsc::Sender<(Key, Option<Instant>)>);

impl Clock {
    pub fn new(due: impl Fn(Id, Later) + Send + 'static) -> Self {
        let (send, receive) = mpsc::channel();
        thread::spawn(move || {
            let mut waiting: HashMap<Key, Instant> = HashMap::new();
            loop {
                let next = waiting.iter().min_by_key(|(_, at)| **at);
                let next = next.map(|(key, at)| (*key, *at));
                let told = match next {
                    Some((_, at)) => {
                        receive.recv_timeout(at.saturating_duration_since(Instant::now()))
                    }
                    None => receive.recv().map_err(|_| RecvTimeoutError::Disconnected),
                };
                match (told, next) {
                    (Ok((key, Some(at))), _) => {
                        waiting.insert(key, at);
                    }
                    (Ok((key, None)), _) => {
                        waiting.remove(&key);
                    }
                    (Err(RecvTimeoutError::Timeout), Some((key, _))) => {
                        waiting.remove(&key);
                        due(key.0, key.1);
                    }
                    (Err(_), _) => return,
                }
            }
        });
        Self(send)
    }

    /// Does `what` for a conversation after `delay`, in place of the one it waits for.
    pub fn set(&self, tab: Id, what: Later, delay: Duration) {
        let _ = self.0.send(((tab, what), Some(Instant::now() + delay)));
    }

    pub fn cancel(&self, tab: Id, what: Later) {
        let _ = self.0.send(((tab, what), None));
    }
}

#[test]
fn a_later_time_takes_the_place_of_the_earlier_one() {
    let (tell, told) = mpsc::channel();
    let clock = Clock::new(move |tab, what| {
        let _ = tell.send((tab, what));
    });
    clock.set(1, Later::Stop, Duration::from_millis(10));
    clock.set(1, Later::Stop, Duration::from_millis(60));
    clock.set(2, Later::Save, Duration::from_millis(20));
    clock.set(3, Later::Count, Duration::from_millis(1));
    clock.cancel(3, Later::Count);
    assert_eq!(told.recv().unwrap(), (2, Later::Save));
    assert_eq!(told.recv().unwrap(), (1, Later::Stop));
}
