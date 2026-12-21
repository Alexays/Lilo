use super::{History, Path, Result};

pub(super) fn check(dir: &Path) -> Result<()> {
    for (name, old, new) in [
        ("old-history", "/entry", "/"),
        ("old-log", "/destination", "/fresh"),
    ] {
        let pages = History::open(&dir.join(name))?.recent_entries(100);
        let seen = |path: &str| pages.iter().any(|e| e.url.ends_with(path));
        assert!(seen(new), "missing new visit in {name}");
        assert!(!seen(old), "restoration counted in {name}");
    }
    Ok(())
}
