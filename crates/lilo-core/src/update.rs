//! What the update feed offers this build, and whether a download is that offer. Feed and signatures are Sparkle's, so
//! one feed serves every Lilo installed.
use stitch_sdk::json::Value;

/// Whether `signature` is the Ed25519 signature of `message` under `key`.
pub type Verify = fn(key: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> bool;

/// This build, as its package describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub build: u64,
    pub feed: String,
    key: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub build: u64,
    /// The disk image to download, and its size in bytes.
    pub url: String,
    pub length: u64,
    signature: [u8; 64],
}

impl Installed {
    /// `None` when the package names no feed: nothing replaces that build.
    pub fn read(package: &Value<'_>) -> Result<Option<Self>, &'static str> {
        let Some(feed) = package.get("feed").and_then(Value::as_str) else {
            return Ok(None);
        };
        let build = package.get("build").and_then(Value::as_i64);
        let key = package.get("key").and_then(Value::as_str);
        Ok(Some(Self {
            build: build
                .and_then(|build| build.try_into().ok())
                .ok_or("the package has no build number")?,
            feed: feed.to_owned(),
            key: key
                .and_then(decode)
                .ok_or("the package has no update key")?,
        }))
    }

    /// The newest release of `feed` above this build that runs on `system`, as in 26.1. A feed the key did not sign is
    /// an error.
    pub fn check(
        &self,
        feed: &[u8],
        system: &str,
        verify: Verify,
    ) -> Result<Option<Release>, &'static str> {
        const UNSIGNED: &str = "the update feed is not signed by Lilo";
        let feed = std::str::from_utf8(feed).map_err(|_| "the update feed is not text")?;
        let (content, block) = feed
            .rsplit_once("<!-- sparkle-signatures:\n")
            .ok_or(UNSIGNED)?;
        let mut lines = block.lines();
        let signature = lines
            .find_map(|line| line.strip_prefix("edSignature:"))
            .and_then(|text| decode(text.trim()));
        if !signature.is_some_and(|signature| verify(&self.key, content.as_bytes(), &signature)) {
            return Err(UNSIGNED);
        }
        let items = content.split("<item>").skip(1);
        let newer = items
            .filter_map(|item| Release::read(item, system))
            .filter(|release| release.build > self.build);
        Ok(newer.max_by_key(|release| release.build))
    }

    /// Whether `archive` is what the feed announced as `release`.
    pub fn accepts(&self, release: &Release, archive: &[u8], verify: Verify) -> bool {
        archive.len() as u64 == release.length && verify(&self.key, archive, &release.signature)
    }
}

impl Release {
    /// `None` for an item of another channel, for a later system or another processor, or without a whole download.
    fn read(item: &str, system: &str) -> Option<Self> {
        let item = item.split("</item>").next()?;
        let text = |name: &str| {
            let (_, rest) = item.split_once(&format!("<{name}>"))?;
            Some(rest.split_once("</")?.0.trim())
        };
        let numbers = |version: &str| {
            let parts = version.split('.').map(|part| part.parse().unwrap_or(0));
            parts.collect::<Vec<u64>>()
        };
        if text("sparkle:channel").is_some()
            || text("sparkle:minimumSystemVersion")
                .is_some_and(|least| numbers(least) > numbers(system))
            || text("sparkle:hardwareRequirements") == Some("arm64")
                && std::env::consts::ARCH != "aarch64"
        {
            return None;
        }
        let mut tags = item.split("<enclosure ").skip(1);
        let whole = tags.find_map(|tag| {
            let tag = tag.split('>').next()?;
            (!tag.contains("sparkle:deltaFrom=")).then_some(tag)
        })?;
        let value = |name: &str| {
            let (_, rest) = whole.split_once(&format!("{name}=\""))?;
            rest.split('"').next()
        };
        let url = value("url").filter(|url| url.starts_with("https://"))?;
        Some(Self {
            version: text("sparkle:shortVersionString")?.to_owned(),
            build: text("sparkle:version")?.parse().ok()?,
            url: url.replace("&amp;", "&"),
            length: value("length")?.parse().ok()?,
            signature: decode(value("sparkle:edSignature")?)?,
        })
    }
}

