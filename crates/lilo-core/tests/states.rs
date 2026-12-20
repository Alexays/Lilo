use lilo_core::handler::Core;
use lilo_store::{sqlite::Db, states::States};
use std::{fs, io};

#[test]
fn legacy_histories_are_imported_once_and_cannot_be_pruned_by_a_bridge_message() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lilo-core-states-{}", std::process::id()));
    fs::create_dir(&dir)?;
    Db::open(&dir.join("lilo.db"), true)?.exec(
        "CREATE TABLE tabInteractionStates (spaceId TEXT, tabId TEXT, state BLOB);
         INSERT INTO tabInteractionStates VALUES ('a','warm',x'00FF'),('b','cold',x'0102');",
    )?;
    let core = Core::open(&dir, |_| {})?;
    let mut store = States::open(&dir);
    store.set("a", "warm", Some(b"newer"))?;
    assert!(
        core.handle(br#"{"action":"legacy.moveIn","payload":{"spaces":[]}}"#)
            .is_empty()
    );
    assert_eq!(
        store.read("a", "warm")?.as_deref(),
        Some(b"newer".as_slice())
    );
    assert_eq!(store.read("b", "cold")?, Some(vec![1, 2]));
    let reply = core.handle(br#"{"action":"states.retain"}"#);
    assert_eq!(store.read("b", "cold")?, Some(vec![1, 2]));
    assert!(reply.starts_with(br#"{"error":"unknown action"#));
    drop(core);
    fs::remove_dir_all(dir)
}
