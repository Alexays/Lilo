//! The stores' "not saved" report, in a process of its own: it reaches every open core.

use std::sync::Mutex;
use std::sync::mpsc;

use lilo_core::handler::Core;

#[test]
fn a_failed_write_reports_not_saved_once_and_saved_once_written() {
    let dir = std::env::temp_dir().join(format!("lilo-core-saved-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (sender, heard) = mpsc::channel();
    let sender = Mutex::new(sender);
    let core = Core::open(&dir, move |json| {
        if json.starts_with(br#"{"saved""#) {
            sender
                .lock()
                .unwrap()
                .send(String::from_utf8(json.to_vec()).unwrap())
                .unwrap();
        }
    })
    .unwrap();
    let create = |title: &str| {
        let message = format!(
            r#"{{"action":"bookmarks.create","payload":{{"title":"{title}","url":"https://example.com/{title}"}}}}"#
        );
        core.handle(message.as_bytes());
    };
    let log = dir.join("bookmarks.log");
    std::fs::create_dir(&log).unwrap();
    create("a");
    let failed = heard.recv().unwrap();
    assert!(
        failed.starts_with(r#"{"saved":false,"error":""#),
        "{failed}"
    );
    create("b");
    std::fs::remove_dir(log).unwrap();
    create("c");
    assert_eq!(heard.recv().unwrap(), r#"{"saved":true}"#);
    drop(core);
    assert!(heard.try_recv().is_err(), "each change of state once");

    let reopened = Core::open(&dir, |_| {}).unwrap();
    let tree =
        String::from_utf8(reopened.handle(br#"{"action":"bookmarks.getTree","payload":{}}"#))
            .unwrap();
    for title in ["a", "b", "c"] {
        assert!(
            tree.contains(&format!(r#""title":"{title}""#)),
            "{title} kept"
        );
    }
    drop(reopened);
    std::fs::remove_dir_all(dir).unwrap();
}
