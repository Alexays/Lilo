//! `chrome.tts`: every extension shares one voice, one queue and one pause, as in Chrome.
use super::{Answer, App, Caller, NULL, Value, Who, extensions, manifest::strings, object, string};
use std::{cell::RefCell, collections::VecDeque};
use stitch_sdk::window::{Speech, SpeechEvent, Utterance};

const EVENTS: [&str; 5] = ["start", "end", "word", "pause", "resume"];

struct Said {
    who: Who,
    /// The number its page knows it by; none hears nothing.
    source: Option<Value<'static>>,
    /// The events its page asked for, all when empty.
    wants: Vec<String>,
    text: String,
    voice: String,
    lang: String,
    rate: f32,
    pitch: f32,
    volume: f32,
}

impl Said {
    /// Tells its extension of `kind`, with where the voice is in the text and the length of the word there.
    fn tell(&self, kind: &str, at: Option<usize>, length: Option<usize>) {
        let wanted = self.wants.is_empty() || self.wants.iter().any(|want| want == kind);
        let Some(source) = self.source.clone().filter(|_| wanted) else {
            return;
        };
        let last = matches!(kind, "end" | "interrupted" | "cancelled" | "error");
        let number = |at: usize| Value::Int(i32::try_from(at).unwrap_or(i32::MAX));
        let mut event = vec![
            ("type", string(kind)),
            ("srcId", source),
            ("isFinalEvent", Value::Bool(last)),
        ];
        event.extend(at.map(|at| ("charIndex", number(at))));
        event.extend(length.map(|length| ("length", number(length))));
        let args = Value::Array(vec![object(event)]).to_string();
        extensions::send_event(self.who.0, &self.who.1, "tts.onEvent", &args);
    }
}

#[derive(Default)]
struct Queue {
    /// Made for the first text.
    voice: Option<Speech>,
    said: Option<Said>,
    next: VecDeque<Said>,
    paused: bool,
    /// Where the voice is in the text.
    at: usize,
}

#[derive(Default)]
pub struct State(RefCell<Queue>);

impl Queue {
    /// Says the next text, unless one is being said or all wait. One the system refuses ends with an error.
    fn go_on(&mut self) {
        while !self.paused
            && self.said.is_none()
            && let Some(next) = self.next.pop_front()
        {
            if self.voice.is_none() {
                self.voice = Speech::new(hear).ok();
            }
            self.at = 0;
            let utterance = Utterance {
                text: &next.text,
                voice: &next.voice,
                lang: &next.lang,
                rate: next.rate,
                pitch: next.pitch,
                volume: next.volume,
            };
            let voice = self.voice.as_ref();
            if voice.is_some_and(|voice| voice.speak(&utterance).is_ok()) {
                self.said = Some(next);
            } else {
                next.tell("error", None, None);
            }
        }
    }

    fn stop(&mut self) {
        self.paused = false;
        if let Some(said) = self.said.take() {
            if let Some(voice) = &self.voice {
                voice.stop();
            }
            said.tell("interrupted", None, None);
        }
    }

    fn clear(&mut self) {
        self.stop();
        for said in self.next.drain(..) {
            said.tell("cancelled", None, None);
        }
    }

    fn pause(&mut self, paused: bool) {
        if std::mem::replace(&mut self.paused, paused) == paused {
            return;
        }
        let Some((said, voice)) = self.said.as_ref().zip(self.voice.as_ref()) else {
            return self.go_on();
        };
        if paused {
            voice.pause();
        } else {
            voice.resume();
        }
        let kind = if paused { "pause" } else { "resume" };
        said.tell(kind, Some(self.at), None);
    }
}

fn hear(event: SpeechEvent) {
    let Some(app) = super::app() else { return };
    let mut queue = app.addons.held.speech.0.borrow_mut();
    if let SpeechEvent::Word { start, .. } = event {
        queue.at = start;
    }
    let ended = event == SpeechEvent::End;
    let said = queue.said.take_if(|_| ended);
    if let Some(said) = said.as_ref().or(queue.said.as_ref()) {
        match event {
            SpeechEvent::Start => said.tell("start", Some(0), None),
            SpeechEvent::Word { start, length } => said.tell("word", Some(start), Some(length)),
            SpeechEvent::End => said.tell("end", Some(said.text.encode_utf16().count()), None),
        }
    }
    queue.go_on();
}

impl Caller<'_> {
    pub(super) fn speech(&self, method: &str, args: &[Value<'_>]) -> Answer {
        let mut queue = self.app.addons.held.speech.0.borrow_mut();
        match method {
            "tts.speak" => {
                let said = self.said(args);
                let waits = args.get(1).and_then(|options| options.get("enqueue"));
                if waits != Some(&Value::Bool(true)) {
                    let paused = queue.paused;
                    queue.clear();
                    queue.paused = paused;
                }
                queue.next.push_back(said);
                queue.go_on();
            }
            // Chrome lets an extension end only its own text, but then empties the whole queue.
            "tts.stop" => {
                let who = self.who();
                if queue.said.as_ref().is_none_or(|said| said.who == who) {
                    queue.clear();
                }
            }
            "tts.pause" => queue.pause(true),
            "tts.resume" => queue.pause(false),
            "tts.isSpeaking" => return Ok(Some(queue.said.is_some().to_string())),
            "tts.getVoices" => {
                let events: Vec<_> = EVENTS.iter().map(|event| string(event)).collect();
                let voices = Speech::voices().into_iter().map(|voice| {
                    object(vec![
                        ("voiceName", string(&voice.name)),
                        ("lang", string(&voice.lang)),
                        ("remote", Value::Bool(false)),
                        ("eventTypes", Value::Array(events.clone())),
                    ])
                });
                return Ok(Some(Value::Array(voices.collect()).to_string()));
            }
            _ => return Err(format!("{method} is not available")),
        }
        Ok(Some(NULL.into()))
    }

    /// What `tts.speak` gives, which the engine checked.
    fn said(&self, args: &[Value<'_>]) -> Said {
        let text = args.first().and_then(Value::as_str).unwrap_or_default();
        let options = args.get(1).unwrap_or(&Value::Null);
        let named = |key| options.get(key).and_then(Value::as_str).unwrap_or_default();
        #[expect(clippy::cast_possible_truncation, reason = "between two small bounds")]
        let level = |key| options.get(key).and_then(Value::as_f64).unwrap_or(1.) as f32;
        Said {
            who: self.who(),
            source: options.get("srcId").cloned().map(Value::into_owned),
            wants: strings(options.get("desiredEventTypes")),
            text: text.to_owned(),
            voice: named("voiceName").to_owned(),
            lang: named("lang").to_owned(),
            rate: level("rate"),
            pitch: level("pitch"),
            volume: level("volume"),
        }
    }
}

impl App {
    pub(super) fn release_speech(&self, runs: impl Fn(&Who) -> bool) {
        let mut queue = self.addons.held.speech.0.borrow_mut();
        queue.next.retain(|said| runs(&said.who));
        if queue.said.as_ref().is_some_and(|said| !runs(&said.who)) {
            queue.stop();
            queue.go_on();
        }
    }
}
