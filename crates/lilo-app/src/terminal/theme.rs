//! Terminal colors: Lilo's own, the presets, and those of Ghostty, VS Code and iTerm2.
#![expect(clippy::unreadable_literal, reason = "colors are read as six digits")]
use super::tint;
use lilo_store::settings::Settings;
use lilo_terminal::Rgb;
use std::{
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};
use stitch_sdk::json::{self, Value};

/// What a theme sets. Lilo gives the rest from the background.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Theme {
    pub id: String,
    pub name: String,
    background: Option<Rgb>,
    foreground: Option<Rgb>,
    cursor: Option<Rgb>,
    selection: Option<Rgb>,
    palette: Vec<Rgb>,
}

/// Every color of a terminal.
#[derive(Clone, Debug, PartialEq)]
pub struct Colors {
    pub background: Rgb,
    pub foreground: Rgb,
    pub cursor: Rgb,
    pub selection: Rgb,
    pub palette: Vec<Rgb>,
}

/// How a terminal looks and what its Option keys do, as the settings have it.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub dark: bool,
    /// The color of the space it is in, when it has one.
    pub tint: Option<Rgb>,
    pub colors: Colors,
    pub font: String,
    pub size: i64,
    /// Which Option keys send Escape first: `left`, `right`, `both` or none.
    pub option: String,
    /// Bytes.
    pub scrollback: usize,
}

impl Look {
    pub fn read(settings: &Settings, home: &Path, dark: bool, tint: Option<Rgb>) -> Self {
        let number = |key, usual| {
            let value = settings.get(key, |value| value?.parse().ok());
            value.unwrap_or(usual)
        };
        let megabytes = number("terminalScrollbackMB", 10).clamp(1, 1000);
        Self {
            dark,
            tint,
            colors: chosen(settings, home, dark).colors(dark, tint),
            font: font(settings, home, dark),
            size: number("terminalFontSize", SIZE).clamp(8, 32),
            option: settings.get("terminalOptionAsMeta", |v| v.unwrap_or_default().to_owned()),
            scrollback: usize::try_from(megabytes).unwrap_or(10) * 1_000_000,
        }
    }
}

/// The font size to go back to.
pub const SIZE: i64 = 13;

const ACCENT: Rgb = hex(0x0058_65f2);

pub(super) const fn hex(value: u32) -> Rgb {
    let [_, r, g, b] = value.to_be_bytes();
    Rgb { r, g, b }
}

pub fn css(color: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b)
}

/// `#rrggbb`, with or without its sign.
pub fn color(text: &str) -> Option<Rgb> {
    let digits = text.strip_prefix('#').unwrap_or(text);
    (digits.len() == 6).then(|| u32::from_str_radix(digits, 16).ok().map(hex))?
}

pub(super) fn channels(color: Rgb) -> [f64; 3] {
    [color.r, color.g, color.b].map(f64::from)
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to a byte"
)]
pub(super) const fn byte(value: f64) -> u8 {
    value.round().clamp(0., 255.) as u8
}

pub(super) fn mix(color: Rgb, other: Rgb, amount: f64) -> Rgb {
    let (from, to) = (channels(color), channels(other));
    let [r, g, b] = [0, 1, 2].map(|i| byte(from[i].mul_add(1. - amount, to[i] * amount)));
    Rgb { r, g, b }
}

/// How well `text` reads on `background`, by APCA.
pub(super) fn contrast(text: Rgb, background: Rgb) -> f64 {
    let luminance = |color| {
        let [r, g, b] = channels(color).map(|c| (c / 255.).powf(2.4));
        let y = 0.072_175_f64.mul_add(b, 0.212_672_9_f64.mul_add(r, 0.715_152_2 * g));
        if y > 0.022 {
            y
        } else {
            y + (0.022 - y).powf(1.414)
        }
    };
    let (t, b) = (luminance(text), luminance(background));
    let found = if b > t {
        (b.powf(0.56) - t.powf(0.57)) * 1.14
    } else {
        (b.powf(0.65) - t.powf(0.62)) * 1.14
    };
    if found.abs() < 0.1 {
        0.
    } else {
        (found.abs() - 0.027) * 100.
    }
}

