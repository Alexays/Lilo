//! `sites_bench <dir>` keeps 1,200 site permissions (300 origins, four types each) through the app's entry point, then
//! reports the median time of a permission lookup over 15 runs of 100,000 (an allowed type, an undecided origin, and
//! camera with microphone, in turn), with the memory they add to a process that opens them. The data and the lookups match the Swift
//! store's bench.
#![allow(
    unsafe_code,
    reason = "reads the process usage, as the Swift bench does"
)]

use std::hint::black_box;
use std::io::{self, Write};
use std::path::Path;
use std::time::Instant;

use lilo_core::handler::Core;

const LOOKUPS: u32 = 100_000;

unsafe extern "C" {
    fn proc_pid_rusage(pid: i32, flavor: i32, buffer: *mut u64) -> i32;
}

/// `ri_phys_footprint` of `rusage_info_v4`, in KB.
fn footprint_kb() -> u64 {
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
    let dir = std::env::args().nth(1).unwrap_or_else(|| ".".to_owned());
    let dir = Path::new(&dir);
    if std::env::args().nth(2).as_deref() == Some("open") {
        let before = footprint_kb();
        let core = Core::open(dir, |_| {})?;
        let added = footprint_kb().saturating_sub(before);
        drop(core);
        return writeln!(io::stdout().lock(), "{added}");
    }
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir.join("empty"))?;
    let origins: Vec<String> = (0..300)
        .map(|at| format!("https://site{at}.example.com"))
        .collect();
    let core = Core::open(dir, |_| {})?;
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
    let added = opened(dir)?.saturating_sub(opened(&dir.join("empty"))?);
    let core = Core::open(dir, |_| {})?;
    let asked = ["camera", "location", "camera and microphone"];
    let permission = median_ns(|at| {
        let origin = &origins[(at as usize * 7) % origins.len()];
        let undecided = "https://unknown.example.org";
        let origin = if at % 3 == 1 { undecided } else { origin };
        black_box(core.permission(black_box(origin), asked[at as usize % 3]));
    });
    writeln!(
        io::stdout().lock(),
        "permission {permission:.0} ns (+{added} KB)"
    )
}
