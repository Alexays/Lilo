//! Per-tab in-memory runtime overlay owned by `lilo-core`: audio, mute, capture, popup/security badges,
//! terminal/agent status, and unread indicators. Never hits disk or SQLite; mutations diff against the
//! stored entry and emit exact `browserStatePatch` frames to windows showing the affected space.

use std::collections::HashMap;
use std::io::Write as _;

use lilo_store::tabs::Id;
use stitch_sdk::json::{self, Value};

fn sanitize_f64(value: f64) -> f64 {
    if value == 0.0 || !value.is_finite() {
        0.0
    } else {
        value
    }
}

fn f64_of(payload: &Value<'_>, key: &str) -> Option<f64> {
    match payload.get(key)? {
        Value::Null => Some(0.0),
        value => value.as_f64().map(sanitize_f64),
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "counts and exit codes fit in i64"
)]
fn i64_of(payload: &Value<'_>, key: &str) -> Option<i64> {
    match payload.get(key)? {
        Value::Null => Some(0),
        value => value.as_f64().filter(|n| n.is_finite()).map(|n| n as i64),
    }
}

fn str_of<'v>(payload: &'v Value<'_>, key: &str) -> Option<&'v str> {
    match payload.get(key)? {
        Value::Null => Some(""),
        value => value.as_str(),
    }
}

fn bool_of(payload: &Value<'_>, key: &str) -> Option<bool> {
    payload.get(key).map(Value::truthy)
}

fn write_bool(out: &mut Vec<u8>, key: &str, value: bool) {
    out.push(b',');
    json::string(out, key);
    out.extend_from_slice(if value { b":true" } else { b":false" });
}

fn write_str(out: &mut Vec<u8>, key: &str, value: &str) {
    out.push(b',');
    json::string(out, key);
    out.push(b':');
    json::string(out, value);
}

fn write_i64(out: &mut Vec<u8>, key: &str, value: i64) {
    out.push(b',');
    json::string(out, key);
    out.push(b':');
    let _ = write!(out, "{value}");
}

fn write_f64(out: &mut Vec<u8>, key: &str, value: f64) {
    out.push(b',');
    json::string(out, key);
    out.push(b':');
    json::number(out, value);
}

/// All in-memory per-tab runtime state kept by `lilo-core`.
#[derive(Clone, Debug, Default, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors the 13 independent boolean runtime flags of a browser tab"
)]
pub struct TabRuntime {
    pub is_audio_playing: bool,
    pub is_muted: bool,
    pub is_microphone_active: bool,
    pub is_microphone_muted: bool,
    pub is_camera_active: bool,
    pub is_screen_sharing: bool,
    pub has_popup: bool,
    pub has_blocked_popup: bool,
    pub is_on_stitch: bool,
    pub is_not_secure: bool,
    pub has_unread_output: bool,
    pub has_unread_notification: bool,
    pub is_agent_controlled: bool,
    pub git_branch: String,
    pub project: String,
    pub diff_added: i64,
    pub diff_removed: i64,
    pub terminal_state: String,
    pub terminal_command: String,
    pub terminal_started_at: f64,
    pub terminal_exit_code: i64,
    pub terminal_duration: f64,
    pub awaiting_input_since: f64,
    pub paused_from_card_at: f64,
    pub last_active_at: f64,
    pub last_audio_stopped_at: f64,
    pub last_capture_stopped_at: f64,
}

/// Grace windows (in milliseconds) governing tab freeze/discard protection.
#[derive(Clone, Copy, Debug)]
pub struct GracePeriods {
    pub audio_ms: f64,
    pub capture_ms: f64,
    pub restoration_ms: f64,
    pub card_pause_ms: f64,
}

impl Default for GracePeriods {
    fn default() -> Self {
        Self {
            audio_ms: 30_000.0,
            capture_ms: 30_000.0,
            restoration_ms: 10_000.0,
            card_pause_ms: 1_800_000.0,
        }
    }
}

