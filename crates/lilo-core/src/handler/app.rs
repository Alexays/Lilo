//! The app's windows and spaces index behind the same `{"action","payload"}` entry point as a profile's stores. The
//! chrome's space actions come as posted, with what the app resolved (`id`, `profileId`) beside the payload; each
//! replies the space as it is now, or the whole list for a reorder.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use lilo_store::app::{App, IndexedSpace, Move, Window};
use lilo_store::settings::Settings;
use lilo_store::tabs::{Id, SpaceProps};
use stitch_sdk::json::{self, Value};

use super::tabs::{parse_id, write_id};
use super::{now_ms, number, text, time};

const COLOR_MODES: [&str; 4] = ["fixed", "time", "page", "wallpaper"];
const MATERIALS: [&str; 3] = ["solid", "glass", "grain"];

/// The app's state, by `keyed` owner: `profile` (a profile by id), `app` (`lastActiveProfileId`), and each profile's
/// id (`lastActiveSpaceId`, `lastPersistentSpaceId`, `extension <id>` and `access <id>`).
#[derive(Debug)]
pub struct AppCore {
    app: Mutex<App>,
    pub(super) state: Settings,
    pub(super) dir: PathBuf,
    /// Monotonic counter bumped on every space mutation so Swift's `SpaceManager` can refresh in O(1) check.
    spaces_version: AtomicU64,
}

fn error(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn id_of(value: &Value<'_>, key: &str) -> Option<Id> {
    text(value, key).and_then(parse_id)
}

fn required(value: &Value<'_>, key: &str) -> io::Result<Id> {
    id_of(value, key).ok_or_else(|| error(&format!("missing {key}")))
}

/// Writes the 10 bridge fields of `space` (matching `Space.bridgeData`) without outer braces.
fn write_bridge_space_fields(out: &mut Vec<u8>, space: &IndexedSpace) {
    let props = &space.props;
    out.extend_from_slice(b"\"id\":");
    write_id(out, space.id);
    out.extend_from_slice(b",\"profileId\":");
    write_id(out, space.profile);
    for (key, value) in [
        ("name", &props.name),
        ("icon", &props.icon),
        ("color", &props.color),
        ("colorMode", &props.color_mode),
        ("material", &props.material),
    ] {
        out.push(b',');
        json::string(out, key);
        out.push(b':');
        json::string(out, value);
    }
    out.extend_from_slice(if props.private {
        b",\"isPrivate\":true"
    } else {
        b",\"isPrivate\":false"
    });
    for (key, value) in [
        ("sortOrder", props.sort_order),
        ("archiveAfterHours", props.archive_after_hours),
    ] {
        out.push(b',');
        json::string(out, key);
        out.push(b':');
        time(out, value);
    }
}

/// Applies metadata fields from an `updateSpace` payload onto the stored space, returning the updated copy.
fn apply_space_update(
    app: &mut App,
    payload: &Value<'_>,
    now: i64,
) -> io::Result<Option<IndexedSpace>> {
    let id = required(payload, "id")?;
    let Some(mut space) = app.space(id).cloned() else {
        return Ok(None);
    };
    let props = &mut space.props;
    for (key, slot) in [
        ("name", &mut props.name),
        ("icon", &mut props.icon),
        ("color", &mut props.color),
    ] {
        if let Some(value) = text(payload, key) {
            *slot = value.into();
        }
    }
    if let Some(hours) = number(payload.get("archiveAfterHours")) {
        props.archive_after_hours = hours;
    }
    if let Some(mode) = one_of(payload, "colorMode", &COLOR_MODES) {
        props.color_mode = mode;
    }
    if let Some(material) = one_of(payload, "material", &MATERIALS) {
        props.material = material;
    }
    props.modified_at = now;
    app.put_space(space);
    Ok(app.space(id).cloned())
}

/// A space as the chrome and the app read it, times in ms.
fn row(out: &mut Vec<u8>, space: &IndexedSpace) {
    let props = &space.props;
    out.push(b'{');
    write_bridge_space_fields(out, space);
    for (key, value) in [
        ("createdAt", props.created_at),
        ("modifiedAt", props.modified_at),
    ] {
        out.push(b',');
        json::string(out, key);
        out.push(b':');
        time(out, value);
    }
    out.push(b'}');
}

fn rows<'a>(out: &mut Vec<u8>, spaces: impl IntoIterator<Item = &'a IndexedSpace>) {
    out.push(b'[');
    for space in spaces {
        if out.last() != Some(&b'[') {
            out.push(b',');
        }
        row(out, space);
    }
    out.push(b']');
}

