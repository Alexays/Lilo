use super::*;
use std::sync::{OnceLock, Weak};

type Answers = dyn Fn(&str, &Json) -> Json + Send + Sync;

/// A page that answers each call with what the test says, and keeps what was sent.
pub struct Fake {
    answers: Box<Answers>,
    pub sent: Mutex<Vec<(String, Json)>>,
    pub state: Mutex<State>,
    /// Where the agent's mouse went.
    pub points: Mutex<Vec<(f64, f64)>>,
    page: OnceLock<Weak<Page>>,
}

struct Shared(Arc<Fake>);

impl Surface for Shared {
    fn send(&self, message: String) {
        let message = value::read(message.as_bytes()).unwrap();
        let method = string(&message, "method").unwrap().to_owned();
        let params = message.get("params").unwrap().clone();
        let result = (self.0.answers)(&method, &params);
        self.0.sent.lock().unwrap().push((method, params));
        let id = message.get("id").unwrap().clone();
        let reply = object! { "id" => id, "result" => result };
        if let Some(page) = self.0.page.get().and_then(Weak::upgrade) {
            page.receive(&value::text(&reply));
        }
    }
    fn state(&self) -> Option<State> {
        Some(self.0.state.lock().unwrap().clone())
    }
    fn go(&self, go: Go) -> Result<(), ToolError> {
        if let Go::Load(url) = go {
            self.0.state.lock().unwrap().url = url;
        }
        Ok(())
    }
    fn point(&self, at: (f64, f64)) {
        self.0.points.lock().unwrap().push(at);
    }
}

/// What a script's value comes back as.
pub fn valued(value: impl value::ToJson) -> Json {
    object! { "result" => object! { "value" => value } }
}

pub fn fake(
    url: &str,
    answers: impl Fn(&str, &Json) -> Json + Send + Sync + 'static,
) -> (Arc<Fake>, Arc<Page>) {
    let fake = Arc::new(Fake {
        answers: Box::new(move |method, params| {
            if method == "Page.createIsolatedWorld" {
                return object! { "executionContextId" => 7 };
            }
            answers(method, params)
        }),
        sent: Mutex::default(),
        state: Mutex::new(State {
            url: url.to_owned(),
            ..State::default()
        }),
        points: Mutex::default(),
        page: OnceLock::new(),
    });
    let page = Page::open(Box::new(Shared(Arc::clone(&fake))), None);
    fake.page.set(Arc::downgrade(&page)).unwrap();
    (fake, page)
}

impl Fake {
    pub fn of(&self, method: &str) -> Vec<Json> {
        let mut sent = self.sent.lock().unwrap().clone();
        sent.retain(|(known, _)| known == method);
        sent.into_iter().map(|(_, params)| params).collect()
    }
}

