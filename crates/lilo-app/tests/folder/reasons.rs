//! The differences a run of Lilo makes on purpose. Any other is a loss.
use super::census::{Census, Fields};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{SystemTime, UNIX_EPOCH},
};

/// What the check itself did, and what it had on screen.
#[derive(Default)]
pub struct Done {
    /// The addresses of its own pages.
    pub origins: Vec<String>,
    pub shown: BTreeSet<String>,
}

impl Done {
    fn owns(&self, url: Option<&String>) -> bool {
        url.is_some_and(|url| {
            self.origins
                .iter()
                .any(|origin| url.contains(origin.as_str()))
        })
    }
}

/// How many differences of a kind, by what differs, with why if it is expected.
pub type Differences = BTreeMap<(&'static str, String, Option<&'static str>), usize>;

const ARCHIVE_MAX: usize = lilo_store::tabs::ARCHIVE_PER_SPACE;

fn number(text: Option<&String>) -> Option<i64> {
    text?.parse().ok()
}

/// A name of the code's own. Another could hold something of the user's.
fn plain(name: &str) -> &str {
    let own = name.len() < 40 && name.bytes().all(|b| b.is_ascii_alphabetic());
    if own { name } else { "(name withheld)" }
}

/// Whether Lilo was closed before the check for longer than the space of `tab` keeps its tabs: it opens anew then.
fn anew(tab: &Fields, before: &Census) -> Option<&'static str> {
    let quit = before.rows("settings").get("lastQuitAt")?;
    let quit = quit["value"].parse::<f64>().ok()?;
    let delay = number(before.rows("spaces").get(&tab["space"])?.get("delay"))?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    let away = now.as_secs_f64() - quit;
    #[expect(clippy::cast_precision_loss, reason = "a few hours")]
    let long = delay > 0 && away > delay as f64 * 3600.;
    long.then_some("a saved tab is back on its home after its space's delay")
}

fn lost(
    kind: &str,
    key: &str,
    row: &Fields,
    before: &Census,
    after: &Census,
) -> Option<&'static str> {
    let archive = after.rows("archived tabs");
    match kind {
        "tabs" if archive.contains_key(key) => Some("archived after its space's delay"),
        "last viewed" if !after.rows("tabs").contains_key(key) => archive
            .contains_key(key)
            .then_some("archived after its space's delay"),
        "tab order" => {
            let tabs = row["tabs"].split(' ');
            let gone = |id: &str| archive.contains_key(id);
            tabs.into_iter()
                .all(gone)
                .then_some("every tab of the list was archived")
        }
        "archived tabs" => {
            let space = row.get("space");
            let full = archive.values().filter(|row| row.get("space") == space);
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            let now = i64::try_from(now.ok()?.as_millis()).ok()?;
            let old = now - lilo_store::tabs::ARCHIVE_MAX_AGE_MS;
            if number(row.get("at"))? < old {
                Some("archived over 30 days ago")
            } else {
                (full.count() >= ARCHIVE_MAX).then_some("the archive of a space keeps 200 tabs")
            }
        }
        "settings" if key == "lastQuitAt" => Some("says when Lilo quit"),
        "tab histories" if archive.contains_key(key) => {
            Some("archived after its space's delay, which keeps the page and not its history")
        }
        "tab histories" => {
            let tab = after.rows("tabs").get(key)?;
            let home = tab.contains_key("homeURL") && tab.get("homeURL") == tab.get("url");
            home.then(|| anew(tab, before))?
        }
        _ => None,
    }
}

fn gained(
    kind: &str,
    key: &str,
    row: &Fields,
    before: &Census,
    after: &Census,
    done: &Done,
) -> Option<&'static str> {
    let tab = after.rows("tabs").get(key).and_then(|tab| tab.get("url"));
    match kind {
        "tabs" if done.owns(row.get("url")) => Some("opened by the check"),
        "last viewed" | "tab histories" if done.owns(tab) => Some("opened by the check"),
        "history" if done.owns(Some(&key.to_owned())) => Some("opened by the check"),
        // An icon is kept by host: one of another local server serves the check's pages too.
        "site icons" if !done.origins.is_empty() && key.ends_with(" 127.0.0.1") => {
            Some("the check opens pages of this host")
        }
        "last viewed" | "tab histories" if done.shown.contains(key) => Some("shown by the check"),
        "tab order" => {
            let ours = |id: &str| {
                let tab = after.rows("tabs").get(id);
                done.owns(tab.and_then(|tab| tab.get("url")))
            };
            let all = row["tabs"].split(' ').all(ours);
            all.then_some("opened by the check")
        }
        "archived tabs" if before.rows("tabs").contains_key(key) => {
            Some("archived after its space's delay")
        }
        "settings" | "app state" => changed(kind, key, "value", None, row.get("value"), done),
        "site storage" => Some("made by the engine for a page or an extension that ran"),
        "extension data" => Some("written by an extension that ran"),
        "windows" => Some("the check opens a window"),
        _ => None,
    }
}

