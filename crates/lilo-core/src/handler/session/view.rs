use super::{Core, Field, Id, format_id, page};
use std::sync::Arc;
use stitch_sdk::{ProfileHandle, ViewConfig, ViewHandle, ViewState};

impl Core {
    pub fn view_for(
        self: &Arc<Self>,
        id: Id,
        context: impl FnOnce(Option<Id>) -> stitch_sdk::Result<(ProfileHandle, ViewState)>,
    ) -> stitch_sdk::Result<Option<ViewHandle>> {
        if let Some(view) = page::view(id) {
            return Ok(Some(view));
        }
        let Some((space, private, url)) = self.with_tabs(|tabs| {
            // Selected or not, a tab in a locked folder never loads.
            let node = tabs.node(id).filter(|_| !tabs.locked(id))?;
            let url = node.tab()?.get(Field::Url).filter(|url| !url.is_empty())?;
            Some((
                node.space,
                tabs.space(node.space)?.props.private,
                url.to_owned(),
            ))
        }) else {
            return Ok(None);
        };
        let (profile, mut state) = context(private.then_some(space))?;
        let history = if private {
            None
        } else {
            self.states()
                .read(&format_id(space), &format_id(id))
                .unwrap_or_default()
        };
        state.requests.permission = true;
        state.requests.geolocation = true;
        let config = ViewConfig::new(profile, &url, state);
        let restore = config.session_state_if_current(history.as_deref().unwrap_or_default());
        let attached = !restore.session_state.is_empty();
        let view = match page::Hosted::new(self, &restore) {
            Err(stitch_sdk::Error::Invalid) if attached => page::Hosted::new(self, &config)?,
            result => result?,
        };
        Ok(Some(page::attach(id, view)))
    }
}
