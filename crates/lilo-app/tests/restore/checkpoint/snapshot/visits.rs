use super::{Path, Result};
use lilo_store::history::History;

// The restored document itself, a failed load and a cancelled load contribute no visits.
pub(super) fn check(dir: &Path) -> Result<()> {
    let mut history = History::open(dir)?;
    let entries = history.recent_entries(10);
    let mut actual = entries
        .iter()
        .map(|entry| {
            let path = entry.url.rsplit('/').next().unwrap();
            (path, history.visits(&entry.url).len())
        })
        .collect::<Vec<_>>();
    actual.sort_unstable();
    assert_eq!(
        actual,
        [("destination", 1), ("entry", 1), ("entry#section", 1)]
    );
    Ok(())
}
