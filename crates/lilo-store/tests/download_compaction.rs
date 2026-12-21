use lilo_store::{
    downloads::{Download, Downloads},
    drain,
};
use std::{fs, io};
use stitch_sdk::json;

#[test]
fn compaction_includes_the_change_that_triggered_it() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lilo-compact-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let mut list = Downloads::open(&dir, 0.0)?;
    let value =
        json::parse(br#"{"url":"https://example.com","state":"complete","startedAt":1}"#).unwrap();
    let mut row = Download::parse(&value).unwrap();
    row.id = list.insert(row.clone());
    row.url.push_str(&"x".repeat(40 * 1024));
    row.received = 42;
    list.update(row.clone());
    drop(list);
    drain();
    let reopened = Downloads::open(&dir, 2.0)?;
    fs::remove_dir_all(dir)?;
    assert_eq!(reopened.get(row.id).map(|r| r.received), Some(42));
    assert_eq!(reopened.get(row.id), Some(&row));
    Ok(())
}
