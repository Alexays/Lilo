use lilo_store::states::States;
use std::{fs, io};

#[test]
fn closing_a_tab_removes_history_imported_after_a_cache_miss() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lilo-import-miss-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let mut store = States::open(&dir);
    assert_eq!(store.read("space", "tab")?, None);
    store.import("space", &[("tab".into(), b"history".to_vec())])?;
    assert_eq!(fs::read(dir.join("states/space/tab"))?, b"history");
    store.set("space", "tab", None)?;
    assert_eq!(States::open(&dir).read("space", "tab")?, None);
    fs::remove_dir_all(dir)
}