fn reply_space(out: &mut Vec<u8>, space: Option<&IndexedSpace>) {
    match space {
        Some(space) => row(out, space),
        None => out.extend_from_slice(b"null"),
    }
}

/// A text the user typed: trimmed, the fallback when empty.
fn trimmed(value: &Value<'_>, key: &str, fallback: &str) -> Box<str> {
    match text(value, key).map(str::trim) {
        Some(text) if !text.is_empty() => text.into(),
        _ => fallback.into(),
    }
}

fn one_of(value: &Value<'_>, key: &str, allowed: &[&str]) -> Option<Box<str>> {
    text(value, key)
        .filter(|text| allowed.contains(text))
        .map(Box::from)
}

/// A space row of the legacy table or of `spaces.list`.
fn imported_space(value: &Value<'_>) -> Option<IndexedSpace> {
    let text = |key| text(value, key).unwrap_or_default().into();
    Some(IndexedSpace {
        id: id_of(value, "id")?,
        profile: id_of(value, "profileId")?,
        props: SpaceProps {
            name: text("name"),
            icon: text("icon"),
            color: text("color"),
            color_mode: one_of(value, "colorMode", &COLOR_MODES).unwrap_or_else(|| "fixed".into()),
            material: one_of(value, "material", &MATERIALS).unwrap_or_else(|| "solid".into()),
            private: false,
            sort_order: number(value.get("sortOrder")).unwrap_or(0),
            archive_after_hours: number(value.get("archiveAfterHours")).unwrap_or(12),
            created_at: number(value.get("createdAt")).unwrap_or(0),
            modified_at: number(value.get("modifiedAt")).unwrap_or(0),
        },
    })
}

fn window_number(value: &Value<'_>) -> io::Result<u64> {
    number(value.get("window"))
        .and_then(|n| u64::try_from(n).ok())
        .ok_or_else(|| error("missing window"))
}

fn imported_window(value: &Value<'_>) -> io::Result<(u64, Window)> {
    Ok((
        window_number(value)?,
        Window {
            frame: text(value, "frame").unwrap_or_default().into(),
            space: id_of(value, "space"),
        },
    ))
}

impl AppCore {
    pub fn open(dir: &Path) -> io::Result<Self> {
        Ok(Self {
            app: Mutex::new(App::open(dir)?),
            state: Settings::open(dir, "state")?.0,
            dir: dir.to_owned(),
            spaces_version: AtomicU64::new(0),
        })
    }

    /// Monotonic version bumped on every space mutation.
    pub fn spaces_version(&self) -> u64 {
        self.spaces_version.load(Ordering::Acquire)
    }

    /// Returns the profile owning `id`, if the space exists.
    pub(crate) fn space_profile(&self, id: Id) -> Option<Id> {
        self.app
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .space(id)
            .map(|s| s.profile)
    }

    /// Moves any Agents space that sits before a user space to the end of the persistent list.
    fn enforce_agents_last(app: &mut App, agents_space_ids: &[Id]) {
        if agents_space_ids.is_empty() {
            return;
        }
        loop {
            let spaces = app.spaces();
            let Some(last_user) = spaces
                .iter()
                .rposition(|s| !s.props.private && !agents_space_ids.contains(&s.id))
            else {
                break;
            };
            let Some(misplaced) = spaces[..last_user]
                .iter()
                .find(|s| agents_space_ids.contains(&s.id))
                .map(|s| s.id)
            else {
                break;
            };
            app.move_space(misplaced, usize::MAX);
        }
    }