impl TabRuntime {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    fn apply_payload(&mut self, payload: &Value<'_>) {
        macro_rules! apply_bool {
            ($key:literal, $field:ident) => {
                if let Some(v) = bool_of(payload, $key) {
                    self.$field = v;
                }
            };
        }
        macro_rules! apply_str {
            ($key:literal, $field:ident) => {
                if let Some(v) = str_of(payload, $key) {
                    if self.$field != v {
                        self.$field.clear();
                        self.$field.push_str(v);
                    }
                }
            };
        }
        macro_rules! apply_i64 {
            ($key:literal, $field:ident) => {
                if let Some(v) = i64_of(payload, $key) {
                    self.$field = v;
                }
            };
        }
        macro_rules! apply_f64 {
            ($key:literal, $field:ident) => {
                if let Some(v) = f64_of(payload, $key) {
                    self.$field = v;
                }
            };
        }

        apply_bool!("isAudioPlaying", is_audio_playing);
        apply_bool!("isMuted", is_muted);
        apply_bool!("isMicrophoneActive", is_microphone_active);
        apply_bool!("isMicrophoneMuted", is_microphone_muted);
        apply_bool!("isCameraActive", is_camera_active);
        apply_bool!("isScreenSharing", is_screen_sharing);
        apply_bool!("hasPopup", has_popup);
        apply_bool!("hasBlockedPopup", has_blocked_popup);
        apply_bool!("isOnStitch", is_on_stitch);
        apply_bool!("isNotSecure", is_not_secure);
        apply_bool!("hasUnreadOutput", has_unread_output);
        apply_bool!("hasUnreadNotification", has_unread_notification);
        apply_bool!("isAgentControlled", is_agent_controlled);
        apply_str!("gitBranch", git_branch);
        apply_str!("project", project);
        apply_i64!("diffAdded", diff_added);
        apply_i64!("diffRemoved", diff_removed);
        apply_str!("terminalState", terminal_state);
        apply_str!("terminalCommand", terminal_command);
        apply_f64!("terminalStartedAt", terminal_started_at);
        apply_i64!("terminalExitCode", terminal_exit_code);
        apply_f64!("terminalDuration", terminal_duration);
        apply_f64!("awaitingInputSince", awaiting_input_since);
        apply_f64!("pausedFromCardAt", paused_from_card_at);
        apply_f64!("lastActiveAt", last_active_at);
        apply_f64!("lastAudioStoppedAt", last_audio_stopped_at);
        apply_f64!("lastCaptureStoppedAt", last_capture_stopped_at);
    }

    /// Evaluates whether a tab is protected from freezing (`freezing == true`) or discarding (`freezing == false`).
    pub fn is_protected(
        &self,
        never_sleep: bool,
        restoring_at_ms: Option<f64>,
        now_ms: f64,
        grace: &GracePeriods,
        freezing: bool,
    ) -> bool {
        if self.is_agent_controlled || never_sleep {
            return true;
        }
        if (self.is_audio_playing && !(freezing && self.is_muted))
            || (self.paused_from_card_at > 0.0
                && now_ms - self.paused_from_card_at <= grace.card_pause_ms)
            || (self.last_audio_stopped_at > 0.0
                && now_ms - self.last_audio_stopped_at <= grace.audio_ms)
        {
            return true;
        }
        if self.is_microphone_active
            || self.is_camera_active
            || self.is_screen_sharing
            || (self.last_capture_stopped_at > 0.0
                && now_ms - self.last_capture_stopped_at <= grace.capture_ms)
        {
            return true;
        }
        restoring_at_ms.is_some_and(|at| now_ms - at <= grace.restoration_ms)
    }

