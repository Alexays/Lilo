use std::{ffi::OsString, io, path::PathBuf};

pub fn fresh(dir: Option<OsString>) -> io::Result<PathBuf> {
    let path = dir.map(PathBuf::from).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a new benchmark directory",
        )
    })?;
    std::fs::create_dir(&path)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn benchmarks_never_replace_existing_data() {
        assert_eq!(fresh(None).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        let path = std::env::temp_dir().join(format!("lilo-bench-dir-{}", std::process::id()));
        let target = || Some(path.as_os_str().to_owned());
        assert_eq!(fresh(target()).unwrap(), path);
        std::fs::write(path.join("keep"), "fixture").unwrap();
        assert_eq!(
            fresh(target()).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(std::fs::read(path.join("keep")).unwrap(), b"fixture");
        std::fs::remove_dir_all(path).unwrap();
    }
}
