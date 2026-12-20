//! `sites_bench <dir>` keeps 1,200 site permissions (300 origins, four types each) and 250 zoom levels (of 500 hosts)
//! through the app's entry point, then reports the median time of a lookup over 15 runs of 100,000, with the memory each
//! store adds to a process that opens it. Permissions are asked for an allowed type, an undecided origin, and camera with
//! microphone, in turn; zoom for each host. The data and the lookups match the Swift stores' bench.
#![allow(
    unsafe_code,
    reason = "reads the process usage, as the Swift bench does"
)]

use std::hint::black_box;
use std::io::{self, Write};
mod support;
use std::path::Path;
use std::time::Instant;

use lilo_core::handler::Core;

const LOOKUPS: u32 = 100_000;

unsafe extern "C" {
    fn proc_pid_rusage(pid: i32, flavor: i32, buffer: *mut u64) -> i32;
    fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
}

/// `ri_phys_footprint` of `rusage_info_v4`, in KB, once the allocator gave back its free pages.
fn footprint_kb() -> u64 {
    // SAFETY: a plain call, for every zone.
    unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) };
    let mut info = [0u64; 64];
    let pid = i32::try_from(std::process::id()).unwrap_or(0);
    // SAFETY: the buffer is larger than `rusage_info_v4`.
    unsafe { proc_pid_rusage(pid, 4, info.as_mut_ptr()) };
    info[9] / 1024
}

/// The median of 15 runs of `LOOKUPS` calls of `lookup`, in ns per call.
fn median_ns(mut lookup: impl FnMut(u32)) -> f64 {
    let mut runs: Vec<f64> = (0..15)
        .map(|_| {
            let start = Instant::now();
            for at in 0..LOOKUPS {
                lookup(at);
            }
            start.elapsed().as_secs_f64() * 1e9 / f64::from(LOOKUPS)
        })
        .collect();
    runs.sort_by(f64::total_cmp);
    runs[7]
}

/// What opening the stores of `dir` adds to a fresh process, in KB.
fn opened(dir: &Path) -> io::Result<u64> {
    let out = std::process::Command::new(std::env::current_exe()?)
        .arg(dir)
        .arg("open")
        .output()?;
    Ok(String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .unwrap_or(0))
}

fn main() -> io::Result<()> {
    if std::env::args().nth(2).as_deref() == Some("open") {
        let dir = std::env::args_os().nth(1).unwrap();
        let dir = Path::new(&dir);
        let before = footprint_kb();
        let core = Core::open(dir, |_| {})?;
        let added = footprint_kb().saturating_sub(before);
        drop(core);
        return writeln!(io::stdout().lock(), "{added}");
    }
    let dir = &support::fresh(std::env::args_os().nth(1))?;
    let (empty, permissions, zoom) = (dir.join("empty"), dir.join("permissions"), dir.join("zoom"));
    for dir in [&empty, &permissions, &zoom] {
        std::fs::create_dir_all(dir)?;
    }
    let origins: Vec<String> = (0..300)
        .map(|at| format!("https://site{at}.example.com"))
        .collect();
    let core = Core::open(&permissions, |_| {})?;
    for (at, origin) in origins.iter().enumerate() {
        for kind in ["camera", "microphone", "location", "notifications"] {
            let allow = at % 3 != 0;
            core.handle(
                format!(
                    r#"{{"action":"permissions.set","payload":{{"origin":"{origin}","type":"{kind}","allow":{allow}}}}}"#
                )
                .as_bytes(),
            );
        }
    }
    drop(core);
    let hosts: Vec<String> = (0..500).map(|at| format!("site{at}.example.com")).collect();
    let core = Core::open(&zoom, |_| {})?;
    for (at, host) in hosts.iter().enumerate().filter(|(at, _)| at % 2 == 0) {
        let level = 1.1 + f64::from(u32::try_from(at % 5).unwrap_or(0)) / 10.0;
        core.handle(
            format!(r#"{{"action":"zoom.set","payload":{{"host":"{host}","zoom":{level},"default":1}}}}"#)
                .as_bytes(),
        );
    }
    drop(core);
    let base = opened(&empty)?;
    let permissions_kb = opened(&permissions)?.saturating_sub(base);
    let zoom_kb = opened(&zoom)?.saturating_sub(base);

    let core = Core::open(&permissions, |_| {})?;
    let asked = ["camera", "location", "camera and microphone"];
    let permission = median_ns(|at| {
        let origin = &origins[(at as usize * 7) % origins.len()];
        let undecided = "https://unknown.example.org";
        let origin = if at % 3 == 1 { undecided } else { origin };
        black_box(core.permission(black_box(origin), asked[at as usize % 3]));
    });
    drop(core);
    let core = Core::open(&zoom, |_| {})?;
    let zoomed = median_ns(|at| {
        let host = &hosts[(at as usize * 7) % hosts.len()];
        black_box(core.zoom(black_box(host), None).unwrap_or(1.0));
    });
    writeln!(
        io::stdout().lock(),
        "permission {permission:.0} ns (+{permissions_kb} KB), zoom {zoomed:.0} ns (+{zoom_kb} KB)"
    )
}