fn changed(
    kind: &str,
    key: &str,
    field: &str,
    from: Option<&String>,
    to: Option<&String>,
    done: &Done,
) -> Option<&'static str> {
    match (kind, field) {
        ("settings", _) => match key {
            "sessionCleanShutdown" => Some("says whether Lilo runs"),
            "lastQuitAt" => Some("says when Lilo quit"),
            "onboardingCompleted" if from.is_none() => Some("a folder in use needs no onboarding"),
            _ => None,
        },
        ("app state", _) => {
            let name = key.split(' ').nth(1)?;
            let last = [
                "lastActiveProfileId",
                "lastActiveSpaceId",
                "lastPersistentSpaceId",
            ];
            last.contains(&name)
                .then_some("the check goes through every space")
        }
        ("windows", _) => Some("the check goes through every space, in a window out of sight"),
        ("last viewed", _) if number(to) > number(from) => Some("shown by the check"),
        ("tab histories", _) if done.shown.contains(key) => Some("shown by the check"),
        ("tabs", "title" | "pageColor" | "faviconDominantColor")
            if done.shown.contains(key) && to.is_some_and(|to| !to.is_empty()) =>
        {
            Some("a page on screen names itself")
        }
        ("extension data", _) => Some("written by an extension that ran"),
        _ => None,
    }
}

/// Whether the list is the same but for the tabs archived and those of the check.
fn same_order(from: &str, to: &str, after: &Census, done: &Done) -> bool {
    let archived = after.rows("archived tabs");
    let tabs = after.rows("tabs");
    let left = from.split(' ').filter(|id| !archived.contains_key(*id));
    let ours = |id: &&str| !done.owns(tabs.get(*id).and_then(|tab| tab.get("url")));
    left.eq(to.split(' ').filter(ours))
}

pub fn compare(before: &Census, after: &Census, done: &Done) -> Differences {
    let mut found = Differences::new();
    for (&kind, rows) in &before.0 {
        let new = after.rows(kind);
        let mut add = |what: String, why| *found.entry((kind, what, why)).or_default() += 1;
        for (key, row) in rows {
            let Some(now) = new.get(key) else {
                let what = match kind {
                    "settings" => format!("lost {}", plain(key)),
                    _ => "lost".into(),
                };
                add(what, lost(kind, key, row, before, after));
                continue;
            };
            let fields: BTreeSet<_> = row.keys().chain(now.keys()).collect();
            for field in fields {
                let (from, to) = (row.get(field), now.get(field));
                if from == to {
                    continue;
                }
                let why = match (kind, field.as_str()) {
                    ("tab order", _) => {
                        let same = same_order(&row[field], &now[field], after, done);
                        same.then_some("less the archived tabs, with those of the check")
                    }
                    ("tabs", "url") => {
                        let home = to.is_some() && to == now.get("homeURL");
                        home.then(|| anew(row, before)).flatten()
                    }
                    ("tabs", "title") if now.get("url") != row.get("url") => anew(row, before),
                    _ => changed(kind, key, field, from, to, done),
                };
                let name = match kind {
                    "settings" => plain(key),
                    "app state" => plain(key.split(' ').nth(1).unwrap_or_default()),
                    _ => field,
                };
                add(format!("changed {name}"), why);
            }
        }
        for (key, row) in new.iter().filter(|(key, _)| !rows.contains_key(*key)) {
            let what = match kind {
                "settings" => format!("gained {}", plain(key)),
                _ => "gained".into(),
            };
            add(what, gained(kind, key, row, before, after, done));
        }
    }
    found
}

/// Whether a row lost and a field altered show, for every kind `census` holds.
pub fn catches(census: &Census) -> Result<(), String> {
    for (&kind, rows) in &census.0 {
        let Some((key, row)) = rows.iter().next_back() else {
            return Err(format!("the made-up folder holds no {kind}"));
        };
        let field = row.keys().next_back().expect("a row has fields");
        let mut without = census.clone();
        without.0.get_mut(kind).unwrap().remove(key);
        let mut altered = census.clone();
        let row = altered.0.get_mut(kind).unwrap().get_mut(key).unwrap();
        row.insert(field.clone(), "altered".into());
        for (after, what) in [(without, "a lost row"), (altered, "an altered field")] {
            let found = compare(census, &after, &Done::default());
            let expected = match kind {
                // Last places and windows follow what the check shows.
                "windows" | "app state" | "extension data" => what == "an altered field",
                _ => false,
            };
            if found.keys().all(|(_, _, why)| why.is_some()) != expected {
                return Err(format!("{what} of {kind} goes unseen"));
            }
        }
    }
    Ok(())
}
