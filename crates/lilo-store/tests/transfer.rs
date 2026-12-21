use lilo_store::states::States;
use std::{fs, io};

#[test]
fn stage_preserves_the_source_until_the_tree_commit_and_replaces_stale_targets() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lilo-stage-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let mut store = States::open(&dir);
    store.checkpoint("a", "tab", b"first".to_vec())?;
    store.checkpoint("b", "tab", b"obsolete".to_vec())?;
    store.checkpoint("a", "tab", b"latest".to_vec())?;
    for (from, to, tab) in [("a", "a", "tab"), ("a", "../b", "tab"), ("a", "b", "a/b")] {
        assert!(store.stage(from, to, tab).is_err());
    }
    assert!(store.stage("a", "b", "tab")?);
    let mut reopened = States::open(&dir);
    for space in ["a", "b"] {
        assert_eq!(reopened.read(space, "tab")?.unwrap(), b"latest");
    }
    store.set("a", "tab", None)?;
    store.set("b", "tab", Some(b"obsolete"))?;
    assert_eq!(reopened.read("b", "tab")?.unwrap(), b"obsolete");
    assert!(!store.stage("a", "b", "tab")?);
    assert_eq!(reopened.read("b", "tab")?, None);
    assert!(!store.stage("b", "empty", "tab")?);
    assert!(!dir.join("states/empty").exists());
    fs::remove_dir_all(dir)
}
