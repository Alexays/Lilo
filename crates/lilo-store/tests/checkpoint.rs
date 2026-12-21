use lilo_store::{drain, states::States};
use std::{fs, io};

#[test]
fn pending_history_cannot_overwrite_a_newer_stack_or_revive_closed_tabs() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lilo-checkpoint-{}", std::process::id()));
    let mut store = States::open(&dir);
    for invalid in ["", "../bad", "x.part"] {
        assert!(store.checkpoint("a", invalid, vec![1]).is_err());
    }
    for i in 0..32 {
        store.checkpoint("a", "kept", vec![i])?;
        store.checkpoint("a", "closed", vec![i])?;
        store.checkpoint("b", "gone", vec![i])?;
    }
    store.set("a", "closed", None)?;
    store.remove_space("b")?;
    drain();
    let mut recovered = States::open(&dir);
    assert_eq!(recovered.read("a", "kept")?, Some(vec![31]));
    assert_eq!(recovered.read("a", "closed")?, None);
    assert!(!dir.join("states/b").exists());
    store.checkpoint("a", "kept", vec![32])?;
    assert_eq!(store.read("a", "kept")?, Some(vec![32]));
    store.checkpoint("a", "kept", vec![33])?;
    store.set("a", "kept", Some(&[34]))?;
    drain();
    assert_eq!(recovered.read("a", "kept")?, Some(vec![34]));
    fs::remove_dir_all(dir)
}
