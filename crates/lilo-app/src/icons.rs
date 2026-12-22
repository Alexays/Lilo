//! The app's icon: the one chosen in the settings, dressed for the season. The package holds each at full size in
//! AppIcons/ and at 128 pixels in the interface's app-icons/ (scripts/package-app.sh).
use super::{App, Host, chrome};
use lilo_store::history::local_date;
use std::{fmt::Write as _, path::Path};

const VARIANTS: [&str; 11] = [
    "classic",
    "night",
    "frost",
    "blueprint",
    "riso",
    "pixel",
    "neon",
    "graphite",
    "spring",
    "pride",
    "clay",
];

/// The day of the year each lunar year starts, from 2026.
const LUNAR: [i32; 15] = [48, 37, 26, 44, 34, 23, 42, 31, 50, 39, 28, 46, 35, 24, 43];

fn season(year: i32, month: i32, day: i32) -> Option<&'static str> {
    Some(match (month, day) {
        (10, 24..) => "halloween",
        (12, 15..=26) => "christmas",
        (12, 31) | (1, 1) => "newyear",
        (2, 14) => "valentine",
        (4, 22) => "birthday",
        (6, 20..=22) => "summer",
        (1 | 2, _) => {
            let start = LUNAR.get(usize::try_from(year - 2026).ok()?)?;
            let day = (month - 1) * 31 + day;
            return (0..7).contains(&(day - start)).then_some("lunar");
        }
        (3 | 4, _) => {
            // Easter Sunday by the anonymous Gregorian algorithm, counted in days from February's last.
            let (golden, century, rest) = (year % 19, year / 100, year % 100);
            let skipped = (century - (century + 8) / 25 + 1) / 3;
            let moon = (19 * golden + century - century / 4 - skipped + 15) % 30;
            let sunday = (32 + 2 * (century % 4) + 2 * (rest / 4) - moon - rest % 4) % 7;
            let late = (golden + 11 * moon + 22 * sunday) / 451;
            let easter = moon + sunday - 7 * late + 22;
            // From Good Friday to Easter Monday.
            let day = (month - 3) * 31 + day;
            return (-2..=1).contains(&(day - easter)).then_some("easter");
        }
        _ => return None,
    })
}

/// The icon's file in AppIcons/, empty for the package's own.
fn file(variant: &str, season: Option<&str>) -> String {
    match season {
        Some(season) => format!("{season}/{variant}.png"),
        None if variant == "classic" => String::new(),
        None => format!("{variant}.png"),
    }
}

impl App {
    /// Shows the icon due today. Each window that takes the focus asks again: no timer waits for a season.
    pub fn show_icon(&self) {
        let settings = &self.profiles.home.settings;
        let chosen = |name: Option<&str>| VARIANTS.into_iter().find(|known| Some(*known) == name);
        let variant = settings.get("appIcon", chosen).unwrap_or("classic");
        let season = if settings.get("seasonalAppIcon", |on| on == Some("false")) {
            None
        } else {
            let (year, month, day) = local_date();
            season(year, month, day)
        };
        let file = file(variant, season);
        if self.icon.replace(file.clone()) == file {
            return;
        }
        let png = std::fs::read(
            self.package
                .resource("crates/lilo-app/resources/AppIcons")
                .join(&file),
        );
        // Without its image, the program keeps its icon.
        if let (Some(runtime), true) = (self.runtime(), file.is_empty() || png.is_ok()) {
            let png = png.ok().filter(|_| !file.is_empty());
            runtime.set_icon(png.as_deref()).unwrap_or_else(Host::alert);
        }
    }
}

impl Host {
    /// `appIconsLoaded`, with those the package has.
    pub(super) fn list_icons(&self) {
        let interface = self.app.package.resource("build/chrome-ui");
        chrome::send(self.id, listed(&interface.join("app-icons")).as_bytes());
    }
}

impl super::Browser {
    /// The file of the icon due today, empty for the package's own.
    pub fn icon(&self) -> String {
        self.app.icon.borrow().clone()
    }
}

fn listed(folder: &Path) -> String {
    let mut out = String::from(r#"{"event":"appIconsLoaded","icons":["#);
    let shipped = |variant: &&&str| folder.join(format!("{variant}.png")).exists();
    for (at, variant) in VARIANTS.iter().filter(shipped).enumerate() {
        let comma = if at > 0 { "," } else { "" };
        let _ = write!(
            out,
            r#"{comma}{{"id":"{variant}","dataURL":"./app-icons/{variant}.png","seasonalDataURL":"./app-icons/{variant}-seasonal.png"}}"#
        );
    }
    out.push_str("]}");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icons_offered_are_those_the_package_has() {
        let folder = std::env::temp_dir().join(format!("lilo-icons-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for file in ["night.png", "classic.png", "other.png"] {
            std::fs::write(folder.join(file), "").unwrap();
        }
        let event = listed(&folder);
        std::fs::remove_dir_all(folder).unwrap();
        let icon = |id| {
            format!(
                r#"{{"id":"{id}","dataURL":"./app-icons/{id}.png","seasonalDataURL":"./app-icons/{id}-seasonal.png"}}"#
            )
        };
        let (classic, night) = (icon("classic"), icon("night"));
        let expected = format!(r#"{{"event":"appIconsLoaded","icons":[{classic},{night}]}}"#);
        assert_eq!(event, expected);
    }

    #[test]
    fn a_season_dresses_the_icon_on_its_days() {
        for (date, expected) in [
            ((2026, 10, 24), Some("halloween")),
            ((2026, 11, 1), None),
            ((2026, 12, 26), Some("christmas")),
            ((2026, 12, 27), None),
            ((2027, 1, 1), Some("newyear")),
            ((2026, 2, 14), Some("valentine")),
            ((2026, 2, 16), None),
            ((2026, 2, 17), Some("lunar")),
            ((2026, 2, 23), Some("lunar")),
            ((2026, 2, 24), None),
            ((2025, 1, 30), None),
            ((2024, 3, 28), None),
            ((2024, 3, 29), Some("easter")),
            ((2024, 4, 1), Some("easter")),
            ((2024, 4, 2), None),
            ((2026, 4, 5), Some("easter")),
            ((2038, 4, 26), Some("easter")),
            ((2026, 4, 22), Some("birthday")),
            ((2026, 7, 1), None),
        ] {
            let (year, month, day) = date;
            assert_eq!(season(year, month, day), expected, "{date:?}");
        }
    }

    #[test]
    fn app_icons_loaded_and_shown_come_from_files_that_exist() {
        let images = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/AppIcons");
        assert_eq!(file("classic", None), "");
        for variant in VARIANTS {
            for season in [None, Some("halloween"), Some("lunar"), Some("easter")] {
                assert!(
                    images.join(file(variant, season)).exists(),
                    "{variant} {season:?}"
                );
            }
        }
    }
}
