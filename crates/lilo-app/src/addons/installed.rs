use super::{Addon, Catalog, Path, Result};
use lilo_store::settings::Settings;

// Keep trusted paths out of settings exposed to the UI. Missing directories retain their IDs.
pub(super) struct Installed {
    paths: Settings,
    last: u64,
    remaining: Vec<(u64, String)>,
}

impl Installed {
    pub(super) fn confirm(&mut self, item: &Addon) {
        if self.paths.get(&item.path, |saved| saved.is_none()) {
            self.last += 1;
            self.paths.set(&item.path, Some(&item.id));
        }
    }

    fn id(&self, path: &str) -> Result<String> {
        if let Some(id) = self.paths.get(path, |value| value.map(str::to_owned)) {
            return Ok(id);
        }
        let next = self.last.checked_add(1).ok_or("Too many extensions")?;
        Ok(format!("unpacked-{next}"))
    }
}

impl Catalog {
    pub(super) fn load(&mut self, profile: u64, path: &Path) -> Result<String> {
        let dir = path.canonicalize()?;
        let path = dir.to_str().ok_or("Invalid extension path")?;
        if let Some(item) = self.items.iter().find(|item| item.path == path) {
            return Ok(item.id.clone());
        }
        if self.items.last().is_some_and(|item| item.origin.is_none()) {
            return Err("Extension load in progress".into());
        }
        let id = self.installed.id(path)?;
        self.submit(profile, Addon::read(&dir, id.clone())?, false)?;
        Ok(id)
    }

    pub(crate) fn open(dir: &Path) -> Result<Self> {
        let (paths, _) = Settings::open(dir, "unpacked")?;
        let mut remaining = Vec::new();
        paths.each(|path, id| {
            if let Some(n) = id
                .strip_prefix("unpacked-")
                .and_then(|v| v.parse::<u64>().ok())
            {
                remaining.push((n, path.to_owned()));
            }
        });
        remaining.sort_unstable_by_key(|item| std::cmp::Reverse(item.0));
        let last = remaining.first().map_or(0, |item| item.0);
        let installed = Installed {
            paths,
            last,
            remaining,
        };
        Ok(Self {
            installed,
            items: Vec::new(),
            shown: false,
        })
    }

    // The host consumes the tag without exposing the matching Lilo ID. Submit one at a time.
    pub(crate) fn resume(&mut self, profile: u64) {
        while let Some((n, path)) = self.installed.remaining.pop() {
            let dir = Path::new(&path);
            if dir.canonicalize().is_ok_and(|canonical| canonical == dir)
                && let Ok(item) = Addon::read(dir, format!("unpacked-{n}"))
                && self.submit(profile, item, true).is_ok()
            {
                break;
            }
        }
    }
}
