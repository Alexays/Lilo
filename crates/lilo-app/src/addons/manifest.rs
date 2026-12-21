use super::{Addon, Path, Result, Value, json};

impl Addon {
    pub(super) fn read(dir: &Path, id: String) -> Result<Self> {
        let path = dir.to_str().ok_or("Invalid extension path")?;
        let manifest = dir.join("manifest.json");
        if manifest.metadata()?.len() > 512 * 1024 {
            return Err("Manifest too large".into());
        }
        let bytes = std::fs::read(manifest)?;
        let manifest = json::parse(&bytes)?;
        // The host applies site access only after load completion. Until Stitch can
        // enforce it at creation, only accept MV3 surfaces without site privileges.
        if manifest.get("manifest_version") != Some(&Value::Int(3))
            || ["host_permissions", "optional_host_permissions", "optional_permissions", "content_scripts"]
                .iter().any(|key| manifest.get(key).is_some_and(|v| !matches!(v, Value::Array(a) if a.is_empty())))
            || manifest.get("permissions").is_some_and(|v| !matches!(v, Value::Array(a) if a.iter().all(|p| p.as_str() == Some("sidePanel"))))
        {
            return Err("Only unpacked MV3 surfaces without site access are supported".into());
        }
        let text = |key| manifest.get(key).and_then(Value::as_str);
        let name = text("name").ok_or("Missing extension name")?;
        let version = text("version").ok_or("Missing extension version")?;
        let entry = |key, field| manifest.get(key)?.get(field)?.as_str();
        let popup = entry("action", "default_popup")
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        if popup.is_none() && entry("side_panel", "default_path").is_none() {
            return Err("Missing popup or side panel".into());
        }
        Ok(Self {
            id,
            path: path.into(),
            name: name.into(),
            version: version.into(),
            popup,
            origin: None,
        })
    }
}