#[test]
fn scripts_run_in_a_world_made_once_per_document() {
    let (fake, page) = fake("https://example.com/", |_, params| {
        let script = string(params, "expression").unwrap_or_default();
        valued(script.len())
    });
    for _ in 0..2 {
        assert_eq!(page.evaluate("1+1", ANSWER), Ok(Json::Int(3)));
    }
    assert_eq!(fake.of("Page.createIsolatedWorld").len(), 1);
    assert_eq!(
        fake.of("Runtime.evaluate")[0].get("contextId"),
        Some(&Json::Int(7))
    );
    page.notes().note("log", "old".to_owned());
    page.receive(r#"{"method":"Runtime.executionContextsCleared","params":{}}"#);
    assert!(
        page.notes().console.is_empty(),
        "a document's console is its own"
    );
    page.evaluate("1", ANSWER).unwrap();
    assert_eq!(fake.of("Page.createIsolatedWorld").len(), 2);
}

#[test]
fn a_page_that_goes_ends_the_calls_that_wait_on_it() {
    struct Silent;
    impl Surface for Silent {
        fn send(&self, _: String) {}
        fn state(&self) -> Option<State> {
            None
        }
        fn go(&self, _: Go) -> Result<(), ToolError> {
            Ok(())
        }
        fn point(&self, _: (f64, f64)) {}
    }
    let page = Page::open(Box::new(Silent), None);
    let late = page.call("DOM.enable", object! {}, Duration::from_millis(5));
    assert_eq!(
        late.unwrap_err().message,
        "The page did not answer DOM.enable in time"
    );
    let waits = Arc::clone(&page);
    let waits = thread::spawn(move || waits.ask("DOM.enable", object! {}));
    while page.notes().waiting.is_empty() {
        thread::yield_now();
    }
    page.close();
    assert_eq!(waits.join().unwrap().unwrap_err().message, GONE);
    assert_eq!(
        page.ask("DOM.enable", object! {}).unwrap_err().message,
        GONE
    );
}

#[test]
fn the_network_is_kept_with_its_times() {
    let (_, page) = fake("https://example.com/", |_, _| object! {});
    page.receive(r#"{"method":"Network.requestWillBeSent","params":{"requestId":"1","type":"Fetch","timestamp":10.5,"request":{"url":"https://example.com/a","method":"POST","postData":"x"}}}"#);
    let left = page.drain(|_| true, Instant::now());
    assert_eq!(left.len(), 1);
    page.receive(r#"{"method":"Network.responseReceived","params":{"requestId":"1","response":{"status":201,"mimeType":"text/html","timing":{"receiveHeadersEnd":12.4}}}}"#);
    page.receive(r#"{"method":"Network.loadingFinished","params":{"requestId":"1","timestamp":10.75,"encodedDataLength":42}}"#);
    let request = page.notes().requests[0].clone();
    assert_eq!(
        (request.status, request.size, request.took_ms()),
        (Some(201), Some(42), Some(250))
    );
    assert!(page.drain(|_| true, Instant::now() + ANSWER).is_empty());
}

#[test]
fn a_rule_answers_the_request_it_takes_and_lets_the_others_go() {
    let (fake, page) = fake("https://example.com/", |_, params| {
        let script = string(params, "expression").unwrap_or_default();
        if script.contains("/held") {
            valued(object! { "index" => 0, "path" => Json::Null })
        } else {
            valued(Json::Null)
        }
    });
    let response = object! { "status" => 503, "body" => "no" };
    page.notes().rules.push(Rule {
        id: 1,
        fields: object! { "urlPattern" => "held", "response" => response },
        served: None,
        hits: 0,
        error: None,
    });
    page.hold().unwrap();
    assert_eq!(fake.of("Fetch.enable").len(), 1);
    for path in ["held", "other"] {
        page.decide(&object! { "requestId" => path, "request" => object! { "url" => format!("https://example.com/{path}") } });
    }
    let answer = &fake.of("Fetch.fulfillRequest")[0];
    assert_eq!(answer.get("responseCode"), Some(&Json::Int(503)));
    assert_eq!(string(answer, "body"), Some("bm8="));
    assert_eq!(
        string(&fake.of("Fetch.continueRequest")[0], "requestId"),
        Some("other")
    );
    assert_eq!(page.notes().rules[0].hits, 1);
    page.notes().rules.clear();
    page.hold().unwrap();
    assert_eq!(fake.of("Fetch.disable").len(), 1);
}

#[test]
fn a_rule_serves_only_what_the_user_allowed() {
    let folder = crate::agents::scratch::Scratch::new();
    folder.write("open/a.json", "{}");
    folder.write("secret.txt", "s");
    let path = |name: &str| folder.0.join(name).display().to_string();
    assert!(serve(&path("open/"), &path("open/a.json")).is_some());
    assert!(serve(&path("open/"), &path("open/../secret.txt")).is_none());
    assert!(serve(&path("secret.txt"), &path("secret.txt")).is_some());
    assert!(serve(&path("secret.txt"), &path("open/a.json")).is_none());
}
