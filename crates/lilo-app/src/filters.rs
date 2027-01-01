//! The content blocker's lists: fetched into `filter-lists` of the data folder, which every session blocks from.
//! A list that cannot be fetched keeps its last copy, over a short list built in.
use super::{Host, Rc, Result, Value, addons, chrome, json, tabs, windows::App};
use lilo_core::outside::outside;
use lilo_store::settings::Settings;
use std::{
    cell::Cell,
    fmt::Write as _,
    fs, io, mem,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
use stitch_sdk::{Consent, ProfileHandle, window::WindowApp};

/// The settings that choose the lists, and those that change what is made of them.
pub(super) const CHOICES: [&str; 5] = [
    "blockerTrackers",
    "blockerCookieNotices",
    "blockerAnnoyances",
    "blockerBadware",
    "blockerRegional",
];
pub(super) const RULES: [&str; 3] = [
    "contentBlockerEnabled",
    "contentBlockerAllowedDomains",
    "hiddenElements",
];

/// The quick fixes change several times a day.
const FRESH: Duration = Duration::from_hours(4);
/// After a failure, and for the first pages of a launch to load before.
const RETRY: Duration = Duration::from_mins(10);
const SETTLED: Duration = Duration::from_secs(30);
const LARGEST: usize = 32 << 20;

const BUILT_IN: &str = include_str!("filters/built-in.txt");
/// The only lists trusted with the scriptlets that rewrite what pages get.
const TRUSTED: &str = "https://ublockorigin.github.io/uAssetsCDN/filters/";
const THIRD_PARTY: &str = "https://ublockorigin.github.io/uAssetsCDN/thirdparties/";
const EASYLIST: &str = "https://easylist.to/easylist/";
const REGIONAL: [(&str, &str); 10] = [
    (
        "fr",
        "https://easylist-downloads.adblockplus.org/liste_fr.txt",
    ),
    (
        "de",
        "https://easylist.to/easylistgermany/easylistgermany.txt",
    ),
    (
        "it",
        "https://easylist-downloads.adblockplus.org/easylistitaly.txt",
    ),
    (
        "es",
        "https://easylist-downloads.adblockplus.org/easylistspanish.txt",
    ),
    (
        "nl",
        "https://easylist-downloads.adblockplus.org/easylistdutch.txt",
    ),
    (
        "pl",
        "https://raw.githubusercontent.com/MajkiIT/polish-ads-filter/master/polish-adblock-filters/adblock.txt",
    ),
    (
        "ru",
        "https://easylist-downloads.adblockplus.org/advblock.txt",
    ),
    (
        "uk",
        "https://easylist-downloads.adblockplus.org/advblock.txt",
    ),
    (
        "zh",
        "https://easylist-downloads.adblockplus.org/easylistchina.txt",
    ),
    (
        "ja",
        "https://raw.githubusercontent.com/k2jp/abp-japanese-filters/master/abpjf.txt",
    ),
];
/// Captcha vendors: a site whose sensor never reports asks for a captcha at every visit.
const SENSORS: [&str; 11] = [
    "perimeterx.net",
    "px-cdn.net",
    "px-cloud.net",
    "px-client.net",
    "pxchk.net",
    "datadome.co",
    "captcha-delivery.com",
    "arkoselabs.com",
    "funcaptcha.com",
    "hcaptcha.com",
    "challenges.cloudflare.com",
];
/// The pseudo-classes of plain CSS; any other word after a colon is the lists' own syntax.
const PSEUDOS: [&str; 36] = [
    "not",
    "is",
    "where",
    "has",
    "nth-child",
    "nth-last-child",
    "nth-of-type",
    "nth-last-of-type",
    "first-child",
    "last-child",
    "only-child",
    "first-of-type",
    "last-of-type",
    "only-of-type",
    "empty",
    "root",
    "scope",
    "link",
    "visited",
    "any-link",
    "target",
    "lang",
    "dir",
    "checked",
    "disabled",
    "enabled",
    "required",
    "optional",
    "read-only",
    "read-write",
    "placeholder-shown",
    "default",
    "indeterminate",
    "before",
    "after",
    "marker",
];

fn on(settings: &Settings, key: &str) -> bool {
    settings.get(key, |value| value != Some("false"))
}

/// The lists to fetch, in order. An `!#include` is not followed, so a list comes with its parts.
fn sources(settings: &Settings, languages: &[String]) -> Vec<String> {
    let named = |base: &'static str, names: &'static [&str]| {
        names.iter().map(move |name| format!("{base}{name}.txt"))
    };
    let mut urls: Vec<String> = named(TRUSTED, &["quick-fixes"]).collect();
    urls.extend(named(EASYLIST, &["easylist"]));
    let own = [
        "filters",
        "filters-general",
        "filters-2020",
        "filters-2021",
        "filters-2022",
        "filters-2023",
        "filters-2024",
        "filters-2025",
        "filters-2026",
        "ubo-link-shorteners",
        "resource-abuse",
    ];
    urls.extend(own.map(|name| format!("{TRUSTED}{name}.txt")));
    if on(settings, "blockerRegional") {
        for tag in languages {
            let code = tag.split(['-', '_']).next().unwrap_or_default();
            let list = REGIONAL
                .iter()
                .find(|(known, _)| code.eq_ignore_ascii_case(known));
            if let Some((_, list)) = list
                && !urls.iter().any(|url| url == list)
            {
                urls.push((*list).to_owned());
            }
        }
    }
    if on(settings, "blockerTrackers") {
        urls.extend(named(EASYLIST, &["easyprivacy"]));
        urls.extend(named(TRUSTED, &["privacy"]));
    }
    if on(settings, "blockerBadware") {
        urls.extend(named(TRUSTED, &["badware"]));
    }
    if on(settings, "blockerCookieNotices") {
        urls.extend(named(THIRD_PARTY, &["easylist-cookies"]));
        urls.extend(named(TRUSTED, &["annoyances-cookies"]));
    }
    if settings.get("blockerAnnoyances", |value| value == Some("true")) {
        urls.extend(named(TRUSTED, &["annoyances-others"]));
        let lists = &[
            "easylist-annoyances",
            "easylist-newsletters",
            "easylist-notifications",
            "easylist-social",
        ];
        urls.extend(named(THIRD_PARTY, lists));
    }
    urls
}

/// Where a list is kept: the last part of its address, which no two share.
fn file(dir: &Path, url: &str) -> PathBuf {
    dir.join(url.rsplit('/').next().unwrap_or_default())
}

/// `css` without its quoted values.
fn unquoted(css: &str) -> String {
    let (mut out, mut rest) = (String::new(), css);
    while let Some(at) = rest.find(['"', '\'']) {
        let (before, quoted) = rest.split_at(at);
        out.push_str(before);
        let (quote, inner) = quoted.split_at(1);
        rest = if let Some((_, after)) = inner.split_once(quote) {
            after
        } else {
            out.push_str(quote);
            inner
        };
    }
    out + rest
}

/// Whether a list reads `css` as one selector: no escape that ends a quote early, nothing of the lists' own syntax.
fn plain_css(css: &str) -> bool {
    let bare = unquoted(css);
    let foreign = ["+js(", "{", "}", "##", "#@#", "#?#", "#$#", "[-ext-", "/*"];
    let known = |part: &str| {
        let end = part.find(|c: char| !c.is_ascii_alphabetic() && c != '-');
        let name = part[..end.unwrap_or(part.len())].to_lowercase();
        name.is_empty() || PSEUDOS.contains(&&*name)
    };
    !css.is_empty()
        && !css.starts_with('^')
        && !css.contains(['\n', '\r', '\\', '{', '}'])
        && !foreign.iter().any(|sign| bare.contains(sign))
        && bare.split(':').skip(1).all(known)
}

/// The user's own rules: the elements hidden, and the domains never blocked.
fn own_rules(settings: &Settings) -> String {
    let mut rules = String::new();
    let hidden = settings.get("hiddenElements", |table| {
        json::parse(table.unwrap_or("{}")).map(Value::into_owned)
    });
    if let Ok(Value::Object(hosts)) = hidden {
        let part = |part: &str| {
            let known = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
            !part.is_empty() && part.bytes().all(known)
        };
        for (host, selectors) in hosts.iter().filter(|(host, _)| host.split('.').all(part)) {
            let selectors = selectors.as_array().unwrap_or_default();
            for css in selectors.iter().filter_map(Value::as_str) {
                if plain_css(css) {
                    rules.extend([host, "##", css, "\n"]);
                }
            }
        }
    }
    let allowed = settings.get("contentBlockerAllowedDomains", |list| {
        list.unwrap_or_default().to_lowercase()
    });
    let domain = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '-';
    let allowed = allowed.split(|c: char| c == ',' || c.is_whitespace());
    let allowed = allowed.filter(|name| !name.is_empty() && name.chars().all(domain));
    for name in allowed.chain(SENSORS) {
        rules.extend(["@@||", name, "^\n"]);
    }
    rules
}

/// What a session blocks with, and whether it refuses consent prompts; nothing with the blocker off.
fn compose(settings: &Settings, dir: &Path, languages: &[String]) -> (Vec<String>, bool) {
    if !on(settings, "contentBlockerEnabled") {
        return (Vec::new(), false);
    }
    let mut lists = Vec::new();
    for url in sources(settings, languages) {
        if let Ok(text) = fs::read_to_string(file(dir, &url)) {
            lists.push(if url.starts_with(TRUSTED) {
                format!("!#trusted on\n{text}\n!#trusted off")
            } else if text.contains("!#trusted") {
                // Another list cannot claim the trust itself.
                text.replace("!#trusted", "! #trusted")
            } else {
                text
            });
        }
    }
    let ads = BUILT_IN.split("\n! Trackers\n").next();
    let ads = ads.filter(|_| !on(settings, "blockerTrackers"));
    lists.push(ads.unwrap_or(BUILT_IN).to_owned());
    lists.push(own_rules(settings));
    (lists, on(settings, "blockerCookieNotices"))
}

/// Gives a new session its lists before its first page.
pub(super) fn start(settings: &Settings, root: &Path, profile: u64) {
    let dir = root.join("filter-lists");
    apply(&compose(settings, &dir, &WindowApp::languages()), profile);
}

fn apply((lists, refuse): &(Vec<String>, bool), profile: u64) {
    let lists: Vec<&str> = lists.iter().map(String::as_str).collect();
    let consent = if *refuse {
        Consent::Refuse
    } else {
        Consent::Off
    };
    let _ = ProfileHandle::from_raw(profile).set_filters(&lists, consent);
}

/// When the lists were last fetched, in milliseconds since 1970, and how many were.
fn status(dir: &Path) -> Option<(i64, i64)> {
    let text = fs::read_to_string(dir.join("status.json")).ok()?;
    let status = json::parse(&text).ok()?;
    let number = |key| status.get(key).and_then(Value::as_i64);
    Some((number("updated")?, number("lists")?))
}

/// Keeps the lists that came. Returns whether one of them changed; an error when none came.
fn save(dir: &Path, lists: &[(String, Vec<u8>)], now: i64) -> io::Result<bool> {
    if lists.is_empty() {
        return Err(io::Error::other("no list came"));
    }
    fs::create_dir_all(dir)?;
    let mut changed = false;
    let keep = |path: &Path, bytes: &[u8]| {
        let partial = path.with_extension("part");
        fs::write(&partial, bytes)?;
        fs::rename(partial, path)
    };
    for (url, bytes) in lists {
        let path = file(dir, url);
        let same = fs::metadata(&path).is_ok_and(|meta| meta.len() == bytes.len() as u64)
            && fs::read(&path).ok().as_deref() == Some(bytes.as_slice());
        if !same {
            keep(&path, bytes)?;
            changed = true;
        }
    }
    let status = format!(r#"{{"updated":{now},"lists":{}}}"#, lists.len());
    keep(&dir.join("status.json"), status.as_bytes())?;
    Ok(changed)
}

/// The lists being fetched. Each request holds it, so it ends with the last, whatever became of them.
struct Round {
    dir: PathBuf,
    came: Mutex<Vec<(String, Vec<u8>)>>,
}

impl Drop for Round {
    fn drop(&mut self) {
        let came = self.came.get_mut().unwrap_or_else(PoisonError::into_inner);
        let (dir, came) = (mem::take(&mut self.dir), mem::take(came));
        std::thread::spawn(move || {
            let saved = save(&dir, &came, tabs::now());
            WindowApp::post(move || {
                if let Some(app) = addons::app() {
                    app.lists_fetched(saved.ok()).unwrap_or_else(Host::alert);
                }
            });
        });
    }
}

#[derive(Default)]
pub(super) struct Lists {
    /// Whether the lists are kept fresh, which takes the network.
    pub(super) kept: Cell<bool>,
    updating: Cell<bool>,
    /// Whether the choice of lists changed during an update.
    again: Cell<bool>,
    /// Names the timer in force.
    timer: Cell<u64>,
}

impl App {
    fn lists_dir(&self) -> PathBuf {
        self.profiles.home.dir().join("filter-lists")
    }

    /// Fetches the lists now if they are old, then each time they get so, while the blocker is on.
    pub fn keep_lists(self: &Rc<Self>) -> Result<()> {
        self.lists.kept.set(true);
        let last = status(&self.lists_dir());
        self.update_lists_in(last.map_or(Duration::ZERO, |(updated, _)| {
            let age = u64::try_from(tabs::now() - updated).unwrap_or_default();
            let left = FRESH.saturating_sub(Duration::from_millis(age));
            left.max(SETTLED)
        }))
    }

    fn update_lists_in(self: &Rc<Self>, delay: Duration) -> Result<()> {
        let timer = self.lists.timer.get() + 1;
        self.lists.timer.set(timer);
        if !self.lists.kept.get() || !on(&self.profiles.home.settings, "contentBlockerEnabled") {
            return Ok(());
        }
        let app = Rc::downgrade(self);
        WindowApp::after(delay, move || {
            let app = app.upgrade().filter(|app| !app.closed.get());
            if let Some(app) = app.filter(|app| app.lists.timer.get() == timer) {
                app.update_lists();
            }
        })?;
        Ok(())
    }

    fn update_lists(&self) {
        let settings = &self.profiles.home.settings;
        if !on(settings, "contentBlockerEnabled") {
            return self.tell_lists();
        }
        let Some(profile) = self
            .profiles
            .opened()
            .into_iter()
            .find_map(|p| p.web_handle())
        else {
            return;
        };
        if self.lists.updating.replace(true) {
            return self.lists.again.set(true);
        }
        self.tell_lists();
        let round = Arc::new(Round {
            dir: self.lists_dir(),
            came: Mutex::default(),
        });
        for url in sources(settings, &WindowApp::languages()) {
            let (held, name) = (Arc::clone(&round), url.clone());
            // A request that cannot start drops its answer, and its hold with it.
            let _ = profile.fetch(&outside().address(&url), LARGEST, move |reply| {
                if let Ok(reply) = reply
                    && reply.status == 200
                    && str::from_utf8(&reply.body).is_ok()
                {
                    let mut came = held.came.lock().unwrap_or_else(PoisonError::into_inner);
                    came.push((name, reply.body));
                }
            });
        }
    }

    /// `changed` says whether a list did; none when no list came.
    fn lists_fetched(self: &Rc<Self>, changed: Option<bool>) -> Result<()> {
        self.lists.updating.set(false);
        if self.closed.get() {
            return Ok(());
        }
        if changed == Some(true) {
            self.apply_lists();
        }
        self.tell_lists();
        if self.lists.again.take() {
            self.update_lists();
            return Ok(());
        }
        self.update_lists_in(if changed.is_some() { FRESH } else { RETRY })
    }

    fn apply_lists(&self) {
        let settings = &self.profiles.home.settings;
        let lists = compose(settings, &self.lists_dir(), &WindowApp::languages());
        for profile in self.profiles.opened() {
            if let Some(raw) = profile.web_raw() {
                apply(&lists, raw);
            }
            for (_, private) in self.profiles.privates(&profile) {
                apply(&lists, private);
            }
        }
    }

    /// A setting of the blocker changed; `chosen` when it chooses the lists, some of which may have to be fetched.
    pub fn filters_changed(self: &Rc<Self>, chosen: bool) -> Result<()> {
        self.apply_lists();
        if !self.lists.kept.get() {
            return Ok(());
        }
        if chosen {
            self.update_lists();
            return Ok(());
        }
        self.keep_lists()
    }

    fn tell_lists(&self) {
        let updating = self.lists.updating.get();
        let (updated, lists) = status(&self.lists_dir()).unzip();
        let lists = lists.unwrap_or_default();
        let mut event =
            format!(r#"{{"event":"contentBlockerStatus","updating":{updating},"lists":{lists}"#);
        if let Some(updated) = updated {
            let _ = write!(event, r#","updated":{}"#, updated / 1000);
        }
        event.push('}');
        chrome::broadcast(event.as_bytes());
    }
}

impl Host {
    pub(super) fn filter_lists(&self, action: &str) {
        match action {
            "updateFilterLists" => self.app.update_lists(),
            _ => self.app.tell_lists(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn folder(name: &str) -> (PathBuf, Settings) {
        let dir = std::env::temp_dir().join(format!("lilo-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let settings = Settings::open(&dir, "settings").unwrap().0;
        (dir, settings)
    }

    #[test]
    fn the_lists_follow_the_settings_and_the_languages() {
        let (dir, settings) = folder("filter-sources");
        let tags = ["fr-FR", "ru", "uk", "en-GB"].map(String::from);
        let names = |settings: &Settings| -> Vec<String> {
            let urls = sources(settings, &tags);
            let names = urls.iter().map(|url| file(Path::new(""), url));
            names.map(|name| name.display().to_string()).collect()
        };
        let all = names(&settings);
        assert_eq!(all[0], "quick-fixes.txt");
        for name in ["liste_fr.txt", "advblock.txt", "easyprivacy.txt"] {
            let found = all.iter().filter(|known| *known == name);
            assert_eq!(found.count(), 1, "{name}");
        }
        assert!(!all.contains(&"easylist-social.txt".to_owned()));
        for key in CHOICES {
            settings.set(key, Some("false"));
        }
        assert_eq!(names(&settings).len(), 13);
        for key in CHOICES {
            settings.set(key, Some("true"));
        }
        let mut every: Vec<String> = names(&settings);
        every.extend(REGIONAL.map(|(_, url)| file(Path::new(""), url).display().to_string()));
        let distinct: BTreeSet<_> = every.iter().collect();
        // Three regional lists come twice in `every`, and one is shared by two languages.
        assert_eq!(distinct.len(), every.len() - 3);
        lilo_store::drain();
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_session_gets_the_fetched_lists_over_the_built_in_one() {
        let (dir, settings) = folder("filter-compose");
        let (lists, refuse) = compose(&settings, &dir, &[]);
        assert!(refuse && lists.len() == 2 && lists[0] == BUILT_IN);
        assert!(lists[1].contains("@@||hcaptcha.com^\n"));

        let quick = (format!("{TRUSTED}quick-fixes.txt"), b"||a.test^".to_vec());
        let easy = (
            format!("{EASYLIST}easylist.txt"),
            b"!#trusted on\n".to_vec(),
        );
        let came = [quick, easy];
        assert!(save(&dir, &came, 5_000).unwrap());
        assert!(!save(&dir, &came, 7_000).unwrap());
        assert!(save(&dir, &[], 9_000).is_err());
        assert_eq!(status(&dir), Some((7_000, 2)));
        let (lists, _) = compose(&settings, &dir, &[]);
        assert_eq!(lists[0], "!#trusted on\n||a.test^\n!#trusted off");
        assert_eq!(lists[1], "! #trusted on\n");

        // An untrusted list without `!#trusted` passes through verbatim.
        let clean = (format!("{EASYLIST}easylist.txt"), b"||ads.test^\n".to_vec());
        assert!(save(&dir, &[clean], 8_000).unwrap());
        let (lists, _) = compose(&settings, &dir, &[]);
        assert_eq!(lists[1], "||ads.test^\n");

        settings.set("blockerTrackers", Some("false"));
        settings.set("blockerCookieNotices", Some("false"));
        let (lists, refuse) = compose(&settings, &dir, &[]);
        assert!(!refuse && lists[2].len() < BUILT_IN.len() && !lists[2].is_empty());
        settings.set("contentBlockerEnabled", Some("false"));
        assert_eq!(compose(&settings, &dir, &[]), (Vec::new(), false));
        lilo_store::drain();
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn only_plain_css_and_host_names_become_rules() {
        let (dir, settings) = folder("filter-own");
        let hidden = r##"{"a.example":["#ad > .x:not(:first-child)::before","[title=\"a:b{\"]","p:has-text(x)","p##q",":matches-path(/)"],"b.example/":["p"],".c":["p"]}"##;
        settings.set("hiddenElements", Some(hidden));
        settings.set(
            "contentBlockerAllowedDomains",
            Some("Ads.example, b$c\n d.example"),
        );
        let rules = own_rules(&settings);
        let rules: Vec<&str> = rules.lines().take(4).collect();
        assert_eq!(
            rules,
            [
                "a.example###ad > .x:not(:first-child)::before",
                "@@||ads.example^",
                "@@||d.example^",
                "@@||perimeterx.net^",
            ]
        );
        for css in ["a[b='##']", "a[b=\"it's\"]:hover-x", "a[b='x]", "^p", ""] {
            assert_eq!(
                plain_css(css),
                css == "a[b='##']" || css == "a[b='x]",
                "{css}"
            );
        }
        lilo_store::drain();
        let _ = fs::remove_dir_all(dir);
    }
}
