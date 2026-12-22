//! What an extension's folder says of it, and the review that asks before it is installed.
use super::{Path, Result, Value, json, list, object, string};
use crate::words::say;
use lilo_core::outside::outside;
use lilo_store::import::base64;
use stitch_sdk::window::{ALT, CONTROL, META, SHIFT, Shortcut};

const MAX_FILE: u64 = 4 * 1024 * 1024;
/// `NSEvent.ModifierFlags`, as the interface and the records write modifiers.
const FLAGS: [(u8, u32); 4] = [
    (SHIFT, 1 << 17),
    (CONTROL, 1 << 18),
    (ALT, 1 << 19),
    (META, 1 << 20),
];
pub(super) const EVERY_SITE: [&str; 5] = [
    "<all_urls>",
    "*://*/*",
    "https://*/*",
    "http://*/*",
    "*://*",
];
/// Permissions Chrome installs without a warning.
const SILENT: [&str; 13] = [
    "activeTab",
    "alarms",
    "contextMenus",
    "storage",
    "unlimitedStorage",
    "scripting",
    "sidePanel",
    "offscreen",
    "idle",
    "power",
    "menus",
    "declarativeNetRequestWithHostAccess",
    "webRequestBlocking",
];
const WARNINGS: [(&str, &str); 20] = [
    ("tabs", "See the list and content of your open tabs"),
    ("history", "Read and erase your browsing history"),
    ("webNavigation", "Read your browsing history"),
    ("bookmarks", "Read and change your bookmarks"),
    ("downloads", "Manage your downloads"),
    (
        "cookies",
        "Read and change cookies for the sites it can access",
    ),
    ("management", "Manage your other extensions"),
    (
        "nativeMessaging",
        "Communicate with cooperating native apps on your Mac",
    ),
    ("webRequest", "Observe and modify your network requests"),
    ("declarativeNetRequest", "Block content on any page"),
    ("proxy", "Control the browser's proxy settings"),
    ("privacy", "Change your privacy-related settings"),
    ("geolocation", "Detect your physical location"),
    ("clipboardRead", "Read data you copy to the clipboard"),
    ("clipboardWrite", "Modify data you copy and paste"),
    ("notifications", "Show you desktop notifications"),
    (
        "identity",
        "Sign you in to a third-party service on its behalf",
    ),
    (
        "topSites",
        "Read a list of your most frequently visited websites",
    ),
    ("tabGroups", "View and manage your tab groups"),
    ("debugger", "Access the page debugger backend"),
];

#[derive(Debug)]
pub(super) struct Command {
    pub id: String,
    pub title: String,
    pub key: String,
    /// As the records keep them.
    pub modifiers: u32,
}

impl Command {
    pub fn shortcut(key: &str, modifiers: u32) -> Option<Shortcut> {
        let held = FLAGS.iter().filter(|(_, flag)| modifiers & flag != 0);
        (!key.is_empty()).then(|| Shortcut {
            key: key.to_owned(),
            modifiers: held.fold(0, |all, (modifier, _)| all | modifier),
            page_first: false,
        })
    }
}

#[derive(Debug, Default)]
#[expect(clippy::struct_excessive_bools, reason = "each is a fact of the file")]
pub(super) struct Manifest {
    pub name: String,
    pub version: String,
    pub description: String,
    /// The toolbar button's title.
    pub title: String,
    pub action: bool,
    pub popup: Option<String>,
    pub options: Option<String>,
    pub background: bool,
    pub content_scripts: bool,
    /// Whether the store's own service has its updates.
    pub from_store: bool,
    /// Whether it may run in private spaces at all.
    pub private: bool,
    pub permissions: Vec<String>,
    /// The hosts it asks for itself, then those its scripts and messages reach.
    pub hosts: Vec<String>,
    asked_hosts: usize,
    pub commands: Vec<Command>,
    pub keyword: String,
    pub icon: String,
    /// Its client at Google, and the scopes it signs in for.
    pub oauth: (String, Vec<String>),
}

