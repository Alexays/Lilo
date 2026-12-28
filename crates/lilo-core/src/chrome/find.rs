use super::{WINDOWS, deliver, send};
use stitch_sdk::json::Value;
use stitch_sdk::{FindOptions, PageState, Result, ViewHandle, json};

#[derive(Default)]
pub(super) struct Search {
    target: Option<(ViewHandle, u64)>,
    query: String,
    match_case: bool,
    active: bool,
}

impl Search {
    fn bind(&mut self, view: ViewHandle) -> Result<()> {
        let state = view.state()?;
        if self.target.is_some_and(|(previous, _)| previous != view) {
            self.stop();
        }
        self.target = Some((view, state.paint_timing().navigation_start_ns));
        Ok(())
    }

    fn stop(&mut self) {
        if let Some((view, _)) = self.target.take()
            && self.active
        {
            let _ = view.find("", FindOptions::default());
        }
        self.active = false;
    }
}

fn update(window: u64, change: impl FnOnce(&mut Search) -> Result<()>) -> Result<()> {
    WINDOWS.with_borrow_mut(|windows| {
        let Some(window) = windows.get_mut(&window) else {
            return Ok(());
        };
        change(&mut window.search)
    })
}

pub fn show(window: u64, view: Option<ViewHandle>) -> Result<()> {
    if let Some(view) = view {
        update(window, |s| s.bind(view))?;
    }
    send(window, br#"{"event":"toggleFindBar"}"#);
    Ok(())
}

pub fn command(
    window: u64,
    view: Option<ViewHandle>,
    action: &str,
    payload: &Value<'_>,
) -> Result<()> {
    if action == "dismissFind" {
        return update(window, |s| {
            s.stop();
            Ok(())
        });
    }
    let backward = action == "findPrevious";
    let Some(view) = view else {
        if action == "findInPage" {
            return Ok(());
        }
        send(
            window,
            if backward {
                br#"{"event":"findStep","forward":false}"#
            } else {
                br#"{"event":"findStep","forward":true}"#
            },
        );
        return Ok(());
    };
    update(window, |s| {
        if action == "findInPage" {
            let text = payload
                .get("query")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if text.trim().is_empty() {
                s.stop();
                return Ok(());
            }
            text.clone_into(&mut s.query);
            s.match_case = payload.get("caseSensitive").is_some_and(Value::truthy);
        }
        if s.query.is_empty() {
            return Ok(());
        }
        s.bind(view)?;
        view.find(
            &s.query,
            FindOptions {
                backward,
                match_case: s.match_case,
                keep_selection: false,
            },
        )?;
        s.active = true;
        Ok(())
    })
}

pub(crate) fn changed(view: ViewHandle, state: &PageState, changes: u32) {
    WINDOWS.with_borrow_mut(|windows| {
        for window in windows.values_mut() {
            let s = &mut window.search;
            let Some((target, start)) = s.target else { continue };
            if target != view { continue; }
            if start != state.paint_timing().navigation_start_ns {
                s.target = None;
                s.active = false;
                deliver(window.page, r#"{"event":"findPageCommitted","closeFindBar":true}"#);
            } else if changes & stitch_embed::STITCH_CHANGED_FIND != 0 && s.active {
                let (count, index, _) = state.find();
                let mut event = format!(r#"{{"event":"findInPageResult","matchFound":{},"matchCount":{count},"matchIndex":{index},"query":"#, count > 0).into_bytes();
                json::string(&mut event, &s.query);
                event.push(b'}');
                if let Ok(text) = std::str::from_utf8(&event) {
                    deliver(window.page, text);
                }
            }
        }
    });
}
