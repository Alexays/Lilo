mod fallback;
use super::{Path, Result, profile};
use lilo_store::history::History;

pub(super) fn check(dir: &Path) -> Result<()> {
    fallback::check(dir)?;
    let mut history = History::open(&profile(&dir.join("consistent")))?;
    let entries = history.recent_entries(10);
    let mut actual = Vec::new();
    for entry in &entries {
        let path = entry.url.rsplit('/').next().unwrap();
        actual.push((path, history.visits(&entry.url).len()));
    }
    actual.sort_unstable();
    assert_eq!(
        actual,
        [("destination", 1), ("entry", 1), ("entry#section", 1)]
    );
    Ok(())
}
