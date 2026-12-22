//! The browsers a home folder holds, and what each of their profiles has to import. Files are looked at, not read, but
//! for the lists of profiles.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use stitch_sdk::json::{self, Value};

use super::session;

/// Each browser's id, name, app, and data folder under `Application Support`.
const CHROMIUM: [(&str, &str, &str, &str); 9] = [
    ("chrome", "Chrome", "Google Chrome", "Google/Chrome"),
    ("arc", "Arc", "Arc", "Arc/User Data"),
    (
        "brave",
        "Brave",
        "Brave Browser",
        "BraveSoftware/Brave-Browser",
    ),
    ("edge", "Edge", "Microsoft Edge", "Microsoft Edge"),
    ("vivaldi", "Vivaldi", "Vivaldi", "Vivaldi"),
    ("dia", "Dia", "Dia", "Dia/User Data"),
    ("comet", "Comet", "Comet", "Comet"),
    ("opera", "Opera", "Opera", "com.operasoftware.Opera"),
    ("chromium", "Chromium", "Chromium", "Chromium"),
];
const FIREFOX: [(&str, &str, &str, &str); 2] = [
    ("firefox", "Firefox", "Firefox", "Firefox"),
    ("zen", "Zen", "Zen", "zen"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub id: &'static str,
    pub name: &'static str,
    /// `chromium`, `firefox` or `safari`: the action of its reader.
    pub family: &'static str,
    /// macOS refuses its folder: Full Disk Access opens it.
    pub locked: bool,
    pub profiles: Vec<Profile>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub dir: PathBuf,
    /// `bookmarks`, `tabs`, `history` or `cookies`, and `extensions` from who fills them in.
    pub kinds: Vec<&'static str>,
    /// Its extensions, by id and name, which `scan` leaves to who can read a manifest.
    pub extensions: Vec<(String, String)>,
}

fn denied(path: &Path) -> bool {
    File::open(path).is_err_and(|error| error.kind() == io::ErrorKind::PermissionDenied)
}

/// The importable browsers of `home`, whose app one of `apps` holds: a folder an uninstalled one left is not offered.
pub fn scan(home: &Path, apps: &[&Path]) -> Vec<Source> {
    let support = home.join("Library/Application Support");
    let installed = |app: &str| {
        apps.iter()
            .any(|folder| folder.join(format!("{app}.app")).exists())
    };
    let mut sources = Vec::new();
    let mut offer = |id, name, family, locked, profiles: Vec<Profile>| {
        if locked || !profiles.is_empty() {
            sources.push(Source {
                id,
                name,
                family,
                locked,
                profiles,
            });
        }
    };
    for (id, name, _, folder) in CHROMIUM.into_iter().filter(|known| installed(known.2)) {
        let root = support.join(folder);
        let locked = denied(&root) || denied(&root.join("Local State"));
        let profiles = if locked {
            Vec::new()
        } else {
            chromium(&root, id == "arc")
        };
        offer(id, name, "chromium", locked, profiles);
    }
    let safari = home.join("Library/Safari");
    let locked = denied(&safari);
    if locked || safari.exists() {
        let mut kinds = vec!["bookmarks", "history", "cookies"];
        if safari.join("LastSession.plist").exists() {
            kinds.insert(1, "tabs");
        }
        let locked = locked || denied(&safari.join("Bookmarks.plist"));
        let profile = Profile {
            id: "safari".into(),
            name: "Safari".into(),
            dir: safari,
            kinds,
            extensions: Vec::new(),
        };
        offer("safari", "Safari", "safari", locked, vec![profile]);
    }
    for (id, name, _, folder) in FIREFOX.into_iter().filter(|known| installed(known.2)) {
        let root = support.join(folder);
        let locked = denied(&root) || denied(&root.join("profiles.ini"));
        let profiles = if locked { Vec::new() } else { firefox(&root) };
        offer(id, name, "firefox", locked, profiles);
    }
    sources
}

/// The folder of Arc's `StorableSidebar.json`, for one of its profiles.
pub fn arc_folder(profile: &Path) -> Option<&Path> {
    profile.parent()?.parent()
}

/// Safari's cookies, in its container on the versions that have one.
pub fn safari_cookies(home: &Path) -> PathBuf {
    const NAME: &str = "Library/Cookies/Cookies.binarycookies";
    let contained = home
        .join("Library/Containers/com.apple.Safari/Data")
        .join(NAME);
    if contained.exists() {
        contained
    } else {
        home.join(NAME)
    }
}

fn chromium(root: &Path, arc: bool) -> Vec<Profile> {
    let mut known: Vec<(String, String)> = Vec::new();
    if let Ok(state) = std::fs::read(root.join("Local State"))
        && let Ok(state) = json::parse(&state)
    {
        let cache = state.get("profile").and_then(|p| p.get("info_cache"));
        for (dir, info) in cache.and_then(Value::as_object).unwrap_or_default() {
            if let Some(name) = info.get("name").and_then(Value::as_str) {
                known.push((dir.to_string(), name.to_owned()));
            }
        }
    }
    // Without a list, the folders Chromium names its profiles; Opera keeps its only one at the root.
    if known.is_empty() {
        for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
            let dir = entry.file_name().to_string_lossy().into_owned();
            if dir == "Default" || dir.starts_with("Profile ") {
                known.push((dir, "Default".into()));
            }
        }
    }
    if known.is_empty() {
        known.push((String::new(), "Default".into()));
    }
    known.sort();
    let mut profiles = Vec::new();
    for (id, name) in known {
        let dir = root.join(&id);
        // Arc's open tabs are its sidebar, not its session.
        let tabs = if arc {
            arc_folder(&dir).is_some_and(|dir| dir.join("StorableSidebar.json").exists())
        } else {
            session::file(&dir).is_some()
        };
        let mut kinds = Vec::new();
        for (kind, there) in [
            ("bookmarks", dir.join("Bookmarks").exists()),
            ("tabs", tabs),
            ("history", dir.join("History").exists()),
            (
                "cookies",
                dir.join("Network/Cookies").exists() || dir.join("Cookies").exists(),
            ),
        ] {
            if there {
                kinds.push(kind);
            }
        }
        if !kinds.is_empty() {
            profiles.push(Profile {
                id: if id.is_empty() { "Default".into() } else { id },
                name,
                dir,
                kinds,
                extensions: Vec::new(),
            });
        }
    }
    profiles
}

