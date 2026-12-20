use lilo_store::settings::Settings;

#[test]
fn concurrent_reads_observe_complete_settings() {
    let dir = std::env::temp_dir().join(format!("lilo-settings-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Settings::open(&dir, "settings").unwrap().0;
    let values = ["a".repeat(7), "b".repeat(300)];
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for i in 0..10000 {
                store.set("key", Some(&values[i % 2]));
            }
        });
        for _ in 0..10000 {
            store.get("key", |value| {
                assert!(value.is_none_or(|v| values.iter().any(|s| s == v)));
            });
        }
    });
    drop(store);
    lilo_store::drain();
    assert_eq!(
        Settings::open(&dir, "settings")
            .unwrap()
            .0
            .get("key", |v| v.map(str::to_owned)),
        Some(values[1].clone())
    );
    std::fs::remove_dir_all(dir).unwrap();
}
