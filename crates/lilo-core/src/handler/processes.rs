//! The Process Manager's list: the processes tabs' pages run in, each with its tabs.
use super::{Core, tabs::write_id};
use crate::{chrome, page};
use lilo_store::tabs::{Field, Id};
use std::{collections::BTreeMap, io::Write as _, sync::Arc};
use stitch_embed::{
    STITCH_ACTIVITY_CAMERA, STITCH_ACTIVITY_MICROPHONE, STITCH_ACTIVITY_SCREEN,
    STITCH_ACTIVITY_SOUND,
};
use stitch_sdk::{ErrorDomain, PageState, PageStateExt as _, ViewHandle, json};

struct Page {
    tab: Id,
    pid: i32,
    responsive: bool,
    /// `STITCH_ACTIVITY_*`.
    activity: u32,
}

impl Core {
    fn write_process_tab(&self, out: &mut Vec<u8>, page: &Page) -> bool {
        self.with_tabs(|tabs| {
            let Some((node, tab)) = tabs.node(page.tab).and_then(|n| Some((n, n.tab()?))) else {
                return false;
            };
            out.extend_from_slice(br#"{"id":"#);
            write_id(out, page.tab);
            out.extend_from_slice(br#","spaceId":"#);
            write_id(out, node.space);
            for (key, field) in [("title", Field::Title), ("url", Field::Url)] {
                let _ = write!(out, r#","{key}":"#);
                json::string(out, tab.get(field).unwrap_or_default());
            }
            let shown = chrome::displaying(page.tab).is_some();
            let lifecycle = if shown { "active" } else { "loaded-hidden" };
            let _ = write!(out, r#","lifecycle":"{lifecycle}""#);
            for (key, bit) in [
                ("isAudioPlaying", STITCH_ACTIVITY_SOUND),
                ("isMicrophoneActive", STITCH_ACTIVITY_MICROPHONE),
                ("isCameraActive", STITCH_ACTIVITY_CAMERA),
                ("isScreenSharing", STITCH_ACTIVITY_SCREEN),
            ] {
                let _ = write!(out, r#","{key}":{}"#, page.activity & bit != 0);
            }
            out.push(b'}');
            true
        })
    }
}

/// The bytes of memory a process costs, and its share of a core in percent once known.
pub type Usage = (u64, Option<f64>);

/// The process a page runs in, 0 for none: a page whose process ended still names it.
fn pid(state: &PageState) -> i32 {
    match state.failure().domain {
        ErrorDomain::Process => 0,
        _ => state.helper_pid(),
    }
}

/// The tabs whose pages run in the process the list names `id`.
pub fn pages(id: &str) -> Vec<(Id, ViewHandle)> {
    let wanted = id.strip_prefix("webContent-");
    let wanted: Option<i32> = wanted.and_then(|wanted| wanted.parse().ok());
    let Some(wanted) = wanted.filter(|&wanted| wanted > 0) else {
        return Vec::new();
    };
    let mut pages = page::views();
    pages.retain(|(_, view)| view.state().is_ok_and(|state| pid(&state) == wanted));
    pages
}

/// The processes tabs' pages run in, each with how many it runs.
pub fn pids() -> BTreeMap<u32, u32> {
    let mut pids = BTreeMap::new();
    for (_, view) in page::views() {
        let pid = view.state().map_or(0, |state| pid(&state));
        if let Some(pid) = u32::try_from(pid).ok().filter(|&pid| pid > 0) {
            *pids.entry(pid).or_default() += 1;
        }
    }
    pids
}

/// `processSnapshotUpdated` of the tabs of `cores`; `usage` measures the process of a pid.
pub fn snapshot(cores: &[Arc<Core>], usage: impl FnMut(u32) -> Option<Usage>) -> Vec<u8> {
    let pages = page::views().into_iter().filter_map(|(tab, view)| {
        let state = view.state().ok()?;
        Some(Page {
            tab,
            pid: pid(&state),
            responsive: !state.unresponsive(),
            activity: state.activity(),
        })
    });
    list(cores, pages, usage)
}

fn list(
    cores: &[Arc<Core>],
    pages: impl Iterator<Item = Page>,
    mut usage: impl FnMut(u32) -> Option<Usage>,
) -> Vec<u8> {
    let mut processes: BTreeMap<i32, (bool, Vec<u8>)> = BTreeMap::new();
    for page in pages.filter(|page| page.pid > 0) {
        let mut row = Vec::new();
        if !cores
            .iter()
            .any(|core| core.write_process_tab(&mut row, &page))
        {
            continue;
        }
        let (responsive, rows) = processes.entry(page.pid).or_insert((true, Vec::new()));
        *responsive &= page.responsive;
        if !rows.is_empty() {
            rows.push(b',');
        }
        rows.append(&mut row);
    }
    let mut out = br#"{"event":"processSnapshotUpdated","processes":["#.to_vec();
    for (at, (pid, (responsive, rows))) in processes.iter().enumerate() {
        let comma = if at > 0 { "," } else { "" };
        let _ = write!(
            out,
            r#"{comma}{{"id":"webContent-{pid}","kind":"webContent","pid":{pid},"metrics":"#
        );
        match usage(pid.unsigned_abs()) {
            Some((bytes, cpu)) => {
                let cpu = cpu.map_or_else(|| "null".to_owned(), |cpu| format!("{cpu:.1}"));
                let _ = write!(out, r#"{{"residentSizeBytes":{bytes},"cpuPercent":{cpu}}}"#);
            }
            None => out.extend_from_slice(b"null"),
        }
        let _ = write!(
            out,
            r#","webProcessStateLabel":"unknown","webProcessIsResponsive":{responsive},"tabs":["#
        );
        out.extend_from_slice(rows);
        out.extend_from_slice(b"]}");
    }
    out.extend_from_slice(b"]}");
    out
}

#[test]
fn a_snapshot_groups_the_tabs_by_process() {
    use super::Opening;
    let dir = std::env::temp_dir().join(format!("lilo-processes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let core = Arc::new(Core::open(&dir, |_| {}).unwrap());
    core.open_window(1, Opening::Last).unwrap();
    let tab = |url| core.new_tab(1, url, false).unwrap();
    let (a, b, c) = (
        tab("https://a.example/"),
        tab("https://b.example/"),
        tab("https://c.example/"),
    );
    let page = |tab, pid, responsive, activity| Page {
        tab,
        pid,
        responsive,
        activity,
    };
    let pages = [
        page(a, 40, true, STITCH_ACTIVITY_SOUND),
        page(b, 41, true, 0),
        page(c, 40, false, 0),
        page(7, 42, true, 0),
        page(b, 0, true, 0),
    ];
    let usage = |pid| (pid == 40).then_some((1024, Some(12.34)));
    let event = list(&[Arc::clone(&core)], pages.into_iter(), usage);
    let event = json::parse(&event).unwrap();
    assert_eq!(
        event.get("event").and_then(|e| e.as_str()),
        Some("processSnapshotUpdated")
    );
    let processes = event.get("processes").and_then(|p| p.as_array()).unwrap();
    let rows = |at: usize| {
        processes[at]
            .get("tabs")
            .and_then(|t| t.as_array())
            .unwrap()
    };
    assert_eq!(processes.len(), 2);
    assert_eq!((rows(0).len(), rows(1).len()), (2, 1));
    let used = |at: usize, key| processes[at].get("metrics")?.get(key)?.as_f64();
    assert_eq!(used(0, "residentSizeBytes"), Some(1024.0));
    assert_eq!(used(0, "cpuPercent"), Some(12.3));
    assert_eq!(used(1, "cpuPercent"), None);
    let hung = processes[0].get("webProcessIsResponsive").unwrap();
    assert!(!hung.truthy());
    let row = &rows(0)[0];
    assert_eq!(
        row.get("url").and_then(|u| u.as_str()),
        Some("https://a.example/")
    );
    assert!(row.get("isAudioPlaying").unwrap().truthy());
    assert!(!row.get("isCameraActive").unwrap().truthy());
    drop(core);
    std::fs::remove_dir_all(dir).unwrap();
}
