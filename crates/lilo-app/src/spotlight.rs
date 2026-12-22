//! The bookmarks of each profile in the system's search. The profile's folder keeps what the search holds, so that a
//! change sends the difference alone.
use super::{App, Host, Id, Rc, WindowApp, json, tabs::now, updates::back};
use lilo_core::{handler::tabs::format_id, outside::outside};
use std::{cell::RefCell, collections::BTreeMap, fs, io, path::Path, time::Duration};
use stitch_sdk::window::SearchItem;

const WEEK: i64 = 7 * 24 * 3_600_000;
/// An extension that syncs makes many changes at once.
const SETTLED: Duration = Duration::from_secs(1);

/// The profiles whose bookmarks are on their way.
#[derive(Default)]
pub(super) struct Spotlight(RefCell<Vec<Id>>);

/// The name earlier versions gave them, so that their links go as new ones come.
fn group(profile: Id) -> String {
    format!("bookmarks.{}", format_id(profile))
}

/// The titles of `[[address, title]]` by address.
fn titles(pages: &str) -> Option<BTreeMap<String, String>> {
    let pages = json::parse(pages).ok()?;
    let titles = pages.as_array()?.iter().map(|page| {
        let [url, title] = page.as_array()? else {
            return None;
        };
        Some((url.as_str()?.to_owned(), title.as_str()?.to_owned()))
    });
    titles.collect()
}

/// What makes the search hold `next` once it holds `kept`: the links to add or title again, and those to remove.
fn difference(
    kept: &BTreeMap<String, String>,
    next: BTreeMap<String, String>,
) -> (Vec<SearchItem>, Vec<String>) {
    let gone = kept.keys().filter(|url| !next.contains_key(*url));
    let gone = gone.cloned().collect();
    let new = (next.into_iter()).filter(|(url, title)| kept.get(url) != Some(title));
    let new = new.map(|(url, title)| SearchItem { url, title });
    (new.collect(), gone)
}

/// What the search holds, as `file` keeps it: none when the week is over, as nothing tells that the system lost it.
fn kept(file: &Path, week: i64) -> Option<String> {
    let kept = fs::read_to_string(file).ok()?;
    let (written, pages) = kept.split_once('\n')?;
    (written == week.to_string()).then(|| pages.to_owned())
}

fn keep(file: &Path, week: i64, pages: &str) -> io::Result<()> {
    fs::write(file, format!("{week}\n{pages}"))
}

/// Looks at the bookmarks of a profile that opened or changed them, from any thread.
pub(super) fn look(profile: Id) {
    back(move |app| app.index_bookmarks(profile));
}

/// The profile is gone.
pub(super) fn forget(profile: Id) {
    // Refused outside a package, where nothing was indexed.
    let _ = outside().clear_index(&group(profile), Box::new(|_| {}));
}

impl App {
    /// Soon brings the search up to date with the bookmarks of `profile`.
    pub fn index_bookmarks(&self, profile: Id) {
        let mut busy = self.spotlight.0.borrow_mut();
        if !busy.contains(&profile) {
            busy.push(profile);
            drop(busy);
            let index = move || back(move |app| app.send_bookmarks(profile));
            WindowApp::after(SETTLED, index).unwrap_or_else(Host::alert);
        }
    }

    fn send_bookmarks(&self, profile: Id) {
        if self.send_difference(profile).is_none() {
            self.spotlight.0.borrow_mut().retain(|&id| id != profile);
        }
    }

    /// Sends what changed since the search was last told; none when there is nothing to wait for.
    fn send_difference(&self, profile: Id) -> Option<()> {
        let opened = self.profiles.opened();
        let core = Rc::clone(opened.iter().find(|p| p.core.profile_id() == profile)?);
        let core = &core.core;
        let pages = String::from_utf8(core.handle(br#"{"action":"bookmarks.urls"}"#)).ok()?;
        let file = core.dir().join("spotlight");
        let week = now() / WEEK;
        let group = group(profile);
        let known = kept(&file, week);
        if known.as_ref() == Some(&pages) {
            return None;
        }
        let Some(known) = known.as_deref().and_then(titles) else {
            let done = move |done| ended(profile, done, &file, week, "[]");
            return outside().clear_index(&group, Box::new(done)).ok();
        };
        let (new, gone) = difference(&known, titles(&pages)?);
        let done = move |done| ended(profile, done, &file, week, &pages);
        outside().index(&group, new, gone, Box::new(done)).ok()
    }
}

/// The search holds `pages`. Then looks again, for what changed meanwhile; a failure waits for the next change.
fn ended(profile: Id, done: bool, file: &Path, week: i64, pages: &str) {
    let kept = done && keep(file, week, pages).is_ok();
    back(move |app| {
        if kept {
            app.send_bookmarks(profile);
        } else {
            app.spotlight.0.borrow_mut().retain(|&id| id != profile);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_sends_the_bookmarks_it_touched_alone() {
        let kept = titles(
            r#"[["https://a.example/","A"],["https://b.example/","B"],["https://c.example/","C"]]"#,
        );
        let next = titles(
            r#"[["https://a.example/","A"],["https://b.example/","Bee"],["https://d.example/",""]]"#,
        );
        let (new, gone) = difference(&kept.unwrap(), next.clone().unwrap());
        let item = |url: &str, title: &str| SearchItem {
            url: url.into(),
            title: title.into(),
        };
        assert_eq!(
            new,
            [
                item("https://b.example/", "Bee"),
                item("https://d.example/", "")
            ]
        );
        assert_eq!(gone, ["https://c.example/"]);
        let same = difference(&next.clone().unwrap(), next.unwrap());
        assert_eq!(same, (Vec::new(), Vec::new()));
        assert_eq!(titles(r#"[["https://a.example/""#), None);
    }

    #[test]
    fn what_the_search_holds_is_kept_a_week() {
        let file = std::env::temp_dir().join(format!("lilo-spotlight-{}", std::process::id()));
        assert_eq!(kept(&file, 3), None);
        keep(&file, 3, "[]").unwrap();
        assert_eq!(kept(&file, 3).as_deref(), Some("[]"));
        assert_eq!(kept(&file, 4), None);
        fs::remove_file(file).unwrap();
    }
}
