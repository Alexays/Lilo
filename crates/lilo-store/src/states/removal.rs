use super::{States, io, not_found_is_none, plain};

impl States {
    pub fn remove_space(&mut self, space: &str) -> io::Result<()> {
        if !plain(space) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let dir = self.dir.join(space);
        self.writers.retain(|path, _| !path.starts_with(&dir));
        not_found_is_none(std::fs::remove_dir_all(&dir))?;
        self.written.retain(|path, _| !path.starts_with(&dir));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removal_forgets_cached_and_cold_histories_only_in_the_target_space() -> io::Result<()> {
        let dir = super::super::tests::temp_dir("remove");
        let mut states = States::open(&dir);
        states.set("a", "cold", Some(b"old"))?;
        let mut states = States::open(&dir);
        states.set("a", "warm", Some(b"same"))?;
        states.set("aa", "warm", Some(b"other"))?;
        for invalid in ["", ".", "..", "a/../aa", "aa.part"] {
            assert!(states.remove_space(invalid).is_err());
        }
        states.remove_space("a")?;
        states.remove_space("a")?;
        states.set("a", "warm", Some(b"same"))?;
        assert_eq!(states.read("a", "cold")?, None);
        assert_eq!(states.read("a", "warm")?.unwrap(), b"same");
        assert_eq!(states.read("aa", "warm")?.unwrap(), b"other");
        std::fs::remove_dir_all(dir)
    }
}
