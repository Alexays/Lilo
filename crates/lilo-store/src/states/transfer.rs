use super::{States, io};
use std::fs;

impl States {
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
