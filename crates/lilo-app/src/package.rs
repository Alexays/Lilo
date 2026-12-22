//! The files shipped with Lilo, and what its package says of the build (scripts/package-app-rs.sh).
use super::{Result, json};
use lilo_core::update::Installed;
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};

#[derive(Debug)]
pub struct Package {
    pub version: String,
    /// Holds the interface, `chrome-ui`.
    pub resources: PathBuf,
    /// The default data folder, inside the home folder.
    pub data: PathBuf,
    /// `None` where no feed replaces this build.
    pub installed: Option<Installed>,
}

impl Package {
    /// The package around the running program, else the source tree's build.
    pub fn open() -> Result<Self> {
        let program = std::env::current_exe()?.canonicalize()?;
        let shipped = program.with_file_name("../Resources");
        match std::fs::read(shipped.join("package.json")) {
            Ok(about) => Self::read(shipped.canonicalize()?, &about),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self {
                version: env!("CARGO_PKG_VERSION").into(),
                resources: Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../build")
                    .canonicalize()?,
                data: ".lilo".into(),
                installed: None,
            }),
            Err(error) => Err(error.into()),
        }
    }

    fn read(resources: PathBuf, about: &[u8]) -> Result<Self> {
        let about = json::parse(about)?;
        let text = |name: &str| {
            let value = about.get(name).and_then(json::Value::as_str);
            value.ok_or_else(|| format!("package.json has no {name}"))
        };
        Ok(Self {
            version: text("version")?.into(),
            resources,
            data: text("data")?.into(),
            installed: Installed::read(&about)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_names_its_data_folder() {
        let read = |about: &str| Package::read("/shipped".into(), about.as_bytes());
        let package = read(r#"{"version":"1.2","build":3,"data":"Data/Example"}"#).unwrap();
        assert_eq!(package.version, "1.2");
        assert_eq!(package.data, Path::new("Data/Example"));
        assert!(package.installed.is_none());
        assert!(read(r#"{"version":"1.2","build":3}"#).is_err());
        assert!(read("").is_err());
    }
}