/// Moves a color toward black or white until it reads on `background`; its hue stays.
pub(super) fn readable(color: Rgb, target: f64, background: Rgb) -> Rgb {
    let (black, white) = (hex(0), hex(0x00ff_ffff));
    let dark = contrast(black, background) >= contrast(white, background);
    let towards = if dark { black } else { white };
    let steps = (0..=20).map(|step| mix(color, towards, f64::from(step) / 20.));
    let mut last = color;
    for step in steps {
        last = step;
        if contrast(step, background) >= target {
            break;
        }
    }
    last
}

const DARK: [u32; 16] = [
    0x2C2C2E, 0xFF6B6B, 0x7BD88F, 0xF4C56A, 0x6CB6FF, 0xC98BFF, 0x5FD7D7, 0xD4D4D4, 0x7A7A80,
    0xFF8787, 0x9BE7A8, 0xFFD78A, 0x91C8FF, 0xDCAAFF, 0x8BE9E9, 0xF5F5F5,
];
const LIGHT: [u32; 16] = [
    0x1D1D1F, 0xC62828, 0x2E7D32, 0x8D6E00, 0x1565C0, 0x8E24AA, 0x00796B, 0x9E9E9E, 0x616161,
    0xE53935, 0x43A047, 0xA67C00, 0x1E88E5, 0xAB47BC, 0x00897B, 0xBDBDBD,
];
const SOLARIZED: [u32; 16] = [
    0x073642, 0xDC322F, 0x859900, 0xB58900, 0x268BD2, 0xD33682, 0x2AA198, 0xEEE8D5, 0x002B36,
    0xCB4B16, 0x586E75, 0x657B83, 0x839496, 0x6C71C4, 0x93A1A1, 0xFDF6E3,
];