/// A file of the extension; none for one outside its folder.
pub(super) fn read(dir: &Path, file: &str) -> Option<Vec<u8>> {
    let dir = dir.canonicalize().ok()?;
    let path = dir.join(file.trim_start_matches('/')).canonicalize().ok()?;
    let fits = path.metadata().is_ok_and(|file| file.len() <= MAX_FILE);
    (fits && path.starts_with(dir))
        .then(|| std::fs::read(path).ok())
        .flatten()
}

/// The icon nearest 32 points of a path, or of paths by size, as a data URL.
pub(super) fn icon(dir: &Path, icons: &Value<'_>) -> Option<String> {
    let sized = |icons: &[(std::borrow::Cow<'_, str>, Value<'_>)]| {
        let sizes = icons
            .iter()
            .filter_map(|(size, file)| Some((size.parse::<i32>().ok()?, file.as_str()?)));
        let nearest = sizes.min_by_key(|(size, _)| (size - 32).abs());
        nearest.map(|(_, file)| file.to_owned())
    };
    let file = match icons {
        Value::Object(icons) => sized(icons)?,
        icons => icons.as_str()?.to_owned(),
    };
    let extension = file.rsplit('.').next().unwrap_or_default().to_lowercase();
    let kind = match extension.as_str() {
        "svg" => "svg+xml",
        "jpg" | "jpeg" => "jpeg",
        "webp" => "webp",
        _ => "png",
    };
    let mut url = format!("data:image/{kind};base64,").into_bytes();
    base64(&mut url, &read(dir, &file)?);
    String::from_utf8(url).ok()
}

pub(super) fn strings(value: Option<&Value<'_>>) -> Vec<String> {
    let values = value.and_then(Value::as_array).unwrap_or_default().iter();
    let texts = values.filter_map(Value::as_str);
    texts.map(str::to_owned).collect()
}

/// A manifest's "Command+Shift+Y" as a key and its modifiers; on a Mac, Ctrl means Command.
fn suggested(keys: &str) -> (String, u32) {
    let mut key = String::new();
    let mut modifiers = 0;
    for part in keys.split('+').map(str::trim) {
        let held = match part {
            "Ctrl" | "Command" => META,
            "MacCtrl" => CONTROL,
            "Alt" | "Option" => ALT,
            "Shift" => SHIFT,
            other => {
                key = match other {
                    "Comma" => ",".into(),
                    "Period" => ".".into(),
                    "Space" => " ".into(),
                    "Left" | "Right" | "Up" | "Down" => format!("Arrow{other}"),
                    _ if other.chars().count() == 1 => other.to_lowercase(),
                    _ => other.into(),
                };
                continue;
            }
        };
        let flag = FLAGS.iter().find(|(modifier, _)| *modifier == held);
        modifiers |= flag.map_or(0, |(_, flag)| *flag);
    }
    (key, modifiers)
}

