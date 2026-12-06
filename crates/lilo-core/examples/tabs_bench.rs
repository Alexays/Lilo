//! `tabs_bench <dir>` builds a space of 500 tabs (20 pinned, two folders of 50, 380 more) through the app's entry point,
//! then reports per step the thread's CPU and the bytes the process wrote: a tab switch, a title change, 50 tabs dragged
//! from one folder to the other, the reopen and reply of the whole space, and the memory the 500 tabs added. The space and
//! the steps match the Swift model's bench.
#![allow(
    unsafe_code,
    reason = "reads the thread clock and the process usage, as the Swift bench does"
)]

use std::io::{self, Write};
use std::path::Path;
use std::time::Instant;

use lilo_core::handler::Core;

unsafe extern "C" {
    fn clock_gettime_nsec_np(clock: u32) -> u64;
    fn proc_pid_rusage(pid: i32, flavor: i32, buffer: *mut u64) -> i32;
}

const CLOCK_THREAD_CPUTIME_ID: u32 = 16;
const RUSAGE_INFO_V4: i32 = 4;

fn cpu_ns() -> u64 {
    // SAFETY: a plain clock read.
    unsafe { clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID) }
}

/// `rusage_info_v4` as u64s: the uuid takes the first two, `ri_phys_footprint` is the 10th, `ri_logical_writes` the 30th.
fn usage() -> [u64; 64] {
    let mut info = [0u64; 64];
    let pid = i32::try_from(std::process::id()).unwrap_or(0);
    // SAFETY: the buffer is larger than `rusage_info_v4`.
    unsafe { proc_pid_rusage(pid, RUSAGE_INFO_V4, info.as_mut_ptr()) };
    info
}

/// The log's length and the bytes the process wrote, as the kernel counts them.
fn written(dir: &Path) -> [u64; 2] {
    let log = std::fs::metadata(dir.join("tabs.log")).map_or(0, |meta| meta.len());
    [log, usage()[29]]
}

fn footprint_mb() -> f64 {
    usage()[9] as f64 / 1e6
}

fn id(n: usize) -> String {
    format!("00000000-0000-4000-8000-{n:012X}")
}

fn call(core: &Core, action: &str, payload: &str) -> Vec<u8> {
    core.handle(format!(r#"{{"action":"{action}","payload":{payload}}}"#).as_bytes())
}

fn main() -> io::Result<()> {
    let dir = std::env::args().nth(1).unwrap_or_else(|| ".".to_owned());
    let dir = Path::new(&dir);
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir)?;
    let space = id(1_000_000);
    let (folder_a, folder_b) = (id(1_000_001), id(1_000_002));

    let core = Core::open(dir, |_| {})?;
    let rss_before = footprint_mb();
    call(
        &core,
        "spaces.put",
        &format!(r#"{{"id":"{space}","name":"Bench"}}"#),
    );
    for folder in [&folder_a, &folder_b] {
        call(
            &core,
            "folders.create",
            &format!(
                r##"{{"space":"{space}","folder":{{"id":"{folder}","name":"Folder","color":"#5865f2"}}}}"##
            ),
        );
    }
    for n in 0..500 {
        let pinned = n < 20;
        call(
            &core,
            "tabs.create",
            &format!(
                r#"{{"space":"{space}","tab":{{"id":"{}","url":"https://site{}.example.com/articles/{n}/read","title":"Bench page number {n} with a title","isPinned":{pinned}}}}}"#,
                id(n),
                n % 97
            ),
        );
        let folder = match n {
            20..70 => &folder_a,
            70..120 => &folder_b,
            _ => continue,
        };
        call(
            &core,
            "tabs.move",
            &format!(
                r#"{{"id":"{}","parentFolderId":"{folder}","index":999}}"#,
                id(n)
            ),
        );
    }
    std::hint::black_box(call(
        &core,
        "tabs.space",
        &format!(r#"{{"space":"{space}","window":1}}"#),
    ));
    let rss_after = footprint_mb();

    let mut ids: Vec<String> = (0..500).map(id).collect();
    ids.sort();
    let (mut cpu, mut bytes) = (0, [0, 0]);
    for k in 0..100 {
        let payload = format!(
            r#"{{"space":"{space}","tab":"{}","window":1}}"#,
            ids[k * 3 % 500]
        );
        let (c0, w0) = (cpu_ns(), written(dir));
        std::hint::black_box(call(&core, "tabs.activate", &payload));
        cpu += cpu_ns() - c0;
        let w1 = written(dir);
        bytes = [bytes[0] + w1[0] - w0[0], bytes[1] + w1[1] - w0[1]];
    }
    let switch = format!(
        "switch cpu_us={:.1} bytes={} logical={}",
        cpu as f64 / 100.0 / 1000.0,
        bytes[0] / 100,
        bytes[1] / 100
    );

    let (mut cpu, mut bytes) = (0, [0, 0]);
    for k in 0..100 {
        let payload = format!(
            r#"{{"tab":"{}","title":"Renamed title {k}"}}"#,
            ids[k * 7 % 500]
        );
        let (c0, w0) = (cpu_ns(), written(dir));
        std::hint::black_box(call(&core, "tabs.update", &payload));
        cpu += cpu_ns() - c0;
        let w1 = written(dir);
        bytes = [bytes[0] + w1[0] - w0[0], bytes[1] + w1[1] - w0[1]];
    }
    let title = format!(
        "title cpu_us={:.1} bytes={} logical={}",
        cpu as f64 / 100.0 / 1000.0,
        bytes[0] / 100,
        bytes[1] / 100
    );

    let (c0, w0) = (cpu_ns(), written(dir));
    for n in 20..70 {
        std::hint::black_box(call(
            &core,
            "tabs.move",
            &format!(
                r#"{{"id":"{}","parentFolderId":"{folder_b}","index":0}}"#,
                id(n)
            ),
        ));
    }
    let cpu = cpu_ns() - c0;
    let w1 = written(dir);
    let drag = format!(
        "drag50 cpu_us={:.1} bytes={} logical={}",
        cpu as f64 / 1000.0,
        w1[0] - w0[0],
        w1[1] - w0[1]
    );
    drop(core);

    let (start, c0) = (Instant::now(), cpu_ns());
    let core = Core::open(dir, |_| {})?;
    let reply = call(
        &core,
        "tabs.space",
        &format!(r#"{{"space":"{space}","window":1}}"#),
    );
    let restore = format!(
        "restore500 ms={:.3} cpu_ms={:.3} tabs={}",
        start.elapsed().as_secs_f64() * 1000.0,
        (cpu_ns() - c0) as f64 / 1e6,
        reply
            .windows(13)
            .filter(|w| w == br#""kind":"tab","#)
            .count()
    );
    writeln!(
        io::stdout().lock(),
        "TABBENCH {switch} | {title} | {drag} | {restore} | rss500 added_mb={:.2} | log_bytes={}",
        rss_after - rss_before,
        std::fs::metadata(dir.join("tabs.log")).map_or(0, |meta| meta.len())
    )
}