/// An id and a name, then the background, the foreground, the cursor, the selection and the palette.
type Preset = (&'static str, &'static str, [u32; 4], [u32; 16]);
const PRESETS: &[Preset] = &[
    (
        "catppuccin-mocha",
        "Catppuccin Mocha",
        [0x1E1E2E, 0xCDD6F4, 0xF5E0DC, 0x585B70],
        [
            0x45475A, 0xF38BA8, 0xA6E3A1, 0xF9E2AF, 0x89B4FA, 0xF5C2E7, 0x94E2D5, 0xBAC2DE,
            0x585B70, 0xF38BA8, 0xA6E3A1, 0xF9E2AF, 0x89B4FA, 0xF5C2E7, 0x94E2D5, 0xA6ADC8,
        ],
    ),
    (
        "catppuccin-latte",
        "Catppuccin Latte",
        [0xEFF1F5, 0x4C4F69, 0xDC8A78, 0xACB0BE],
        [
            0x5C5F77, 0xD20F39, 0x40A02B, 0xDF8E1D, 0x1E66F5, 0xEA76CB, 0x179299, 0xACB0BE,
            0x6C6F85, 0xD20F39, 0x40A02B, 0xDF8E1D, 0x1E66F5, 0xEA76CB, 0x179299, 0xBCC0CC,
        ],
    ),
    (
        "tokyo-night",
        "Tokyo Night",
        [0x1A1B26, 0xC0CAF5, 0xC0CAF5, 0x33467C],
        [
            0x15161E, 0xF7768E, 0x9ECE6A, 0xE0AF68, 0x7AA2F7, 0xBB9AF7, 0x7DCFFF, 0xA9B1D6,
            0x414868, 0xF7768E, 0x9ECE6A, 0xE0AF68, 0x7AA2F7, 0xBB9AF7, 0x7DCFFF, 0xC0CAF5,
        ],
    ),
    (
        "dracula",
        "Dracula",
        [0x282A36, 0xF8F8F2, 0xF8F8F2, 0x44475A],
        [
            0x21222C, 0xFF5555, 0x50FA7B, 0xF1FA8C, 0xBD93F9, 0xFF79C6, 0x8BE9FD, 0xF8F8F2,
            0x6272A4, 0xFF6E6E, 0x69FF94, 0xFFFFA5, 0xD6ACFF, 0xFF92DF, 0xA4FFFF, 0xFFFFFF,
        ],
    ),
    (
        "solarized-dark",
        "Solarized Dark",
        [0x002B36, 0x839496, 0x93A1A1, 0x073642],
        SOLARIZED,
    ),
    (
        "solarized-light",
        "Solarized Light",
        [0xFDF6E3, 0x657B83, 0x586E75, 0xEEE8D5],
        SOLARIZED,
    ),
    (
        "gruvbox-dark",
        "Gruvbox Dark",
        [0x282828, 0xEBDBB2, 0xEBDBB2, 0x504945],
        [
            0x282828, 0xCC241D, 0x98971A, 0xD79921, 0x458588, 0xB16286, 0x689D6A, 0xA89984,
            0x928374, 0xFB4934, 0xB8BB26, 0xFABD2F, 0x83A598, 0xD3869B, 0x8EC07C, 0xEBDBB2,
        ],
    ),
    (
        "nord",
        "Nord",
        [0x2E3440, 0xD8DEE9, 0xD8DEE9, 0x434C5E],
        [
            0x3B4252, 0xBF616A, 0xA3BE8C, 0xEBCB8B, 0x81A1C1, 0xB48EAD, 0x88C0D0, 0xE5E9F0,
            0x4C566A, 0xBF616A, 0xA3BE8C, 0xEBCB8B, 0x81A1C1, 0xB48EAD, 0x8FBCBB, 0xECEFF4,
        ],
    ),
    (
        "one-dark",
        "One Dark",
        [0x282C34, 0xABB2BF, 0x528BFF, 0x3E4451],
        [
            0x282C34, 0xE06C75, 0x98C379, 0xE5C07B, 0x61AFEF, 0xC678DD, 0x56B6C2, 0xABB2BF,
            0x5C6370, 0xE06C75, 0x98C379, 0xE5C07B, 0x61AFEF, 0xC678DD, 0x56B6C2, 0xFFFFFF,
        ],
    ),
    (
        "github-light",
        "GitHub Light",
        [0xFFFFFF, 0x1F2328, 0x0969DA, 0xB6E3FF],
        [
            0x24292F, 0xCF222E, 0x116329, 0x4D2D00, 0x0969DA, 0x8250DF, 0x1B7C83, 0x6E7781,
            0x57606A, 0xA40E26, 0x1A7F37, 0x633C01, 0x218BFF, 0xA475F9, 0x3192AA, 0x8C959F,
        ],
    ),
];