impl Manifest {
    pub fn read(dir: &Path) -> Result<Self> {
        let bytes = read(dir, "manifest.json").ok_or("manifest.json is missing")?;
        let manifest = json::parse_with_comments(&bytes)?;
        if manifest.get("manifest_version") != Some(&Value::Int(3)) {
            return Err("manifest_version must be 3".into());
        }
        let locale = manifest.get("default_locale").and_then(Value::as_str);
        let known = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
        let messages = locale
            .filter(|locale| locale.chars().all(known))
            .and_then(|locale| read(dir, &format!("_locales/{locale}/messages.json")));
        let messages = messages
            .as_deref()
            .and_then(|text| json::parse_with_comments(text).ok());
        let resolve = |text: &str| -> String {
            let key = text
                .strip_prefix("__MSG_")
                .and_then(|text| text.strip_suffix("__"));
            let entries = messages.as_ref().and_then(Value::as_object);
            let message = key.zip(entries).and_then(|(key, entries)| {
                let found = entries
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case(key));
                found?.1.get("message")?.as_str()
            });
            message.unwrap_or(text).to_owned()
        };
        let text = |value: Option<&Value<'_>>| value.and_then(Value::as_str).map(resolve);
        let entry = |key: &str, field: &str| manifest.get(key).and_then(|value| value.get(field));
        let name = text(manifest.get("name")).ok_or("name is missing")?;
        let plain = name
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(75);
        let scripts = manifest.get("content_scripts").and_then(Value::as_array);
        let mut hosts = strings(manifest.get("host_permissions"));
        let asked_hosts = hosts.len();
        for script in scripts.unwrap_or_default() {
            hosts.extend(strings(script.get("matches")));
        }
        hosts.extend(strings(entry("externally_connectable", "matches")));
        let commands = manifest.get("commands").and_then(Value::as_object);
        let commands = commands.unwrap_or_default().iter().map(|(id, command)| {
            let keys = command.get("suggested_key");
            let keys = keys.and_then(|keys| keys.get("mac").or_else(|| keys.get("default")));
            let (key, modifiers) = suggested(keys.and_then(Value::as_str).unwrap_or_default());
            Command {
                id: id.to_string(),
                title: text(command.get("description")).unwrap_or_default(),
                key,
                modifiers,
            }
        });
        let icons = entry("action", "default_icon").or_else(|| manifest.get("icons"));
        let options = manifest.get("options_page");
        let service = manifest.get("update_url").and_then(Value::as_str);
        Ok(Self {
            name: plain.collect(),
            version: text(manifest.get("version")).ok_or("version is missing")?,
            description: text(manifest.get("description")).unwrap_or_default(),
            title: text(entry("action", "default_title")).unwrap_or_default(),
            action: manifest.get("action").is_some(),
            popup: text(entry("action", "default_popup")).filter(|popup| !popup.is_empty()),
            options: text(options.or_else(|| entry("options_ui", "page"))),
            background: manifest.get("background").is_some(),
            content_scripts: scripts.is_some_and(|scripts| !scripts.is_empty()),
            from_store: service.is_none_or(|url| {
                url.is_empty() || url.starts_with("https://clients2.google.com/service/update2/")
            }),
            oauth: (
                text(entry("oauth2", "client_id")).unwrap_or_default(),
                strings(entry("oauth2", "scopes")),
            ),
            private: manifest.get("incognito").and_then(Value::as_str) != Some("not_allowed"),
            permissions: strings(manifest.get("permissions")),
            hosts,
            asked_hosts,
            commands: commands.collect(),
            keyword: text(entry("omnibox", "keyword")).unwrap_or_default(),
            icon: icons.and_then(|icons| icon(dir, icons)).unwrap_or_default(),
        })
    }

    /// The fields of its row in the interface that only its folder decides.
    pub fn row(&self) -> Vec<(&'static str, Value<'static>)> {
        vec![
            ("name", string(&self.name)),
            ("version", string(&self.version)),
            ("description", string(&self.description)),
            ("hasPopup", Value::Bool(self.popup.is_some())),
            ("hasBackground", Value::Bool(self.background)),
            ("hasContentScripts", Value::Bool(self.content_scripts)),
            ("privateAccessNotAllowed", Value::Bool(!self.private)),
            ("actionLabel", string(&self.title)),
            ("permissions", list(&self.permissions)),
            ("hostPermissions", list(&self.hosts[..self.asked_hosts])),
            ("omniboxKeyword", string(&self.keyword)),
        ]
    }

    /// The keys of a command: what the user gave it, else what the manifest suggests.
    pub fn keys(&self, chosen: Option<&Value<'_>>) -> Vec<(&Command, String, u32)> {
        let keys = |command: &Command| match chosen.and_then(|chosen| chosen.get(&command.id)) {
            Some(own) => {
                let modifiers = own.get("modifiers").and_then(Value::as_i64);
                let key = own.get("key").and_then(Value::as_str).unwrap_or_default();
                let modifiers = modifiers.and_then(|n| u32::try_from(n).ok());
                (key.to_owned(), modifiers.unwrap_or_default())
            }
            None => (command.key.clone(), command.modifiers),
        };
        let commands = self.commands.iter().map(|command| {
            let (key, modifiers) = keys(command);
            (command, key, modifiers)
        });
        commands.collect()
    }

    pub fn command_rows(&self, chosen: Option<&Value<'_>>) -> Value<'static> {
        let rows = self
            .keys(chosen)
            .into_iter()
            .map(|(command, key, modifiers)| {
                object(vec![
                    ("id", string(&command.id)),
                    ("title", string(&command.title)),
                    ("key", string(&key)),
                    ("modifiers", Value::Number(modifiers.into())),
                ])
            });
        Value::Array(rows.collect())
    }
}

