use super::{Addon, Catalog};

#[test]
fn profile_count_excludes_the_pending_submission_until_stitch_accepts_it() {
    let dir = std::env::temp_dir().join(format!("lilo-count-{}", std::process::id()));
    let catalog = Catalog::open(&dir, 1, std::sync::mpsc::channel().1).unwrap();
    let submit = |id: &str| {
        catalog.items.borrow_mut().push(Addon {
            id: id.into(),
            name: id.into(),
            path: String::new(),
            version: "1".into(),
            popup: None,
            origin: None,
        });
    };
    assert_eq!(catalog.count(), 0);
    submit("first");
    assert_eq!(catalog.count(), 0);
    catalog.items.borrow_mut()[0].origin = Some("first".into());
    submit("second");
    assert_eq!(catalog.count(), 1);
    catalog.items.borrow_mut().pop();
    assert_eq!(catalog.count(), 1);
}