impl Theme {
    fn named(id: &str, name: &str) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            ..Self::default()
        }
    }

    fn preset(&(id, name, [background, foreground, cursor, selection], palette): &Preset) -> Self {
        Self {
            background: Some(hex(background)),
            foreground: Some(hex(foreground)),
            cursor: Some(hex(cursor)),
            selection: Some(hex(selection)),
            palette: palette.map(hex).to_vec(),
            ..Self::named(id, name)
        }
    }

    /// None when the file it was read from sets no color.
    fn set(self) -> Option<Self> {
        let set = self.background.or(self.foreground).is_some() || !self.palette.is_empty();
        set.then_some(self)
    }

    /// What the theme leaves out follows the space's color.
    pub fn colors(&self, dark: bool, tint: Option<Rgb>) -> Colors {
        let background = self.background.unwrap_or_else(|| tint::surface(tint, dark));
        let (light, black) = (hex(0x00f8_f9fd), hex(0x001d_1d1f));
        let dark = contrast(light, background) >= contrast(black, background);
        let palette = if self.palette.len() == 16 {
            self.palette.clone()
        } else {
            let own = if dark { DARK } else { LIGHT };
            // Black, white and gray mostly dim or frame, so on dark they only need to stay visible.
            let gray = if dark { 45. } else { 60. };
            let reads = |(at, value): (usize, &u32)| match at {
                15 => hex(*value),
                0 | 7 | 8 => readable(hex(*value), gray, background),
                _ => readable(hex(*value), 60., background),
            };
            own.iter().enumerate().map(reads).collect()
        };
        let text = hex(if dark { 0x00e6_e6e6 } else { 0x001d_1d1f });
        Colors {
            background,
            foreground: self.foreground.unwrap_or(text),
            cursor: self.cursor.unwrap_or(ACCENT),
            selection: self
                .selection
                .unwrap_or_else(|| mix(ACCENT, background, 0.55)),
            palette,
        }
    }

    /// Ghostty's `key = value` lines.
    fn ghostty(text: &str, id: &str, name: &str) -> Option<Self> {
        let mut theme = Self::named(id, name);
        let mut palette = [None; 16];
        for (key, value) in entries(text) {
            match key {
                "background" => theme.background = color(value),
                "foreground" => theme.foreground = color(value),
                "cursor-color" => theme.cursor = color(value),
                "selection-background" => theme.selection = color(value),
                "palette" => {
                    let (at, value) = value.split_once('=').unwrap_or_default();
                    let slot = at.trim().parse().ok();
                    if let Some(slot) = slot.and_then(|at: usize| palette.get_mut(at)) {
                        *slot = color(value.trim());
                    }
                }
                _ => {}
            }
        }
        let palette: Option<Vec<Rgb>> = palette.into_iter().collect();
        theme.palette = palette.unwrap_or_default();
        theme.set()
    }

    /// An iTerm2 color preset: a property list in XML, a dictionary of three numbers for each color.
    fn iterm(text: &str, id: &str, name: &str) -> Option<Self> {
        let color = |key: &str| {
            let (_, entry) = text.split_once(&format!("<key>{key}</key>"))?;
            let (entry, _) = entry.split_once("</dict>")?;
            let part = |name: &str| {
                let (_, value) = entry.split_once(&format!("<key>{name} Component</key>"))?;
                let (_, value) = value.split_once('>')?;
                let value: f64 = value.split('<').next()?.trim().parse().ok()?;
                Some(byte(value * 255.))
            };
            Some(Rgb {
                r: part("Red")?,
                g: part("Green")?,
                b: part("Blue")?,
            })
        };
        let palette: Option<Vec<Rgb>> =
            (0..16).map(|n| color(&format!("Ansi {n} Color"))).collect();
        Some(Self {
            background: color("Background Color"),
            foreground: color("Foreground Color"),
            cursor: color("Cursor Color"),
            selection: color("Selection Color"),
            palette: palette?,
            ..Self::named(id, name)
        })
    }

    /// VS Code's workbench colors: the terminal's own, else the editor's.
    fn vscode(colors: &[(String, String)], id: &str, name: &str) -> Option<Self> {
        let find = |key: &str| Some(&*colors.iter().rev().find(|(known, _)| known == key)?.1);
        // A color can have an opacity, which only means something over the background.
        let color = |keys: [&str; 2], over: Option<Rgb>| {
            let mut digits = keys
                .iter()
                .find_map(|key| find(key))?
                .strip_prefix('#')?
                .to_owned();
            if digits.len() < 6 {
                digits = digits.chars().flat_map(|digit| [digit, digit]).collect();
            }
            let opaque = color(digits.get(..6)?)?;
            let alpha = digits.get(6..).filter(|alpha| !alpha.is_empty());
            let alpha = alpha.map_or(Some(255), |alpha| u8::from_str_radix(alpha, 16).ok())?;
            Some(over.map_or(opaque, |over| {
                mix(opaque, over, 1. - f64::from(alpha) / 255.)
            }))
        };
        let background = color(["terminal.background", "editor.background"], None);
        let hues = [
            "Black", "Red", "Green", "Yellow", "Blue", "Magenta", "Cyan", "White",
        ];
        let ansi = ["", "Bright"].into_iter().flat_map(|bright| {
            hues.map(|hue| {
                let key = format!("terminal.ansi{bright}{hue}");
                color([&*key, &*key], background)
            })
        });
        let palette: Option<Vec<Rgb>> = ansi.collect();
        let theme = Self {
            background,
            foreground: color(["terminal.foreground", "editor.foreground"], background),
            cursor: color(
                ["terminalCursor.foreground", "editorCursor.foreground"],
                background,
            ),
            selection: color(
                ["terminal.selectionBackground", "editor.selectionBackground"],
                background,
            ),
            palette: palette.unwrap_or_default(),
            ..Self::named(id, name)
        };
        theme.set()
    }

    /// The theme of the file at `path`, by its kind.
    pub fn import(path: &Path, id: &str) -> Option<Self> {
        let name = path.file_stem()?.to_str()?;
        let kind = path.extension().and_then(|kind| kind.to_str());
        match kind.unwrap_or_default().to_lowercase().as_str() {
            "itermcolors" => Self::iterm(&fs::read_to_string(path).ok()?, id, name),
            "json" | "jsonc" => Self::vscode(&workbench(path, 0)?, id, name),
            _ => Self::ghostty(&fs::read_to_string(path).ok()?, id, name),
        }
    }

    /// As the settings keep it: the Swift app reads the same.
    fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(b"{\"id\":");
        json::string(out, &self.id);
        out.extend_from_slice(b",\"name\":");
        json::string(out, &self.name);
        for (key, color) in [
            ("background", self.background),
            ("foreground", self.foreground),
            ("cursor", self.cursor),
            ("selection", self.selection),
        ] {
            if let Some(color) = color {
                out.extend_from_slice(format!(r#","{key}":"{}""#, css(color)).as_bytes());
            }
        }
        out.extend_from_slice(format!(r#","palette":{}}}"#, list(&self.palette)).as_bytes());
    }

    fn read(value: &Value<'_>) -> Option<Self> {
        let text = |key| value.get(key).and_then(Value::as_str);
        let palette = value.get("palette").and_then(Value::as_array);
        let palette = palette.unwrap_or_default().iter();
        Some(Self {
            background: text("background").and_then(color),
            foreground: text("foreground").and_then(color),
            cursor: text("cursor").and_then(color),
            selection: text("selection").and_then(color),
            palette: palette.filter_map(|c| color(c.as_str()?)).collect(),
            ..Self::named(text("id")?, text("name")?)
        })
    }
}

/// `["#rrggbb",...]`.
pub fn list(colors: &[Rgb]) -> String {
    let colors: Vec<_> = colors.iter().map(|&c| format!(r#""{}""#, css(c))).collect();
    format!("[{}]", colors.join(","))
}

fn entries(text: &str) -> impl DoubleEndedIterator<Item = (&str, &str)> {
    text.lines().filter_map(|line| {
        let line = line.trim();
        let (key, value) = line.split_once('=').filter(|_| !line.starts_with('#'))?;
        let value = value.trim();
        let quoted = value.strip_prefix('"').and_then(|v| v.strip_suffix('"'));
        Some((key.trim(), quoted.unwrap_or(value)))
    })
}

/// Strict JSON from what VS Code reads: comments and trailing commas are dropped.
fn strict(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(next) = rest.chars().next() {
        if rest.starts_with("//") {
            rest = rest.find('\n').map_or("", |end| &rest[end..]);
            continue;
        }
        if rest.starts_with("/*") {
            rest = rest.split_once("*/").map_or("", |(_, after)| after);
            continue;
        }
        let mut end = next.len_utf8();
        if next == '"' {
            let mut escaped = false;
            let closes = |c: char| {
                let closes = c == '"' && !escaped;
                escaped = c == '\\' && !escaped;
                closes
            };
            end = rest[1..].find(closes).map_or(rest.len(), |at| at + 2);
        } else if matches!(next, '}' | ']') {
            let kept = out.trim_end();
            if kept.ends_with(',') {
                out.truncate(kept.len() - 1);
            }
        }
        out.push_str(&rest[..end]);
        rest = &rest[end..];
    }
    out
}

/// A VS Code theme's `colors`, over those of the theme it includes. The last of a name holds.
fn workbench(path: &Path, depth: usize) -> Option<Vec<(String, String)>> {
    let text = fs::read_to_string(path).ok().filter(|_| depth < 8)?;
    let text = strict(&text);
    let theme = json::parse(&text).ok()?;
    let include = theme.get("include").and_then(Value::as_str);
    let include = include.and_then(|include| workbench(&path.parent()?.join(include), depth + 1));
    let mut colors = include.unwrap_or_default();
    colors.extend(strings(theme.get("colors")));
    Some(colors)
}

fn strings(object: Option<&Value<'_>>) -> Vec<(String, String)> {
    let object = object.and_then(Value::as_object).unwrap_or_default();
    let text = object
        .iter()
        .filter_map(|(key, value)| Some((key.to_string(), value.as_str()?.to_owned())));
    text.collect()
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// What the user's Ghostty is set to.
#[derive(Debug, Default)]
pub struct Ghostty {
    theme: Option<Theme>,
    pub font: Option<String>,
}

pub fn ghostty(home: &Path, dark: bool) -> Ghostty {
    let files = [
        ".config/ghostty/config",
        "Library/Application Support/com.mitchellh.ghostty/config",
    ];
    let texts = files.map(|file| fs::read_to_string(home.join(file)).unwrap_or_default());
    let text = texts.join("\n");
    let value =
        |key: &str| entries(&text).find(|&(known, value)| known == key && !value.is_empty());
    let mut found = Ghostty {
        theme: Theme::ghostty(&text, "ghostty", "Ghostty"),
        font: value("font-family").map(|(_, font)| font.to_owned()),
    };
    if let Some((_, spec)) = entries(&text).rfind(|&(key, _)| key == "theme") {
        // `light:Name,dark:Name` follows the system.
        let side = if dark { "dark:" } else { "light:" };
        let mut sides = spec.split(',').map(str::trim);
        let name = sides
            .find_map(|part| part.strip_prefix(side))
            .unwrap_or(spec);
        let folders = [
            home.join(".config/ghostty/themes"),
            "/Applications/Ghostty.app/Contents/Resources/ghostty/themes".into(),
        ];
        // An absolute name replaces the folder it is joined to.
        let mut files = folders.iter().map(|folder| folder.join(name));
        let named = files.find_map(|file| fs::read_to_string(file).ok());
        // The configuration's own colors come last, so they win.
        let named = named.map(|named| format!("{named}\n{text}"));
        let named = named.and_then(|text| Theme::ghostty(&text, "ghostty", "Ghostty"));
        found.theme = named.or(found.theme);
    }
    found
}

/// The theme the user's VS Code shows, with their own changes to it.
fn vscode(home: &Path, dark: bool) -> Option<Theme> {
    let settings = home.join("Library/Application Support/Code/User/settings.json");
    let settings = strict(&fs::read_to_string(settings).ok()?);
    let settings = json::parse(&settings).ok()?;
    let text = |key| settings.get(key).and_then(Value::as_str);
    let detects = settings.get("window.autoDetectColorScheme");
    let (preferred, usual) = if dark {
        ("workbench.preferredDarkColorTheme", "Dark Modern")
    } else {
        ("workbench.preferredLightColorTheme", "Light Modern")
    };
    let follows = detects.is_some_and(Value::truthy);
    let key = if follows {
        preferred
    } else {
        "workbench.colorTheme"
    };
    let name = text(key).unwrap_or(usual);
    let bare = name.strip_prefix("Default ").unwrap_or(name);
    let folders = [
        home.join(".vscode/extensions"),
        "/Applications/Visual Studio Code.app/Contents/Resources/app/extensions".into(),
    ];
    let folders = folders.iter().filter_map(|root| fs::read_dir(root).ok());
    let mut colors = folders.flatten().flatten().find_map(|folder| {
        let folder = folder.path();
        let manifest = fs::read_to_string(folder.join("package.json")).ok()?;
        // Only a manifest that names the theme is worth reading.
        let manifest = manifest
            .contains(bare)
            .then(|| json::parse(&manifest).ok())??;
        let themes = manifest.get("contributes")?.get("themes")?.as_array()?;
        let named = |theme: &&Value<'_>| {
            let id = theme.get("id").or_else(|| theme.get("label"));
            let id = id.and_then(Value::as_str).unwrap_or_default();
            id == name || id.strip_prefix("Default ").unwrap_or(id) == bare
        };
        let path = themes.iter().find(named)?.get("path")?.as_str()?;
        workbench(&folder.join(path), 0)
    })?;
    let custom = settings.get("workbench.colorCustomizations");
    colors.extend(strings(custom));
    colors.extend(strings(custom.and_then(|c| c.get(&format!("[{name}]")))));
    Theme::vscode(&colors, "vscode", &format!("VS Code ({name})"))
}

fn custom(settings: &Settings) -> Vec<Theme> {
    settings.get("terminalCustomThemes", |themes| {
        let themes = json::parse(themes.unwrap_or("[]")).ok();
        let themes = themes.as_ref().and_then(Value::as_array);
        let themes = themes.unwrap_or_default().iter();
        themes.filter_map(Theme::read).collect()
    })
}

/// Every theme there is. Looks through VS Code's folders: not for the main thread.
fn all(settings: &Settings, home: &Path, dark: bool) -> Vec<Theme> {
    let mut all = vec![Theme::named("auto", "Lilo")];
    all.extend(ghostty(home, dark).theme);
    all.extend(vscode(home, dark));
    all.extend(PRESETS.iter().map(Theme::preset));
    all.extend(custom(settings));
    all
}

/// The theme chosen in the settings, reading no more than it needs.
pub fn chosen(settings: &Settings, home: &Path, dark: bool) -> Theme {
    let id = settings.get("terminalTheme", |id| id.unwrap_or("auto").to_owned());
    let found = match &*id {
        "auto" => None,
        "ghostty" => ghostty(home, dark).theme,
        "vscode" => vscode(home, dark),
        id => {
            let preset = PRESETS.iter().find(|preset| preset.0 == id);
            let own = || custom(settings).into_iter().find(|theme| theme.id == id);
            preset.map(Theme::preset).or_else(own)
        }
    };
    found.unwrap_or_else(|| Theme::named("auto", "Lilo"))
}

/// Keeps an imported theme, in place of one of the same name, and chooses it.
pub fn add(settings: &Settings, theme: Theme) {
    let id = theme.id.clone();
    let mut themes = custom(settings);
    themes.retain(|known| known.name != theme.name);
    themes.push(theme);
    let mut out = b"[".to_vec();
    for (at, theme) in themes.iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        theme.write(&mut out);
    }
    out.push(b']');
    settings.set("terminalCustomThemes", str::from_utf8(&out).ok());
    settings.set("terminalTheme", Some(&id));
}

/// `terminalOptions`: `fonts` are the families there are to choose from.
pub fn options(
    settings: &Settings,
    home: &Path,
    (dark, tint): (bool, Option<Rgb>),
    fonts: &[String],
) -> String {
    let mut out = br#"{"event":"terminalOptions","fonts":["#.to_vec();
    for (at, font) in fonts.iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        json::string(&mut out, font);
    }
    out.extend_from_slice(br#"],"ghosttyFont":"#);
    let font = ghostty(home, dark).font;
    json::string(&mut out, font.as_deref().unwrap_or_default());
    out.extend_from_slice(br#","themes":["#);
    for (at, theme) in all(settings, home, dark).iter().enumerate() {
        out.extend_from_slice(if at > 0 { b",{\"id\":" } else { b"{\"id\":" });
        json::string(&mut out, &theme.id);
        out.extend_from_slice(br#","name":"#);
        json::string(&mut out, &theme.name);
        let colors = theme.colors(dark, tint);
        let mut rest = String::new();
        let _ = write!(
            rest,
            r#","background":"{}","foreground":"{}","palette":{}}}"#,
            css(colors.background),
            css(colors.foreground),
            list(&colors.palette)
        );
        out.extend_from_slice(rest.as_bytes());
    }
    out.extend_from_slice(b"]}");
    String::from_utf8(out).unwrap_or_default()
}

/// The font family chosen in the settings: none is the system's monospaced one.
pub fn font(settings: &Settings, home: &Path, dark: bool) -> String {
    let family = settings.get("terminalFontFamily", |f| f.unwrap_or_default().to_owned());
    if family == "ghostty" {
        ghostty(home, dark).font.unwrap_or_default()
    } else {
        family
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lilo_s_own_palette_reads_on_every_background() {
        for dark in [true, false] {
            let colors = Theme::named("auto", "Lilo").colors(dark, None);
            for (at, &color) in colors.palette.iter().enumerate() {
                if !matches!(at, 0 | 7 | 8 | 15) {
                    assert!(contrast(color, colors.background) >= 60., "{at} {color:?}");
                }
            }
        }
        assert!((contrast(hex(0), hex(0x00ff_ffff)) - 106.).abs() < 1.);
    }

    #[test]
    fn each_kind_of_file_gives_its_theme() {
        let dir = std::env::temp_dir().join(format!("lilo-theme-{}", std::process::id()));
        fs::create_dir_all(dir.join(".config/ghostty/themes")).unwrap();
        let palette: String = (0..16).fold(String::new(), |mut out, n| {
            let _ = writeln!(out, "palette = {n}=#0000{n:02x}");
            out
        });
        let theme = format!("# a comment\nbackground = 102030\n{palette}");
        fs::write(dir.join(".config/ghostty/themes/Night"), theme).unwrap();
        let config =
            "theme = light:Day,dark:Night\nfont-family = \"Example Mono\"\nforeground = #abcdef\n";
        fs::write(dir.join(".config/ghostty/config"), config).unwrap();
        let found = ghostty(&dir, true);
        assert_eq!(found.font.as_deref(), Some("Example Mono"));
        let found = found.theme.unwrap();
        assert_eq!(found.background, Some(hex(0x0010_2030)));
        assert_eq!(found.foreground, Some(hex(0x00ab_cdef)));
        assert_eq!(found.palette[15], hex(0x0f));

        let part = |n: f64| format!("<real>{n}</real>");
        let dict = |key: &str| {
            let (red, green, blue) = (part(1.), part(0.5), part(-0.2));
            format!(
                "<key>{key}</key><dict><key>Red Component</key>{red}<key>Green Component</key>{green}<key>Blue Component</key>{blue}</dict>"
            )
        };
        let mut preset = dict("Background Color");
        for n in 0..16 {
            preset += &dict(&format!("Ansi {n} Color"));
        }
        fs::write(dir.join("Warm.itermcolors"), preset).unwrap();
        let found = Theme::import(&dir.join("Warm.itermcolors"), "custom:1").unwrap();
        assert_eq!(
            (&*found.name, found.background),
            ("Warm", Some(hex(0x00ff_8000)))
        );

        fs::write(
            dir.join("base.json"),
            r##"{"colors":{"editor.background":"#000","editor.foreground":"#fff"}}"##,
        )
        .unwrap();
        let code = r##"{"include":"./base.json", // the rest
            "name":"a // \"b\",]", /* and */ "colors":{"terminal.selectionBackground":"#ffffff80", } ,}"##;
        fs::write(dir.join("Code.json"), code).unwrap();
        let found = Theme::import(&dir.join("Code.json"), "custom:2").unwrap();
        assert_eq!(found.background, Some(hex(0)));
        assert_eq!(found.selection, Some(hex(0x0080_8080)));
        fs::write(dir.join("plain.txt"), "nothing here").unwrap();
        assert_eq!(Theme::import(&dir.join("plain.txt"), "custom:3"), None);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_imported_theme_is_kept_once_and_chosen() {
        let dir = std::env::temp_dir().join(format!("lilo-themes-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let settings = Settings::open(&dir, "settings").unwrap().0;
        for id in ["custom:1", "custom:2"] {
            let mut theme = Theme::preset(&PRESETS[0]);
            (theme.id, theme.name) = (id.into(), "Mine".into());
            add(&settings, theme);
        }
        assert_eq!(custom(&settings).len(), 1);
        let theme = chosen(&settings, &dir, true);
        assert_eq!((&*theme.id, theme.palette.len()), ("custom:2", 16));
        let fonts = ["Example Mono".to_owned(), "Other \"Mono\"".to_owned()];
        let options = options(&settings, &dir, (true, None), &fonts);
        let options = json::parse(&options).unwrap();
        let listed = options.get("fonts").and_then(Value::as_array).unwrap();
        assert_eq!(listed[1].as_str(), Some(&*fonts[1]));
        let themes = options.get("themes").and_then(Value::as_array).unwrap();
        assert!(themes.len() >= PRESETS.len() + 2);
        assert_eq!(
            options.get("event").and_then(Value::as_str),
            Some("terminalOptions")
        );
        lilo_store::drain();
        fs::remove_dir_all(dir).unwrap();
    }
}