/// Standard base64 of exactly `N` bytes.
fn decode<const N: usize>(text: &str) -> Option<[u8; N]> {
    let digits = text.trim_end_matches('=');
    if text.len() != N.div_ceil(3) * 4 || digits.len() != (N * 8).div_ceil(6) {
        return None;
    }
    let mut out = [0; N];
    let (mut bits, mut held, mut at) = (0_u32, 0, 0);
    for digit in digits.bytes() {
        let value = match digit {
            b'A'..=b'Z' => digit - b'A',
            b'a'..=b'z' => digit - b'a' + 26,
            b'0'..=b'9' => digit - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(value);
        held += 6;
        if held >= 8 {
            held -= 8;
            [.., out[at]] = (bits >> held).to_be_bytes();
            at += 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lilo_store::import::base64;
    use stitch_sdk::json;

    const KEY: [u8; 32] = [7; 32];

    /// Stands for Ed25519: any change of key or message changes it.
    fn sign(key: &[u8; 32], message: &[u8]) -> [u8; 64] {
        let mut out = [0_u8; 64];
        for (at, &byte) in key.iter().chain(message).enumerate() {
            let slot = &mut out[at % 64];
            *slot = slot.rotate_left(3).wrapping_add(byte);
        }
        out
    }

    fn verify(key: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> bool {
        sign(key, message) == *signature
    }

    fn encoded(bytes: &[u8]) -> String {
        let mut out = Vec::new();
        base64(&mut out, bytes);
        String::from_utf8(out).unwrap()
    }

    fn item(build: u64, least: &str, extra: &str, archive: &[u8]) -> String {
        format!(
            r#"<item><title>1.{build}</title>{extra}
            <sparkle:version>{build}</sparkle:version>
            <sparkle:shortVersionString>1.{build}</sparkle:shortVersionString>
            <sparkle:minimumSystemVersion>{least}</sparkle:minimumSystemVersion>
            <sparkle:deltas><enclosure url="https://example.com/a.delta" sparkle:deltaFrom="1" length="1" sparkle:edSignature="{0}"></enclosure></sparkle:deltas>
            <enclosure url="https://example.com/{build}/Lilo.dmg?a=1&amp;b=2" length="{1}" type="application/octet-stream" sparkle:edSignature="{0}"></enclosure>
            </item>"#,
            encoded(&sign(&KEY, archive)),
            archive.len(),
        )
    }

    fn feed(items: &str) -> String {
        let content = format!(
            "<?xml version=\"1.0\"?><rss><channel><title>Lilo</title>{items}</channel></rss>"
        );
        let signature = encoded(&sign(&KEY, content.as_bytes()));
        format!(
            "{content}<!-- sparkle-signatures:\nedSignature: {signature}\nlength: {}\n-->\n",
            content.len()
        )
    }

    fn installed(build: u64) -> Installed {
        let package = format!(
            r#"{{"version":"1.0","build":{build},"feed":"https://example.com/appcast.xml","key":"{}"}}"#,
            encoded(&KEY)
        );
        Installed::read(&json::parse(&package).unwrap())
            .unwrap()
            .unwrap()
    }

    #[test]
    fn offers_the_newest_release_this_system_runs() {
        let items = [
            item(8, "26.0", "", b"eight"),
            item(10, "26.10", "", b"ten"),
            item(9, "26.2", "", b"nine"),
            item(
                11,
                "26.0",
                "<sparkle:channel>beta</sparkle:channel>",
                b"eleven",
            ),
        ];
        let feed = feed(&items.concat());
        let offered = |build, system| {
            let found = installed(build).check(feed.as_bytes(), system, verify);
            found.unwrap().map(|release| release.build)
        };
        assert_eq!(offered(7, "26.9"), Some(9));
        assert_eq!(offered(7, "26.2.1"), Some(9));
        assert_eq!(offered(7, "26.10"), Some(10));
        assert_eq!(offered(7, "25.6"), None);
        assert_eq!(offered(9, "26.9"), None);
        assert_eq!(offered(12, "27.0"), None);
        let arm = "<sparkle:hardwareRequirements>arm64</sparkle:hardwareRequirements>";
        let feed = self::feed(&item(8, "26.0", arm, b"eight"));
        let found = installed(7).check(feed.as_bytes(), "26.0", verify);
        let runs = std::env::consts::ARCH == "aarch64";
        assert_eq!(found.unwrap().is_some(), runs);
    }

    #[test]
    fn accepts_only_the_announced_archive() {
        let this = installed(1);
        let feed = feed(&item(2, "26.0", "", b"archive"));
        let release = this.check(feed.as_bytes(), "26.0", verify).unwrap();
        let release = release.unwrap();
        assert_eq!(release.version, "1.2");
        assert_eq!(release.url, "https://example.com/2/Lilo.dmg?a=1&b=2");
        assert_eq!(release.length, 7);
        assert!(this.accepts(&release, b"archive", verify));
        assert!(!this.accepts(&release, b"archivf", verify));
        assert!(!this.accepts(&release, b"archive and more", verify));
    }

    #[test]
    fn refuses_a_feed_changed_after_its_signature() {
        let this = installed(1);
        let signed = feed(&item(2, "26.0", "", b"archive"));
        let changed = signed.replace("/2/Lilo.dmg", "/3/Lilo.dmg");
        let bare = signed.split("<!-- sparkle").next().unwrap();
        let grown = format!("{signed}<item></item>");
        for refused in [&*changed, bare, ""] {
            assert!(this.check(refused.as_bytes(), "26.0", verify).is_err());
        }
        // What follows the signature is not read.
        let offered = this.check(grown.as_bytes(), "26.0", verify).unwrap();
        assert_eq!(offered.map(|release| release.build), Some(2));
    }

    #[test]
    fn a_package_without_a_feed_never_updates() {
        let read = |text: &str| Installed::read(&json::parse(text).unwrap());
        assert_eq!(read(r#"{"version":"1.0","build":3}"#), Ok(None));
        assert!(read(r#"{"build":3,"feed":"https://example.com/","key":"AAAA"}"#).is_err());
    }

    #[test]
    fn decodes_what_was_encoded() {
        let bytes: [u8; 64] = std::array::from_fn(|at| at.to_le_bytes()[0].wrapping_mul(37));
        assert_eq!(decode(&encoded(&bytes)), Some(bytes));
        assert_eq!(decode::<63>(&encoded(&bytes)), None);
        assert_eq!(decode::<3>("AA A"), None);
    }
}
