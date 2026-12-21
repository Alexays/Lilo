use super::{History, Path, Result, profile};

pub(super) fn check(dir: &Path) -> Result<()> {
    for (name, old, new) in [
        ("old-history", "/entry", "/"),
        ("old-log", "/destination", "/fresh"),
    ] {
        let pages = History::open(&profile(&dir.join(name)))?.recent_entries(100);
        let find = |path: &str| pages.iter().find(|e| e.url.ends_with(path));
        assert!(find(new).is_some(), "missing new visit in {name}");
        assert!(find(old).is_none(), "restoration counted in {name}");
        assert_eq!(find("/normal").is_some(), name == "old-log");
        assert!(!pages.iter().any(|e| e.url.contains("/private-")));
    }
    Ok(())
}
