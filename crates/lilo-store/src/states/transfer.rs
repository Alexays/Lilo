use super::{States, io};
use std::fs;

use super::plain;

impl States {
    /// Copies every stack of `space` from another store, in place of what a copy cut short left here.
    pub fn copy_space(&mut self, from: &mut Self, space: &str) -> io::Result<()> {
        self.remove_space(space)?;
        let (source, target) = (from.dir.join(space), self.dir.join(space));
        for (_, writer) in from.writers.extract_if(|path, _| path.starts_with(&source)) {
            if writer.pending() {
                writer.sync()?;
            }
        }
        if !source.try_exists()? {
            return Ok(());
        }
        fs::create_dir_all(&target)?;
        for entry in fs::read_dir(&source)? {
            let entry = entry?;
            let name = entry.file_name();
            if name.to_str().is_some_and(plain) {
                let to = target.join(&name);
                fs::hard_link(entry.path(), &to)
                    .or_else(|_| fs::copy(entry.path(), to).map(drop))?;
            }
        }
        stitch_sdk::sync(&fs::File::open(target)?)
    }

    /// Stage a tab's stack under its new space before publishing the tree change.
    /// The caller removes the old name only after the tab log has synced.
    pub fn stage(&mut self, from: &str, to: &str, tab: &str) -> io::Result<bool> {
        if from == to {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let source = self.path(from, tab)?;
        let target = self.path(to, tab)?;
        if let Some(writer) = self.writers.remove(&source)
            && writer.pending()
        {
            writer.sync()?;
        }
        self.set(to, tab, None)?;
        if !source.try_exists()? {
            return Ok(false);
        }
        fs::create_dir_all(self.dir.join(to))?;
        // Checkpoints replace whole files. Linking never lets a later save mutate the old version.
        if fs::hard_link(&source, &target).is_err() {
            self.set(to, tab, Some(&fs::read(source)?))?;
        }
        Ok(true)
    }
}