/// Asks the user whether to install an extension, with what it will be able to do.
pub(super) fn confirm_install(
    name: &str,
    permissions: &[String],
    hosts: &[String],
) -> Result<bool> {
    let warnings = warnings(permissions, hosts);
    let mut text = say(if warnings.is_empty() {
        "This extension requests no special permissions."
    } else {
        "This extension will be able to:"
    });
    for warning in warnings {
        text.push_str("\n- ");
        text.push_str(&warning);
    }
    let title = say("Install %@?").replace("%@", name);
    Ok(outside().confirm(&title, &text, &say("Install"), &say("Cancel"))?)
}

pub(super) fn warnings(permissions: &[String], hosts: &[String]) -> Vec<String> {
    let mut lines = Vec::new();
    if hosts.iter().any(|host| EVERY_SITE.contains(&host.as_str())) {
        lines.push(say(
            "Read and change all your data on all websites you visit",
        ));
    } else {
        let mut shown: Vec<&str> = Vec::new();
        for pattern in hosts {
            let host = pattern.split_once("://").map_or(&**pattern, |(_, rest)| {
                rest.split('/').next().unwrap_or(rest)
            });
            if !shown.contains(&host) {
                shown.push(host);
            }
        }
        let names = shown[..shown.len().min(6)].join(", ");
        if shown.len() > 6 {
            let line = say("Read and change your data on: %@ and %d more");
            let more = (shown.len() - 6).to_string();
            lines.push(line.replace("%d", &more).replace("%@", &names));
        } else if !shown.is_empty() {
            lines.push(say("Read and change your data on: %@").replace("%@", &names));
        }
    }
    let mut unknown = Vec::new();
    for permission in permissions {
        if let Some((_, warning)) = WARNINGS.iter().find(|(name, _)| name == permission) {
            lines.push(say(warning));
        } else if !SILENT.contains(&permission.as_str()) {
            unknown.push(permission.as_str());
        }
    }
    if !unknown.is_empty() {
        lines.push(say("Use other browser features: %@").replace("%@", &unknown.join(", ")));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggested_keys_read_as_the_records_keep_them() {
        assert_eq!(suggested("Ctrl+Shift+Y"), ("y".into(), 1 << 17 | 1 << 20));
        assert_eq!(suggested("MacCtrl+Period"), (".".into(), 1 << 18));
        assert_eq!(suggested("Alt+Left"), ("ArrowLeft".into(), 1 << 19));
        let shortcut = Command::shortcut("y", 1 << 17 | 1 << 20).unwrap();
        assert_eq!((&*shortcut.key, shortcut.modifiers), ("y", SHIFT | META));
        assert_eq!(Command::shortcut("", 1 << 20), None);
    }

    #[test]
    fn a_review_names_what_is_unusual() {
        crate::words::speak(Some("en"));
        let list = |texts: &[&str]| texts.iter().map(|&t| t.to_owned()).collect::<Vec<_>>();
        assert!(warnings(&list(&["storage", "activeTab"]), &[]).is_empty());
        let hosts = list(&["https://a.example/*", "*://a.example/x", "*://b.example/*"]);
        let lines = warnings(&list(&["tabs", "gcm"]), &hosts);
        assert_eq!(
            lines,
            [
                "Read and change your data on: a.example, b.example",
                "See the list and content of your open tabs",
                "Use other browser features: gcm",
            ]
        );
        let every = warnings(&[], &list(&["*://a.example/*", "<all_urls>"]));
        assert_eq!(every.len(), 1);
        assert!(every[0].contains("all websites"));
        for text in WARNINGS.iter().map(|(_, text)| text) {
            assert!(
                include_str!("../../../../lilo-ui/src/lib/i18n/locales/fr.json").contains(text)
            );
        }
    }
}
