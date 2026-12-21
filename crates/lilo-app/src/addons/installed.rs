use super::{Addon, Catalog, Path, ProfileEvent, Receiver, RefCell, Result};
use lilo_store::settings::Settings;
use std::cell::Cell;

// Keep trusted paths out of settings exposed to the UI. Missing directories retain their IDs.
pub(super) struct Installed {
    pub(super) profile: u64,
    paths: Settings,
    last: Cell<u64>,
    remaining: RefCell<Vec<(u64, String)>>,
}

impl Installed {
    pub(super) fn confirm(&self, item: &Addon) {
        if self.paths.get(&item.path, |saved| saved.is_none()) {
            self.last.set(self.last.get() + 1);
            self.paths.set(&item.path, Some(&item.id));
        }
    }

    fn id(&self, path: &str) -> Result<String> {
        if let Some(id) = self.paths.get(path, |value| value.map(str::to_owned)) {
            return Ok(id);
        }
        let next = self
            .last
            .get()
            .checked_add(1)
            .ok_or("Too many extensions")?;
        Ok(format!("unpacked-{next}"))
    }
}

impl Catalog {
    pub(super) fn load(&self, path: &Path) -> Result<String> {
        self.finish();
        let dir = path.canonicalize()?;
        let path = dir.to_str().ok_or("Invalid extension path")?;
        let items = self.items.borrow();
        if let Some(item) = items.iter().find(|item| item.path == path) {
            return Ok(item.id.clone());
        }
        if items.last().is_some_and(|item| item.origin.is_none()) {
            return Err("Extension load in progress".into());
        }
        drop(items);
        let id = self.installed.id(path)?;
        self.submit(Addon::read(&dir, id.clone())?, false)?;
        Ok(id)
    }

    pub(crate) fn open(dir: &Path, profile: u64, events: Receiver<ProfileEvent>) -> Result<Self> {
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
        let last = Cell::new(remaining.first().map_or(0, |item| item.0));
        let installed = Installed {
            profile,
            paths,
            last,
            remaining: RefCell::new(remaining),
        };
        Ok(Self {
            installed,
            events,
            items: RefCell::default(),
        })
    }

    // The host consumes the tag without exposing the matching Lilo ID. Submit one at a time.
    pub(crate) fn resume(&self) {
        while let Some((n, path)) = self.installed.remaining.borrow_mut().pop() {
            let dir = Path::new(&path);
            if dir.canonicalize().is_ok_and(|canonical| canonical == dir)
                && let Ok(item) = Addon::read(dir, format!("unpacked-{n}"))
                && self.submit(item, true).is_ok()
            {
                break;
            }
        }
    }
}