    /// Appends only the chrome-visible fields that differ from `prev` into `out`.
    fn write_diff(&self, prev: &Self, out: &mut Vec<u8>) {
        macro_rules! diff_bool {
            ($key:literal, $field:ident) => {
                if self.$field != prev.$field {
                    write_bool(out, $key, self.$field);
                }
            };
        }
        macro_rules! diff_str {
            ($key:literal, $field:ident) => {
                if self.$field != prev.$field {
                    write_str(out, $key, &self.$field);
                }
            };
        }
        macro_rules! diff_i64 {
            ($key:literal, $field:ident) => {
                if self.$field != prev.$field {
                    write_i64(out, $key, self.$field);
                }
            };
        }
        macro_rules! diff_f64 {
            ($key:literal, $field:ident) => {
                if self.$field.to_bits() != prev.$field.to_bits() {
                    write_f64(out, $key, self.$field);
                }
            };
        }

        diff_bool!("isAudioPlaying", is_audio_playing);
        diff_bool!("isMuted", is_muted);
        diff_bool!("isMicrophoneActive", is_microphone_active);
        diff_bool!("isMicrophoneMuted", is_microphone_muted);
        diff_bool!("isCameraActive", is_camera_active);
        diff_bool!("isScreenSharing", is_screen_sharing);
        diff_bool!("hasPopup", has_popup);
        diff_bool!("hasBlockedPopup", has_blocked_popup);
        diff_bool!("isOnStitch", is_on_stitch);
        diff_bool!("isNotSecure", is_not_secure);
        diff_bool!("hasUnreadOutput", has_unread_output);
        diff_bool!("hasUnreadNotification", has_unread_notification);
        diff_str!("gitBranch", git_branch);
        diff_str!("project", project);
        diff_i64!("diffAdded", diff_added);
        diff_i64!("diffRemoved", diff_removed);
        diff_str!("terminalState", terminal_state);
        diff_str!("terminalCommand", terminal_command);
        diff_f64!("terminalStartedAt", terminal_started_at);
        diff_i64!("terminalExitCode", terminal_exit_code);
        diff_f64!("terminalDuration", terminal_duration);
        diff_f64!("awaitingInputSince", awaiting_input_since);
    }

    /// Appends all non-default chrome-visible fields for full snapshots.
    fn write_snapshot(&self, out: &mut Vec<u8>) {
        self.write_diff(&Self::default(), out);
    }
}

/// Flat in-memory map of per-tab runtime overlays for a profile.
#[derive(Debug, Default)]
pub struct Overlay {
    tabs: HashMap<Id, TabRuntime>,
}

impl Overlay {
    /// Discard keeps user and agent flags. A hidden space needs only the new state.
    pub(super) fn update(
        &mut self,
        id: Id,
        payload: Option<&Value<'_>>,
        diff: Option<&mut Vec<u8>>,
    ) {
        self.change(id, diff, |runtime| {
            if let Some(payload) = payload {
                runtime.apply_payload(payload);
            } else {
                *runtime = TabRuntime {
                    is_muted: runtime.is_muted,
                    is_agent_controlled: runtime.is_agent_controlled,
                    paused_from_card_at: runtime.paused_from_card_at,
                    ..TabRuntime::default()
                };
            }
        });
    }

    pub(super) fn change(
        &mut self,
        id: Id,
        diff: Option<&mut Vec<u8>>,
        change: impl FnOnce(&mut TabRuntime),
    ) {
        let empty = TabRuntime::default();
        let prev = self.tabs.get(&id).unwrap_or(&empty);
        let mut next = prev.clone();
        change(&mut next);
        if let Some(out) = diff {
            next.write_diff(prev, out);
        }
        if next.is_empty() {
            self.tabs.remove(&id);
        } else {
            self.tabs.insert(id, next);
        }
    }

    /// Drops all runtime state for a closed or forgotten tab.
    pub fn remove(&mut self, id: Id) {
        self.tabs.remove(&id);
    }

    /// Returns the runtime overlay for `id`, if any non-default state is stored.
    pub fn get(&self, id: Id) -> Option<&TabRuntime> {
        self.tabs.get(&id)
    }

    /// Computes `(freeze_protected, discard_protected, idle_discard_protected, last_active_at_ms)` for `id`.
    pub fn lifecycle_flags(
        &self,
        id: Id,
        never_sleep: bool,
        is_pinned: bool,
        restoring_at_ms: Option<f64>,
        now_ms: f64,
        grace: &GracePeriods,
    ) -> (bool, bool, bool, f64) {
        let default = TabRuntime::default();
        let rt = self.tabs.get(&id).unwrap_or(&default);
        let freeze_protected = rt.is_protected(never_sleep, restoring_at_ms, now_ms, grace, true);
        let discard_protected = rt.is_protected(never_sleep, restoring_at_ms, now_ms, grace, false);
        let idle_discard_protected = discard_protected || is_pinned;
        (
            freeze_protected,
            discard_protected,
            idle_discard_protected,
            rt.last_active_at,
        )
    }

