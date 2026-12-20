use lilo_store::states::States;

#[test]
fn saving_one_tab_neither_rewrites_its_history_nor_removes_cold_tabs() {
    let dir = std::env::temp_dir().join(format!("lilo-cold-history-{}", std::process::id()));
    let mut store = States::open(&dir);
    store.set("space", "warm", Some(b"back")).unwrap();
    store.set("space", "cold", Some(b"forward")).unwrap();
    let mut reopened = States::open(&dir);
    let history = reopened.read("space", "warm").unwrap();
    let path = dir.join("states/space/warm");
    let timestamp = || std::fs::metadata(&path).unwrap().modified().unwrap();
    let before = timestamp();
    std::thread::sleep(std::time::Duration::from_millis(20));
    reopened.set("space", "warm", history.as_deref()).unwrap();
    assert_eq!(before, timestamp());
    reopened.set("space", "warm", None).unwrap();
    assert!(reopened.read("space", "warm").unwrap().is_none());
    assert_eq!(reopened.read("space", "cold").unwrap().unwrap(), b"forward");
    std::fs::remove_dir_all(dir).unwrap();
}
