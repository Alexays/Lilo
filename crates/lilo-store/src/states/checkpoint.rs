use super::{States, hash, io};
use crate::log::Log;

impl States {
    /// Transfer the latest stack to the shared writer. A newer whole file
    /// supersedes any queued version for this tab.
    pub fn checkpoint(
        &mut self,
        space: &str,
        tab: &str,
        blob: impl AsRef<[u8]> + Into<Vec<u8>>,
    ) -> io::Result<()> {
        let path = self.path(space, tab)?;
        let digest = Some(hash(blob.as_ref()));
        if self.written.get(&path) == Some(&digest) {
            return Ok(());
        }
        let log = match self.writers.entry(path.clone()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                std::fs::create_dir_all(self.dir.join(space))?;
                entry.insert(Log::new(path.clone(), 0))
            }
        };
        log.replace(Vec::new(), blob.into());
        self.written.insert(path, digest);
        Ok(())
    }
}
