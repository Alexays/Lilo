use lilo_core::handler::Core;

#[test]
fn lookup_follows_stitch_host_boundaries_and_nearest_site() -> std::io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lilo-zoom-hosts-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let core = Core::open(&dir, |_| {})?;
    for (host, zoom) in [("example.com", 1.2), ("docs.example.com", 1.35)] {
        let request =
            format!(r#"{{"action":"zoom.set","payload":{{"host":"{host}","zoom":{zoom}}}}}"#);
        assert!(core.handle(request.as_bytes()).is_empty());
    }
    assert_eq!(core.zoom("example.com", None), Some(1.2));
    assert_eq!(core.zoom("notexample.com", None), None);
    assert_eq!(core.zoom("www.example.com", None), Some(1.2));
    assert_eq!(core.zoom("a.docs.example.com", None), Some(1.35));
    assert_eq!(core.zoom("a.docs.example.com", Some("private")), Some(1.35));
    drop(core);
    std::fs::remove_dir_all(dir)
}