    /// Returns the tab's runtime git branch when non-empty (recorded when a terminal closes).
    pub fn git_branch(&self, id: Id) -> Option<&str> {
        self.tabs
            .get(&id)
            .map(|r| r.git_branch.as_str())
            .filter(|branch| !branch.is_empty())
    }

    /// Appends non-default chrome-visible runtime fields of `id` into a `tab_snapshot` JSON object.
    pub fn write_snapshot(&self, out: &mut Vec<u8>, id: Id) {
        if let Some(runtime) = self.tabs.get(&id) {
            runtime.write_snapshot(out);
        }
    }

    /// In-memory `lastActiveAt` timestamp (ms since 1970) for `id`, or `0.0` when unset.
    pub fn last_active_at(&self, id: Id) -> f64 {
        self.tabs.get(&id).map_or(0.0, |r| r.last_active_at)
    }
}

#[cfg(test)]
mod tests {
    use crate::chrome::{attach, detach, take_posted};
    use crate::handler::{Core, Opening, tabs::parse_id};

    fn call(core: &Core, action: &str, payload: &str) -> String {
        let message = format!(r#"{{"action":"{action}","payload":{payload}}}"#);
        String::from_utf8(core.handle(message.as_bytes())).unwrap()
    }

    fn temp_dir(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("lilo-runtime-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn dir_snapshot(dir: &std::path::Path) -> Vec<(String, Vec<u8>)> {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.path().is_file())
            .map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let bytes = std::fs::read(entry.path()).unwrap();
                (name, bytes)
            })
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        entries
    }

