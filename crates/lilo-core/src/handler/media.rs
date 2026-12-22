//! What pages do beyond their document: sound, capture and sharing, on the tab's row and the sidebar's cards.
use super::{Core, now_ms, sidebar, tabs::write_id};
use crate::{chrome, page};
use lilo_store::{
    favicons,
    history::site_host,
    tabs::{Field, Id},
};
use std::{
    cell::RefCell,
    io::Write as _,
    sync::{Arc, PoisonError, Weak},
};
use stitch_embed::{
    STITCH_ACTIVITY_CAMERA, STITCH_ACTIVITY_MICROPHONE, STITCH_ACTIVITY_SCREEN,
    STITCH_ACTIVITY_SOUND,
};
use stitch_sdk::json;

thread_local! {
    /// The tabs of every profile a card may name, the first to start first.
    static ACTIVE: RefCell<Vec<(Id, Weak<Core>)>> = RefCell::default();
}

/// Tells each window what plays or calls when that changed for it, or `asking` whatever it knows.
pub fn tell(asking: Option<u64>) {
    let active = ACTIVE.with_borrow(Clone::clone);
    let active: Vec<_> = active
        .into_iter()
        .filter_map(|(tab, core)| Some((tab, core.upgrade()?)))
        .collect();
    chrome::tell_media(asking, |window, out| {
        out.extend_from_slice(br#"{"event":"mediaActivity","tabs":["#);
        list(out, &active, window, false);
        out.extend_from_slice(br#"],"calls":["#);
        list(out, &active, window, true);
        out.extend_from_slice(b"]}");
    });
}

fn list(out: &mut Vec<u8>, active: &[(Id, Arc<Core>)], window: u64, calls: bool) {
    let start = out.len();
    for (tab, core) in active {
        let len = out.len();
        if len > start {
            out.push(b',');
        }
        if !core.write_media(out, *tab, window, calls) {
            out.truncate(len);
        }
    }
}

/// The page of `tab` ended.
pub(crate) fn ended(tab: Id) {
    let known = ACTIVE.with_borrow_mut(|active| {
        let before = active.len();
        active.retain(|(id, _)| *id != tab);
        active.len() < before
    });
    if known {
        tell(None);
    }
}

/// The tabs a card names.
pub fn active() -> Vec<Id> {
    ACTIVE.with_borrow(|active| active.iter().map(|&(id, _)| id).collect())
}

/// Whether a card names `tab`.
pub(crate) fn names(tab: Id) -> bool {
    ACTIVE.with_borrow(|active| active.iter().any(|(id, _)| *id == tab))
}

impl Core {
    /// The page of `tab` does what `activity` says (`STITCH_ACTIVITY_*`).
    pub(crate) fn page_activity(self: &Arc<Self>, tab: Id, activity: u32) {
        let now = now_ms() as f64;
        let does = |bit| activity & bit != 0;
        let mut active = false;
        self.patch_runtime(tab, |out| {
            self.runtime().change(tab, out, |r| {
                let captured = r.is_microphone_active || r.is_camera_active || r.is_screen_sharing;
                let played = r.is_audio_playing;
                r.is_audio_playing = does(STITCH_ACTIVITY_SOUND);
                r.is_microphone_active = does(STITCH_ACTIVITY_MICROPHONE);
                r.is_camera_active = does(STITCH_ACTIVITY_CAMERA);
                r.is_screen_sharing = does(STITCH_ACTIVITY_SCREEN);
                let captures = r.is_microphone_active || r.is_camera_active || r.is_screen_sharing;
                if r.is_audio_playing {
                    r.paused_from_card_at = 0.;
                } else if played {
                    r.last_audio_stopped_at = now;
                }
                if captured && !captures {
                    r.last_capture_stopped_at = now;
                }
                active = r.is_audio_playing || captures || r.paused_from_card_at > 0.;
            });
        });
        if active {
            if !names(tab) {
                ACTIVE.with_borrow_mut(|known| known.push((tab, Arc::downgrade(self))));
            }
            tell(None);
        } else {
            ended(tab);
        }
    }

    /// Pauses what `tab` plays. Its card stays, to play it again from its page.
    pub fn pause_media(&self, tab: Id) -> stitch_sdk::Result<()> {
        let Some(view) = page::view(tab).filter(|_| names(tab)) else {
            return Ok(());
        };
        let now = now_ms() as f64;
        self.runtime()
            .change(tab, None, |r| r.paused_from_card_at = now);
        view.pause_media()
    }

    pub fn mute(&self, tab: Id, muted: bool) {
        self.patch_runtime(tab, |out| {
            self.runtime().change(tab, out, |r| r.is_muted = muted);
        });
        if names(tab) {
            tell(None);
        }
    }

    /// Writes `tab` for the call card or the media one. A private space's stay with the windows showing it.
    fn write_media(&self, out: &mut Vec<u8>, tab: Id, window: u64, call: bool) -> bool {
        self.with_tabs(|tabs| {
            let Some(node) = tabs.node(tab) else {
                return false;
            };
            let (space, fields) = (node.space, node.tab());
            let private = tabs.space(space).is_none_or(|s| s.props.private);
            let runtime = self.runtime();
            let (Some(fields), Some(r)) = (fields, runtime.get(tab)) else {
                return false;
            };
            let calls = r.is_microphone_active || r.is_camera_active || r.is_screen_sharing;
            let plays = r.is_audio_playing || r.paused_from_card_at > 0.;
            if !(if call { calls } else { plays })
                || private && tabs.shown_space(window) != Some(space)
            {
                return false;
            }
            out.extend_from_slice(br#"{"id":"#);
            write_id(out, tab);
            out.extend_from_slice(br#","spaceId":"#);
            write_id(out, space);
            out.extend_from_slice(br#","title":"#);
            json::string(out, fields.get(Field::Title).unwrap_or_default());
            let _ = write!(out, r#","muted":{}"#, r.is_muted);
            if call {
                chrome::share::write(out, tab, |shared| {
                    let tab = tabs.node(shared)?.tab()?;
                    Some(tab.get(Field::Title)?.to_owned())
                });
            } else {
                let _ = write!(out, r#","playing":{}"#, r.is_audio_playing);
            }
            drop(runtime);
            out.extend_from_slice(br#","faviconDataURL":"#);
            let site = site_host(fields.get(Field::Url).unwrap_or_default());
            let key = favicons::key(sidebar::partition(tabs, space).as_deref(), &site);
            let mut icons = self.favicons.lock().unwrap_or_else(PoisonError::into_inner);
            match icons.get(&key) {
                Some(icon) => icon.write_data_url(out),
                None => out.extend_from_slice(br#""""#),
            }
            drop(icons);
            out.push(b'}');
            true
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        chrome::{attach, detach, take_posted},
        handler::Opening,
    };

    #[test]
    fn a_card_follows_its_tab_and_one_paused_from_it_stays() {
        let dir = std::env::temp_dir().join(format!("lilo-media-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let core = Arc::new(Core::open(&dir, |_| {}).unwrap());
        core.open_window(71, Opening::Last).unwrap();
        let tab = core.new_tab(71, "https://a.example/", false).unwrap();
        attach(71, stitch_sdk::app::UiPageHandle::from_raw(710));
        let told = || {
            let posted = take_posted().into_iter().map(|(_, event)| event);
            posted
                .filter(|event| event.contains("mediaActivity"))
                .collect::<Vec<_>>()
        };
        core.page_activity(tab, STITCH_ACTIVITY_SOUND);
        core.page_activity(tab, STITCH_ACTIVITY_SOUND);
        let [event] = told().try_into().unwrap();
        assert!(event.contains(r#""playing":true"#) && event.ends_with(r#""calls":[]}"#));
        core.mute(tab, true);
        assert!(told().concat().contains(r#""muted":true"#) && core.sound(tab).1);
        core.runtime()
            .change(tab, None, |r| r.paused_from_card_at = 1.);
        core.page_activity(tab, 0);
        assert!(told().concat().contains(r#""playing":false"#));
        core.page_activity(tab, STITCH_ACTIVITY_CAMERA);
        assert!(told().concat().contains(r#""calls":[{"id""#));
        ended(tab);
        assert_eq!(
            told(),
            [r#"{"event":"mediaActivity","tabs":[],"calls":[]}"#]
        );
        tell(None);
        assert!(told().is_empty());
        tell(Some(71));
        assert_eq!(told().len(), 1);
        detach(71);
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