/// The ids of the extensions a Chromium profile shows in its toolbar, in their order there.
pub fn pinned(profile: &Path) -> Vec<String> {
    let preferences = std::fs::read(profile.join("Preferences")).unwrap_or_default();
    let preferences = json::parse(&preferences).unwrap_or(Value::Null);
    let pinned = preferences
        .get("extensions")
        .and_then(|e| e.get("pinned_extensions"));
    let pinned = pinned.and_then(Value::as_array).unwrap_or_default().iter();
    pinned
        .filter_map(|id| id.as_str().map(str::to_owned))
        .collect()
}

fn firefox(root: &Path) -> Vec<Profile> {
    let ini = std::fs::read(root.join("profiles.ini")).unwrap_or_default();
    let ini = String::from_utf8_lossy(&ini);
    let mut profiles = Vec::new();
    for section in ini
        .split("\n[")
        .filter(|s| s.trim_start_matches('[').starts_with("Profile"))
    {
        let value = |key| {
            let mut pairs = section.lines().filter_map(|line| line.split_once('='));
            pairs.find(|pair| pair.0 == key).map(|pair| pair.1)
        };
        // An absolute path replaces the root it is joined to.
        let Some(dir) = value("Path").map(|path| root.join(path)) else {
            continue;
        };
        let session = [
            "sessionstore-backups/recovery.jsonlz4",
            "sessionstore.jsonlz4",
        ];
        let places = dir.join("places.sqlite").exists();
        let mut kinds = Vec::new();
        for (kind, there) in [
            ("bookmarks", places),
            ("tabs", session.iter().any(|name| dir.join(name).exists())),
            ("history", places),
            ("cookies", dir.join("cookies.sqlite").exists()),
        ] {
            if there {
                kinds.push(kind);
            }
        }
        let id = dir.file_name().unwrap_or_default().to_string_lossy();
        if !kinds.is_empty() {
            profiles.push(Profile {
                name: value("Name").unwrap_or(&id).to_owned(),
                id: id.into_owned(),
                dir,
                kinds,
                extensions: Vec::new(),
            });
        }
    }
    profiles
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::tests::Folder;

    fn write(home: &Path, files: &[(&str, &str)]) {
        for (path, contents) in files {
            let path = home.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, contents).unwrap();
        }
    }

    /// `id/profile id/name: kinds` of each profile.
    fn listed(sources: &[Source]) -> Vec<String> {
        let mut all = Vec::new();
        for source in sources {
            for profile in &source.profiles {
                let kinds = profile.kinds.join(" ");
                all.push(format!(
                    "{}/{}/{}: {kinds}",
                    source.id, profile.id, profile.name
                ));
            }
        }
        all
    }

    #[test]
    fn installed_browsers_offer_what_each_profile_has() {
        const SUPPORT: &str = "Library/Application Support";
        let folder = Folder::new("scan");
        let home = &folder.0;
        let apps = home.join("Applications");
        for app in ["Google Chrome", "Arc", "Opera", "Firefox", "Zen"] {
            std::fs::create_dir_all(apps.join(format!("{app}.app"))).unwrap();
        }
        let under = |path: &str| format!("{SUPPORT}/{path}");
        write(
            home,
            &[
                (
                    &under("Google/Chrome/Local State"),
                    r#"{"profile":{"info_cache":{"Profile 1":{"name":"Work"},"Default":{"name":"Me"},"Gone":{"name":"Old"}}}}"#,
                ),
                (&under("Google/Chrome/Default/Bookmarks"), ""),
                (&under("Google/Chrome/Default/History"), ""),
                (&under("Google/Chrome/Default/Cookies"), ""),
                (&under("Google/Chrome/Profile 1/Sessions/Session_1"), ""),
                (&under("Google/Chrome/Profile 1/Network/Cookies"), ""),
                (&under("Arc/StorableSidebar.json"), ""),
                (&under("Arc/User Data/Default/Current Session"), ""),
                (&under("com.operasoftware.Opera/Bookmarks"), ""),
                // Not installed.
                (&under("Vivaldi/Default/Bookmarks"), ""),
                (
                    &under("Firefox/profiles.ini"),
                    "[Install4F96]\nDefault=Profiles/a.main\n\n[Profile1]\nName=main\nIsRelative=1\nPath=Profiles/a.main\n\n[Profile0]\nName=empty\nPath=Profiles/b.empty\n\n[General]\nVersion=2\n",
                ),
                (&under("Firefox/Profiles/a.main/places.sqlite"), ""),
                (&under("Firefox/Profiles/a.main/cookies.sqlite"), ""),
                (&under("zen/profiles.ini"), "[Profile0]\r\nPath=z.zen\r\n"),
                (&under("zen/z.zen/sessionstore.jsonlz4"), ""),
                ("Library/Safari/LastSession.plist", ""),
            ],
        );
        let sources = scan(home, &[&apps]);
        assert_eq!(
            listed(&sources),
            [
                "chrome/Default/Me: bookmarks history cookies",
                "chrome/Profile 1/Work: tabs cookies",
                "arc/Default/Default: tabs",
                "opera/Default/Default: bookmarks",
                "safari/safari/Safari: bookmarks tabs history cookies",
                "firefox/a.main/main: bookmarks history cookies",
                "zen/z.zen/z.zen: tabs",
            ]
        );
        assert!(sources.iter().all(|source| !source.locked));
        let chrome = &sources[0].profiles;
        write(
            &chrome[0].dir,
            &[(
                "Preferences",
                r#"{"extensions":{"pinned_extensions":["b","a"]}}"#,
            )],
        );
        assert_eq!(pinned(&chrome[0].dir), ["b", "a"]);
        assert!(pinned(&chrome[1].dir).is_empty());
        assert_eq!(scan(&home.join("nobody"), &[&apps]), []);
        assert_eq!(
            safari_cookies(home),
            home.join("Library/Cookies/Cookies.binarycookies")
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_the_system_refuses_is_offered_locked() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = Folder::new("scan-locked");
        let safari = folder.0.join("Library/Safari");
        write(&folder.0, &[("Library/Safari/Bookmarks.plist", "")]);
        let mode = |mode| {
            std::fs::set_permissions(&safari, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        mode(0o000);
        let sources = scan(&folder.0, &[]);
        mode(0o700);
        assert!(sources.len() == 1 && sources[0].locked);
    }
}