    #[test]
    fn runtime_updates_ignore_closed_tabs() {
        let dir = temp_dir("late");
        let core = Core::open(&dir, |_| {}).unwrap();
        core.open_window(41, Opening::Last).unwrap();
        let tab = core.new_tab(41, "https://example.com", false).unwrap();
        core.edit_tabs(|tabs, now| tabs.close(tab, true, &[], now))
            .unwrap();
        call(
            &core,
            "tabs.runtime",
            &format!(
                r#"{{"tab":"{}","isMuted":true}}"#,
                crate::handler::tabs::format_id(tab)
            ),
        );
        assert!(!core.runtime.lock().unwrap().tabs.contains_key(&tab));
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_terminal_runs_on_asleep_and_comes_back_closed_with_its_branch() {
        use lilo_store::tabs::{Field, Section, Tab};
        let dir = temp_dir("terminal");
        let core = Core::open(&dir, |_| {}).unwrap();
        core.open_window(41, Opening::Last).unwrap();
        let page = core.new_tab(41, "https://example.com", false).unwrap();
        let terminal = core
            .edit_tabs(|tabs, now| {
                let space = tabs.shown_space(41).unwrap();
                let mut tab = Tab::default();
                tab.set(Field::Kind, Some("terminal"));
                tab.set(Field::Title, Some("project"));
                let id = tabs.fresh_id();
                tabs.create_tab(space, id, tab, Section::Unpinned, None, now)?;
                Ok(id)
            })
            .unwrap();
        for tab in [page, terminal] {
            let tab = crate::handler::tabs::format_id(tab);
            let runtime = format!(r#"{{"tab":"{tab}","gitBranch":"main"}}"#);
            call(&core, "tabs.runtime", &runtime);
        }
        core.sleep(&[page, terminal]).unwrap();
        assert_eq!(core.runtime().git_branch(page).unwrap_or_default(), "");
        assert_eq!(core.runtime().git_branch(terminal), Some("main"));

        core.close_tabs(41, [terminal]).unwrap().unwrap();
        let (entry, title) = core.closed_entries(41).remove(0);
        assert_eq!(title, "project");
        assert!(core.restore_closed(41, Some(entry)).unwrap().is_some());
        core.with_tabs(|tabs| {
            let tab = tabs.node(terminal).unwrap().tab().unwrap();
            assert_eq!(tab.get(Field::GitBranch), Some("main"));
        });
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn runtime_updates_emit_exact_patches_with_zero_disk_writes_and_survive_full_state() {
        let dir = temp_dir("exact");
        let core = Core::open(&dir, |_| {}).unwrap();
        let space = "11111111-1111-1111-1111-111111111111";
        let tab = "22222222-2222-2222-2222-222222222222";
        attach(41, stitch_sdk::app::UiPageHandle::from_raw(410));
        call(&core, "spaces.put", &format!(r#"{{"id":"{space}"}}"#));
        core.edit_tabs(|tabs, _| {
            tabs.show(41, parse_id(space));
            tabs.put_space_props(2, lilo_store::tabs::SpaceProps::default());
            tabs.show(42, Some(2));
            Ok(())
        })
        .unwrap();
        attach(42, stitch_sdk::app::UiPageHandle::from_raw(420));
        call(
            &core,
            "tabs.create",
            &format!(
                r#"{{"space":"{space}","tab":{{"id":"{tab}","url":"https://a.example/","title":"A"}}}}"#
            ),
        );
        lilo_store::drain();
        let _ = take_posted();
        let disk_before = dir_snapshot(&dir);

        // First runtime update emits ONLY the changed chrome fields; non-chrome fields emit nothing extra.
        assert_eq!(
            call(
                &core,
                "tabs.runtime",
                &format!(
                    r#"{{"tab":"{tab}","isAudioPlaying":true,"isMuted":true,"hasBlockedPopup":true,"isNotSecure":true,"hasPopup":true,"hasUnreadNotification":true,"hasUnreadOutput":true,"awaitingInputSince":1700000000000,"isAgentControlled":true,"pausedFromCardAt":1700000001000,"project":"lilo","gitBranch":"main"}}"#
                ),
            ),
            ""
        );
        let posted = take_posted();
        assert_eq!(
            posted.len(),
            1,
            "only the visible space receives a patch: {posted:?}"
        );
        assert_eq!(posted[0].0, 410);
        let patch = &posted[0].1;
        assert!(patch.contains(r#""event":"browserStatePatch""#), "{patch}");
        assert!(patch.contains(r#""isAudioPlaying":true"#), "{patch}");
        assert!(patch.contains(r#""isMuted":true"#), "{patch}");
        assert!(patch.contains(r#""hasBlockedPopup":true"#), "{patch}");
        assert!(patch.contains(r#""isNotSecure":true"#), "{patch}");
        assert!(patch.contains(r#""hasPopup":true"#), "{patch}");
        assert!(patch.contains(r#""hasUnreadNotification":true"#), "{patch}");
        assert!(patch.contains(r#""hasUnreadOutput":true"#), "{patch}");
        assert!(patch.contains(r#""project":"lilo""#), "{patch}");
        assert!(patch.contains(r#""gitBranch":"main""#), "{patch}");
        assert!(
            !patch.contains("isAgentControlled") && !patch.contains("pausedFromCardAt"),
            "non-chrome flags stay out of chrome patches: {patch}"
        );

        // Sending identical values emits ZERO patches.
        call(
            &core,
            "tabs.runtime",
            &format!(r#"{{"tab":"{tab}","isAudioPlaying":true,"project":"lilo"}}"#),
        );
        assert!(take_posted().is_empty(), "unchanged runtime must not emit");

        // Changing a single field emits ONLY that field and `id`.
        call(
            &core,
            "tabs.runtime",
            &format!(r#"{{"tab":"{tab}","isAudioPlaying":false}}"#),
        );
        let single = take_posted();
        assert_eq!(single.len(), 1);
        assert!(
            single[0].1.contains(&format!(
                r#""tab":{{"id":"{tab}","isAudioPlaying":false}}}}"#
            )),
            "{}",
            single[0].1
        );

        core.post_space(41, parse_id(space).unwrap(), None);
        let full = take_posted();
        assert_eq!(full.len(), 1);
        assert!(full[0].1.contains(r#""isMuted":true"#), "{}", full[0].1);
        assert!(full[0].1.contains(r#""project":"lilo""#), "{}", full[0].1);
        assert!(!full[0].1.contains(r#""isAudioPlaying""#), "{}", full[0].1);

        let initial = core.initial_state(41, parse_id(space).unwrap()).unwrap();
        assert!(initial.contains(r#""isMuted":true"#), "{initial}");
        assert!(initial.contains(r#""project":"lilo""#), "{initial}");

        // Discard resets transient fields while preserving `isMuted`, `isAgentControlled`, `pausedFromCardAt`.
        call(
            &core,
            "tabs.runtimeDiscard",
            &format!(r#"{{"tab":"{tab}"}}"#),
        );
        let discarded = take_posted();
        assert_eq!(discarded.len(), 1);
        assert!(
            discarded[0].1.contains(r#""hasBlockedPopup":false"#)
                && discarded[0].1.contains(r#""project":"""#)
                && !discarded[0].1.contains(r#""isMuted""#),
            "{}",
            discarded[0].1
        );
        let id = parse_id(tab).unwrap();
        let runtime = || core.runtime.lock().unwrap().tabs.get(&id).cloned();
        assert_eq!(
            runtime(),
            Some(super::TabRuntime {
                is_muted: true,
                is_agent_controlled: true,
                paused_from_card_at: 1_700_000_001_000.0,
                ..super::TabRuntime::default()
            })
        );

        // Zero disk/log writes occurred during all runtime operations!
        lilo_store::drain();
        assert_eq!(
            dir_snapshot(&dir),
            disk_before,
            "runtime updates must never write to disk"
        );

        // Closing the tab records its gitBranch (if set) and drops its runtime overlay.
        call(
            &core,
            "tabs.runtime",
            &format!(r#"{{"tab":"{tab}","gitBranch":"feat/pure-rust"}}"#),
        );
        let _ = take_posted();
        call(
            &core,
            "tabs.close",
            &format!(r#"{{"tab":"{tab}","record":true}}"#),
        );
        assert_eq!(runtime(), None);
        detach(42);
        let closed = call(&core, "closed.list", "{}");
        assert!(
            closed.contains(r#""gitBranch":"feat/pure-rust""#),
            "closed terminal record keeps gitBranch from runtime overlay: {closed}"
        );

        detach(41);
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn tabs_lifecycle_evaluates_protections_grace_periods_notifications_and_timestamps_in_memory() {
        let dir = temp_dir("lifecycle");
        let core = Core::open(&dir, |_| {}).unwrap();
        let space = "11111111-1111-1111-1111-111111111111";
        let private_space = "11111111-1111-1111-1111-111111111122";
        let t_muted_audio = "22222222-2222-2222-2222-222222222201";
        let t_audio_grace = "22222222-2222-2222-2222-222222222202";
        let t_capture_grace = "22222222-2222-2222-2222-222222222203";
        let t_pinned_notify = "22222222-2222-2222-2222-222222222204";
        let t_restoring = "22222222-2222-2222-2222-222222222205";
        let t_private_notify = "22222222-2222-2222-2222-222222222206";
        let t_never_sleep = "22222222-2222-2222-2222-222222222207";

        call(&core, "spaces.put", &format!(r#"{{"id":"{space}"}}"#));
        call(
            &core,
            "spaces.put",
            &format!(r#"{{"id":"{private_space}","isPrivate":true}}"#),
        );
        core.remember_permission(None, "https://notify.example", "notifications", true);
        for (sp, id, url, extra) in [
            (space, t_muted_audio, "https://a.example/", ""),
            (space, t_audio_grace, "https://b.example/", ""),
            (space, t_capture_grace, "https://c.example/", ""),
            (
                space,
                t_pinned_notify,
                "https://notify.example:443/inbox",
                r#","isPinned":true"#,
            ),
            (space, t_restoring, "https://e.example/", ""),
            (
                space,
                t_never_sleep,
                "https://f.example/",
                r#","neverSleep":true"#,
            ),
            (
                private_space,
                t_private_notify,
                "https://notify.example/private",
                "",
            ),
        ] {
            call(
                &core,
                "tabs.create",
                &format!(
                    r#"{{"space":"{sp}","tab":{{"id":"{id}","url":"{url}","title":"T"{extra}}}}}"#
                ),
            );
        }
        lilo_store::drain();
        let disk_before = dir_snapshot(&dir);
        let _ = take_posted();

        let now = 1_700_000_100_000.0_f64;
        // Muted audio: can freeze (freezeProtected=false), cannot discard (discardProtected=true).
        call(
            &core,
            "tabs.runtime",
            &format!(
                r#"{{"tab":"{t_muted_audio}","isAudioPlaying":true,"isMuted":true,"lastActiveAt":1700000050000}}"#
            ),
        );
        // Audio stopped 15s ago (within 30s grace).
        call(
            &core,
            "tabs.runtime",
            &format!(r#"{{"tab":"{t_audio_grace}","lastAudioStoppedAt":1700000085000}}"#),
        );
        // Capture stopped 45s ago (past 30s grace -> unprotected).
        call(
            &core,
            "tabs.runtime",
            &format!(r#"{{"tab":"{t_capture_grace}","lastCaptureStoppedAt":1700000055000}}"#),
        );
        // Timestamps never emit chrome patches.
        let _ = take_posted();
        call(
            &core,
            "tabs.runtime",
            &format!(r#"{{"tab":"{t_pinned_notify}","lastActiveAt":1700000090000}}"#),
        );
        assert!(
            take_posted().is_empty(),
            "lastActiveAt must not emit chrome browserStatePatch"
        );

        let reply = call(
            &core,
            "tabs.lifecycle",
            &format!(
                r#"{{"spaces":["{space}","{private_space}"],"tabs":["{t_muted_audio}","{t_audio_grace}","{t_capture_grace}","{t_pinned_notify}","{t_restoring}","{t_never_sleep}","{t_private_notify}"],"now":{now},"restoring":{{"{t_restoring}":1700000095000}}}}"#
            ),
        );
        let parsed = stitch_sdk::json::parse(&reply).unwrap();
        let spaces = parsed.as_array().unwrap();
        assert_eq!(spaces.len(), 2);

        let find = |sp_idx: usize, id: &str| {
            spaces[sp_idx]
                .get("tabs")
                .and_then(stitch_sdk::json::Value::as_array)
                .unwrap()
                .iter()
                .find(|t| t.get("id").and_then(stitch_sdk::json::Value::as_str) == Some(id))
                .unwrap()
        };
        let b = |row: &stitch_sdk::json::Value<'_>, key: &str| {
            row.get(key).is_some_and(stitch_sdk::json::Value::truthy)
        };

        let muted = find(0, t_muted_audio);
        assert!(!b(muted, "freezeProtected"));
        assert!(b(muted, "discardProtected"));
        assert!(b(muted, "idleDiscardProtected"));
        assert_eq!(
            muted
                .get("lastActiveAt")
                .and_then(stitch_sdk::json::Value::as_f64),
            Some(1_700_000_050_000.0)
        );

        let audio_grace = find(0, t_audio_grace);
        assert!(b(audio_grace, "freezeProtected"));
        assert!(b(audio_grace, "discardProtected"));

        let capture_expired = find(0, t_capture_grace);
        assert!(!b(capture_expired, "freezeProtected"));
        assert!(!b(capture_expired, "discardProtected"));

        let pinned_notify = find(0, t_pinned_notify);
        assert!(!b(pinned_notify, "freezeProtected"));
        assert!(!b(pinned_notify, "discardProtected"));
        assert!(b(pinned_notify, "idleDiscardProtected"));
        assert!(b(pinned_notify, "allowsNotifications"));

        let restoring = find(0, t_restoring);
        assert!(b(restoring, "freezeProtected"));
        assert!(b(restoring, "discardProtected"));

        let never_sleep = find(0, t_never_sleep);
        assert!(b(never_sleep, "freezeProtected"));
        assert!(b(never_sleep, "discardProtected"));

        // Private spaces never inherit profile notification permissions.
        let private_notify = find(1, t_private_notify);
        assert!(!b(private_notify, "allowsNotifications"));

        // Zero disk writes occurred during runtime timestamp updates and tabs.lifecycle query.
        lilo_store::drain();
        assert_eq!(dir_snapshot(&dir), disk_before);

        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