    fn write_reordered_event(app: &App, event_out: &mut Vec<u8>) {
        event_out.extend_from_slice(br#"{"event":"spacesReordered","spaces":["#);
        for (at, space) in app.spaces().iter().enumerate() {
            if at > 0 {
                event_out.push(b',');
            }
            event_out.push(b'{');
            write_bridge_space_fields(event_out, space);
            event_out.push(b'}');
        }
        event_out.extend_from_slice(b"]}");
    }

    /// Reorders `id` to `to_index`, keeping Agents spaces after user spaces; writes `{"event":"spacesReordered",...}`
    /// into `event_out` and bumps `spaces_version` when the order actually changed.
    pub(crate) fn move_space_direct(
        &self,
        id: Id,
        to_index: usize,
        agents_space_ids: &[Id],
        event_out: &mut Vec<u8>,
    ) -> bool {
        let mut app = self.app.lock().unwrap_or_else(PoisonError::into_inner);
        let before: Vec<Id> = app.spaces().iter().map(|s| s.id).collect();
        app.move_space(id, to_index);
        Self::enforce_agents_last(&mut app, agents_space_ids);
        let changed = app.spaces().iter().map(|s| s.id).ne(before.iter().copied());
        if !changed {
            return false;
        }
        self.spaces_version.fetch_add(1, Ordering::Release);
        Self::write_reordered_event(&app, event_out);
        drop(app);
        true
    }

    /// Reorders persistent spaces to match `ids` order, keeping Agents spaces after user spaces; writes
    /// `{"event":"spacesReordered",...}` into `event_out` and bumps `spaces_version` when the order changed.
    pub(crate) fn reorder_spaces_direct(
        &self,
        ids: &[Id],
        agents_space_ids: &[Id],
        event_out: &mut Vec<u8>,
    ) -> bool {
        let mut app = self.app.lock().unwrap_or_else(PoisonError::into_inner);
        let before: Vec<Id> = app.spaces().iter().map(|s| s.id).collect();
        let mut next_index = 0usize;
        for &id in ids {
            if app.space(id).is_some_and(|s| !s.props.private) {
                app.move_space(id, next_index);
                next_index += 1;
            }
        }
        Self::enforce_agents_last(&mut app, agents_space_ids);
        let changed = app.spaces().iter().map(|s| s.id).ne(before.iter().copied());
        if !changed {
            return false;
        }
        self.spaces_version.fetch_add(1, Ordering::Release);
        Self::write_reordered_event(&app, event_out);
        drop(app);
        true
    }

    /// Applies pure-metadata fields from `updateSpace` payload, writing `{"event":"spaceUpdated",...}` into `event_out`
    /// and bumping `spaces_version`. Returns the updated `IndexedSpace` when the space exists.
    pub(crate) fn update_space_direct(
        &self,
        payload: &Value<'_>,
        event_out: &mut Vec<u8>,
    ) -> Option<IndexedSpace> {
        let mut app = self.app.lock().unwrap_or_else(PoisonError::into_inner);
        let updated = apply_space_update(&mut app, payload, now_ms())
            .ok()
            .flatten()?;
        drop(app);
        self.spaces_version.fetch_add(1, Ordering::Release);
        event_out.extend_from_slice(br#"{"event":"spaceUpdated","#);
        write_bridge_space_fields(event_out, &updated);
        event_out.push(b'}');
        Some(updated)
    }

    /// Runs one message and returns its reply, empty when it has none, or `{"error"}` when it failed.
    pub fn handle(&self, message: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let result = json::parse(message)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
            .and_then(|message| {
                let action = text(&message, "action").unwrap_or_default();
                if action.starts_with("state.") {
                    let payload = message.get("payload").unwrap_or(&Value::Null);
                    return super::keyed::run(&self.state, action, payload, &mut out);
                }
                if action == "legacy.moveIn" {
                    return self.move_in();
                }
                let mut app = self.app.lock().unwrap_or_else(PoisonError::into_inner);
                let result = run(&mut app, &message, &mut out);
                drop(app);
                if result.is_ok()
                    && matches!(
                        action,
                        "createSpace"
                            | "updateSpace"
                            | "spaces.setProfile"
                            | "moveSpace"
                            | "deleteSpace"
                            | "import"
                    )
                {
                    self.spaces_version.fetch_add(1, Ordering::Release);
                }
                result
            });
        if let Err(error) = result {
            out.clear();
            out.extend_from_slice(b"{\"error\":");
            json::string(&mut out, &error.to_string());
            out.push(b'}');
        }
        out
    }
}

fn run(app: &mut App, message: &Value<'_>, out: &mut Vec<u8>) -> io::Result<()> {
    let action = text(message, "action").unwrap_or_default();
    let payload = message.get("payload").unwrap_or(&Value::Null);
    let now = now_ms();
    match action {
        "spaces.list" => rows(out, app.spaces()),
        // `{name, icon, color, isPrivate, colorMode?, material?}`, `id` and `profileId` beside it.
        "createSpace" => {
            let id = required(message, "id")?;
            let space = IndexedSpace {
                id,
                profile: required(message, "profileId")?,
                props: SpaceProps {
                    name: trimmed(payload, "name", "New Space"),
                    icon: trimmed(payload, "icon", "🌐"),
                    color: trimmed(payload, "color", "#5865f2"),
                    color_mode: one_of(payload, "colorMode", &COLOR_MODES)
                        .unwrap_or_else(|| "fixed".into()),
                    material: one_of(payload, "material", &MATERIALS)
                        .unwrap_or_else(|| "solid".into()),
                    private: payload.get("isPrivate").is_some_and(Value::truthy),
                    sort_order: 0,
                    archive_after_hours: 12,
                    created_at: now,
                    modified_at: now,
                },
            };
            if app.space(id).is_some() {
                return Err(error("the space exists"));
            }
            app.put_space(space);
            reply_space(out, app.space(id));
        }
        // `{id, name?, icon?, color?, archiveAfterHours?, colorMode?, material?}`: a value out of range is ignored.
        "updateSpace" => {
            let updated = apply_space_update(app, payload, now)?;
            reply_space(out, updated.as_ref());
        }
        // Its sidebar went to the profile's stores first.
        "spaces.setProfile" => {
            let id = required(payload, "id")?;
            if let Some(mut space) = app.space(id).cloned() {
                space.profile = required(payload, "profileId")?;
                space.props.modified_at = now;
                app.put_space(space);
            }
            reply_space(out, app.space(id));
        }
        "moveSpace" => {
            let index = number(payload.get("toIndex")).ok_or_else(|| error("missing toIndex"))?;
            app.move_space(
                required(payload, "id")?,
                usize::try_from(index).unwrap_or(0),
            );
            rows(out, app.spaces());
        }
        "deleteSpace" => {
            let removed = app.remove_space(required(payload, "id")?);
            reply_space(out, removed.as_ref());
        }
        "windows.list" => {
            out.push(b'[');
            for (number, window) in app.windows() {
                if out.len() > 1 {
                    out.push(b',');
                }
                out.extend_from_slice(b"{\"window\":");
                json::integer(out, number);
                out.extend_from_slice(b",\"frame\":");
                json::string(out, &window.frame);
                out.extend_from_slice(b",\"space\":");
                match window.space {
                    Some(space) => write_id(out, space),
                    None => out.extend_from_slice(b"null"),
                }
                out.push(b'}');
            }
            out.push(b']');
        }
        "windows.put" => {
            let (number, window) = imported_window(payload)?;
            app.put_window(number, window);
        }
        "windows.remove" => app.remove_window(window_number(payload)?),
        // A move of `id` from the space `from` into `space` of another profile, before the target adopts it.
        "moves.begin" => app.begin_move(Move {
            id: required(payload, "id")?,
            from: required(payload, "from")?,
            target: required(payload, "space")?,
            allows_pinned: payload.get("allowsPinned").is_some_and(Value::truthy),
            is_tab: payload.get("isTab").is_some_and(Value::truthy),
        }),
        "moves.end" => app.end_move(required(payload, "id")?),
        "moves.list" => {
            out.push(b'[');
            for moved in app.moves() {
                if out.len() > 1 {
                    out.push(b',');
                }
                out.extend_from_slice(b"{\"id\":");
                write_id(out, moved.id);
                out.extend_from_slice(b",\"from\":");
                write_id(out, moved.from);
                out.extend_from_slice(b",\"space\":");
                write_id(out, moved.target);
                out.extend_from_slice(if moved.allows_pinned {
                    b",\"allowsPinned\":true"
                } else {
                    b",\"allowsPinned\":false"
                });
                out.extend_from_slice(if moved.is_tab {
                    b",\"isTab\":true}"
                } else {
                    b",\"isTab\":false}"
                });
            }
            out.push(b']');
        }
        // The legacy tables, `{spaces, windows}`: rows by sort order, windows by number. Idempotent by id and number, so
        // an import whose caller failed to drop its copy runs again without duplicates. Replies once it is synced.
        "import" => {
            for space in payload
                .get("spaces")
                .and_then(Value::as_array)
                .unwrap_or_default()
                .iter()
                .filter_map(imported_space)
            {
                app.put_space(space);
            }
            for window in payload
                .get("windows")
                .and_then(Value::as_array)
                .unwrap_or_default()
            {
                let (number, window) = imported_window(window)?;
                app.put_window(number, window);
            }
            app.sync()?;
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("unknown action {action}"),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(core: &AppCore, message: &str) -> String {
        String::from_utf8(core.handle(message.as_bytes())).unwrap()
    }

    const A: &str = "00000000-0000-0000-0000-00000000000A";
    const B: &str = "00000000-0000-0000-0000-00000000000B";
    const P: &str = "00000000-0000-0000-0000-0000000000F1";
    const Q: &str = "00000000-0000-0000-0000-0000000000F2";

    #[test]
    fn the_chromes_space_actions_reply_the_space_as_it_is_now() {
        let dir = std::env::temp_dir().join(format!("lilo-core-app-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let core = AppCore::open(&dir).unwrap();
        let created = call(
            &core,
            &format!(
                r##"{{"action":"createSpace","id":"{A}","profileId":"{P}","payload":{{"name":"  ","icon":"🏠","color":"#112233","colorMode":"bogus","isPrivate":false}}}}"##
            ),
        );
        assert!(
            created.starts_with(&format!(
                r##"{{"id":"{A}","profileId":"{P}","name":"New Space","icon":"🏠","color":"#112233","colorMode":"fixed","material":"solid","isPrivate":false,"sortOrder":0,"archiveAfterHours":12,"createdAt":"##
            )),
            "{created}"
        );
        call(
            &core,
            &format!(
                r#"{{"action":"createSpace","id":"{B}","profileId":"{Q}","payload":{{"name":"Work"}}}}"#
            ),
        );
        let updated = call(
            &core,
            &format!(
                r#"{{"action":"updateSpace","payload":{{"id":"{A}","name":"Home","material":"glass","archiveAfterHours":0}}}}"#
            ),
        );
        assert!(
            updated.contains(r#""name":"Home","#)
                && updated.contains(r#""material":"glass","#)
                && updated.contains(r#""archiveAfterHours":0,"#),
            "{updated}"
        );
        let moved = call(
            &core,
            &format!(r#"{{"action":"moveSpace","payload":{{"id":"{B}","toIndex":0}}}}"#),
        );
        assert!(moved.find(B).unwrap() < moved.find(A).unwrap(), "{moved}");
        call(
            &core,
            r#"{"action":"windows.put","payload":{"window":2,"frame":"{{1, 2}, {3, 4}}","space":null}}"#,
        );
        call(
            &core,
            &format!(
                r#"{{"action":"spaces.setProfile","payload":{{"id":"{A}","profileId":"{Q}"}}}}"#
            ),
        );
        drop(core);

        let core = AppCore::open(&dir).unwrap();
        let list = call(&core, r#"{"action":"spaces.list"}"#);
        assert!(list.find(B).unwrap() < list.find(A).unwrap(), "{list}");
        assert!(!list.contains(P), "{list}");
        assert_eq!(
            call(&core, r#"{"action":"windows.list"}"#),
            r#"[{"window":2,"frame":"{{1, 2}, {3, 4}}","space":null}]"#
        );
        assert!(
            call(
                &core,
                &format!(r#"{{"action":"deleteSpace","payload":{{"id":"{B}"}}}}"#)
            )
            .contains(B)
        );
        assert_eq!(
            call(
                &core,
                &format!(r#"{{"action":"deleteSpace","payload":{{"id":"{B}"}}}}"#)
            ),
            "null"
        );
        assert!(call(&core, r#"{"action":"nope"}"#).starts_with(r#"{"error":"#));
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_import_that_runs_again_adds_nothing() {
        let dir = std::env::temp_dir().join(format!("lilo-core-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let import = format!(
            r##"{{"action":"import","payload":{{"spaces":[{{"id":"{B}","profileId":"{P}","name":"Work","icon":"💼","color":"#000000","sortOrder":0,"archiveAfterHours":24,"createdAt":5,"modifiedAt":6,"colorMode":"time","material":"grain"}},{{"id":"{A}","profileId":"{Q}","name":"Home","icon":"🏠","color":"#ffffff","sortOrder":1}}],"windows":[{{"window":1,"frame":"{{{{0, 0}}, {{10, 10}}}}","space":"{A}"}}]}}}}"##
        );
        let core = AppCore::open(&dir).unwrap();
        assert_eq!(call(&core, &import), "");
        assert_eq!(
            call(&core, &import),
            "",
            "a second import after a failed drop"
        );
        let list = call(&core, r#"{"action":"spaces.list"}"#);
        assert_eq!(list.matches(r#""id":"#).count(), 2, "{list}");
        assert!(
            list.contains(r#""colorMode":"time","material":"grain","isPrivate":false,"sortOrder":0,"archiveAfterHours":24,"createdAt":5,"modifiedAt":6}"#),
            "{list}"
        );
        drop(core);
        let core = AppCore::open(&dir).unwrap();
        assert_eq!(call(&core, r#"{"action":"spaces.list"}"#), list);
        assert_eq!(
            call(&core, r#"{"action":"windows.list"}"#),
            format!(r#"[{{"window":1,"frame":"{{{{0, 0}}, {{10, 10}}}}","space":"{A}"}}]"#)
        );
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
