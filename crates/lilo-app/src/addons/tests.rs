use super::{Addon, Catalog};

#[test]
fn profile_count_excludes_the_pending_submission_until_stitch_accepts_it() {
    let dir = std::env::temp_dir().join(format!("lilo-count-{}", std::process::id()));
    let mut catalog = Catalog::open(&dir).unwrap();
    let submit = |catalog: &mut Catalog, id: &str| {
        catalog.items.push(Addon {
            id: id.into(),
            name: id.into(),
            path: String::new(),
            version: "1".into(),
            popup: None,
            origin: None,
        });
    };
    assert_eq!(catalog.count(), 0);
    submit(&mut catalog, "first");
    assert_eq!(catalog.count(), 0);
    catalog.items[0].origin = Some("first".into());
    submit(&mut catalog, "second");
    assert_eq!(catalog.count(), 1);
    catalog.items.pop();
    assert_eq!(catalog.count(), 1);
}
