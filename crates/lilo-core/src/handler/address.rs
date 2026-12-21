use super::{Core, PoisonError, Value};

impl Core {
    /// Only an explicitly typed bare HTTPS host can follow a known www destination.
    pub fn typed_destination(&self, url: &str, payload: &Value<'_>) -> Option<String> {
        if !matches!(payload.get("typed"), Some(Value::Bool(true))) {
            return None;
        }
        let authority = url.strip_prefix("https://")?;
        let host = authority.strip_suffix('/').unwrap_or(authority);
        if host.is_empty()
            || host
                .get(..4)
                .is_some_and(|s| s.eq_ignore_ascii_case("www."))
            || !host
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '.'))
        {
            return None;
        }
        self.history
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .www_site(host)
    }
}
