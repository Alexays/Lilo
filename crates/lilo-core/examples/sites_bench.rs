//! `sites_bench <dir>` keeps 1,200 site permissions (300 origins, four types each) and 250 zoom levels (of 500 hosts)
//! through the app's entry point. Reports the median lookup time over 15 runs of 100,000.
use std::hint::black_box;
use std::io::{self, Write};
mod support;
use std::time::Instant;

use lilo_core::handler::Core;

const LOOKUPS: u32 = 100_000;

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

fn main() -> io::Result<()> {
    let dir = &support::fresh(std::env::args_os().nth(1))?;
    let (permissions, zoom) = (dir.join("permissions"), dir.join("zoom"));
    for dir in [&permissions, &zoom] {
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
        "permission {permission:.0} ns, zoom {zoomed:.0} ns"
    )
}
