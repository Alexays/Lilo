use super::{Browser, Path, Result};
use lilo_core::page;
use lilo_store::{
    history::History,
    tabs::{Field, Section, Tabs},
};

pub(super) fn seed(dir: &Path) -> Result<()> {
    History::open(dir)?.record_visit("https://www.example.com/a", "Example", None, 1)?;
    lilo_store::drain();
    Ok(())
}

pub(super) fn check(b: &Browser<'_>) -> Result<()> {
    let dir = std::env::var("LILO_TEST_CHECKPOINT")?;
    let old = b.active().unwrap();
    let space = Tabs::open(Path::new(&dir), 0)?.node(old).unwrap().space;
    for (url, typed, expected) in [
        ("https://EXAMPLE.com/", true, "https://www.example.com/"),
        ("https://example.com", false, "https://example.com"),
        ("https://example.com/a", true, "https://example.com/a"),
        ("https://example.com:443", true, "https://example.com:443"),
        ("https://other.example", true, "https://other.example"),
    ] {
        let read = || {
            lilo_store::drain();
            Tabs::open(Path::new(&dir), 0)
        };
        let before = read()?.children(space, None, Section::Unpinned).to_vec();
        b.post("lilo", &format!(r#"{{"action":"createTab","payload":{{"background":true,"typed":{typed},"url":"{url}"}}}}"#));
        let tabs = read()?;
        let id = *tabs
            .children(space, None, Section::Unpinned)
            .iter()
            .find(|id| !before.contains(id))
            .unwrap();
        assert_eq!(b.active(), Some(old));
        assert!(page::view(id).is_none());
        assert_eq!(
            tabs.node(id).unwrap().tab().unwrap().get(Field::Url),
            Some(expected)
        );
        b.command("closeTab", &crate::payload("id", id))?;
    }
    Ok(())
}
