use lilo_core::handler::Core;
use lilo_store::states::load;

#[test]
fn states_put_through_a_core_load_from_its_directory_alone() {
    let dir = std::env::temp_dir().join(format!("lilo-core-states-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let core = Core::open(&dir, |_| {}).unwrap();
    let space = "00000000-0000-4000-8000-000000000001";
    core.put_states(
        space,
        &[("tab-a", b"state a"), ("tab-b", &[0, 1, 2, 255])],
        false,
    )
    .unwrap();
    let mut states = load(&dir, space).unwrap();
    states.sort();
    assert_eq!(
        states,
        [
            ("tab-a".into(), b"state a".to_vec()),
            ("tab-b".into(), vec![0, 1, 2, 255])
        ]
    );
    assert!(
        core.handle(br#"{"action":"states.retain","payload":{"spaces":[]}}"#)
            .is_empty()
    );
    assert!(load(&dir, space).unwrap().is_empty());
    drop(core);
    std::fs::remove_dir_all(dir).unwrap();
}
