//! Per-tab in-memory runtime overlay owned by `lilo-core`: audio, mute, capture, popup/security badges,
//! terminal/agent status, and unread indicators. Never hits disk or SQLite; mutations diff against the
//! stored entry and emit exact `browserStatePatch` frames straight to every attached chrome window.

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
    }

    /// Appends only the chrome-visible fields that differ from `prev` into `out`; returns true if any changed.
    fn write_diff(&self, prev: &Self, out: &mut Vec<u8>) -> bool {
        let start = out.len();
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
        out.len() != start
    }

    /// Appends all non-default chrome-visible fields for full snapshots (`tabs.state`, `tabs.initialState`, `upsertTabs`).
    fn write_snapshot(&self, out: &mut Vec<u8>) {
        let _ = self.write_diff(&Self::default(), out);
    }

    /// Writes every non-default runtime field (including non-chrome flags) as a JSON object for inspection/tests.
    fn write_object(&self, out: &mut Vec<u8>) {
        let mut inner = Vec::new();
        self.write_snapshot(&mut inner);
        if self.is_agent_controlled {
            write_bool(&mut inner, "isAgentControlled", true);
        }
        if self.paused_from_card_at != 0.0 {
            write_f64(&mut inner, "pausedFromCardAt", self.paused_from_card_at);
        }
        out.push(b'{');
        if !inner.is_empty() {
            // Skip the leading comma written by `write_*`.
            out.extend_from_slice(&inner[1..]);
        }
        out.push(b'}');
    }
}

/// Flat in-memory map of per-tab runtime overlays for a profile.
#[derive(Debug, Default)]
pub struct Overlay {
    tabs: HashMap<Id, TabRuntime>,
}

impl Overlay {
    /// Applies `payload` to `id`'s runtime state, writing only the changed chrome-visible fields into `diff`.
    /// Returns true if any chrome-visible field changed.
    pub fn apply(&mut self, id: Id, payload: &Value<'_>, diff: &mut Vec<u8>) -> bool {
        let prev = self.tabs.get(&id).cloned().unwrap_or_default();
        let mut next = prev.clone();
        next.apply_payload(payload);
        let changed = next.write_diff(&prev, diff);
        if next.is_empty() {
            self.tabs.remove(&id);
        } else {
            self.tabs.insert(id, next);
        }
        changed
    }

    /// Resets transient engine runtime fields for `id` on discard while preserving user/agent flags
    /// (`isMuted`, `isAgentControlled`, `pausedFromCardAt`). Writes changed chrome fields into `diff`.
    pub fn discard(&mut self, id: Id, diff: &mut Vec<u8>) -> bool {
        let Some(prev) = self.tabs.get(&id).cloned() else {
            return false;
        };
        let next = TabRuntime {
            is_muted: prev.is_muted,
            is_agent_controlled: prev.is_agent_controlled,
            paused_from_card_at: prev.paused_from_card_at,
            ..TabRuntime::default()
        };
        let changed = next.write_diff(&prev, diff);
        if next.is_empty() {
            self.tabs.remove(&id);
        } else {
            self.tabs.insert(id, next);
        }
        changed
    }

    /// Drops all runtime state for a closed or forgotten tab.
    pub fn remove(&mut self, id: Id) {
        self.tabs.remove(&id);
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

    /// Writes `id`'s full runtime overlay as a JSON object (`{}` when default).
    pub fn write_object(&self, out: &mut Vec<u8>, id: Id) {
        match self.tabs.get(&id) {
            Some(runtime) => runtime.write_object(out),
            None => out.extend_from_slice(b"{}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::chrome::{lilo_chrome_attach, take_posted};
    use crate::handler::Core;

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
    fn runtime_updates_emit_exact_patches_with_zero_disk_writes_and_survive_full_state() {
        let dir = temp_dir("exact");
        let core = Core::open(&dir, |_| {}).unwrap();
        let space = "11111111-1111-1111-1111-111111111111";
        let tab = "22222222-2222-2222-2222-222222222222";
        lilo_chrome_attach(41, 410);
        call(&core, "spaces.put", &format!(r#"{{"id":"{space}"}}"#));
        call(
            &core,
            "windows.show",
            &format!(r#"{{"window":41,"space":"{space}"}}"#),
        );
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
        assert_eq!(posted.len(), 1, "expected 1 patch, got {posted:?}");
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

        // Full state (`tabs.state`) and `tabs.initialState` include the authoritative runtime fields.
        call(
            &core,
            "tabs.state",
            &format!(r#"{{"window":41,"space":"{space}"}}"#),
        );
        let full = take_posted();
        assert_eq!(full.len(), 1);
        assert!(full[0].1.contains(r#""isMuted":true"#), "{}", full[0].1);
        assert!(full[0].1.contains(r#""project":"lilo""#), "{}", full[0].1);
        assert!(!full[0].1.contains(r#""isAudioPlaying""#), "{}", full[0].1);

        let initial = call(
            &core,
            "tabs.initialState",
            &format!(r#"{{"window":41,"space":"{space}"}}"#),
        );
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
        let remaining = call(&core, "tabs.runtime.get", &format!(r#"{{"tab":"{tab}"}}"#));
        assert!(remaining.contains(r#""isMuted":true"#), "{remaining}");
        assert!(
            remaining.contains(r#""isAgentControlled":true"#),
            "{remaining}"
        );
        assert!(
            remaining.contains(r#""pausedFromCardAt":1700000001000"#),
            "{remaining}"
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
        assert_eq!(
            call(&core, "tabs.runtime.get", &format!(r#"{{"tab":"{tab}"}}"#)),
            "{}"
        );
        let closed = call(&core, "closed.list", "{}");
        assert!(
            closed.contains(r#""gitBranch":"feat/pure-rust""#),
            "closed terminal record keeps gitBranch from runtime overlay: {closed}"
        );

        lilo_chrome_attach(41, 0);
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
