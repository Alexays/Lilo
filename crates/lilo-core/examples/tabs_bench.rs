//! `tabs_bench <dir>` builds a space of 500 tabs (20 pinned, two folders of 50, 380 more) through the app's entry point,
//! then reports wall time and log growth for switches, title changes, drag and restore.
use std::io::{self, Write};
mod support;
use std::path::Path;
use std::time::Instant;

use lilo_core::handler::Core;

fn written(dir: &Path) -> u64 {
    lilo_store::drain();
    std::fs::metadata(dir.join("tabs.log")).map_or(0, |meta| meta.len())
}

fn id(n: usize) -> String {
    format!("00000000-0000-4000-8000-{n:012X}")
}

fn call(core: &Core, action: &str, payload: &str) -> Vec<u8> {
    core.handle(format!(r#"{{"action":"{action}","payload":{payload}}}"#).as_bytes())
}

fn main() -> io::Result<()> {
    let dir = &support::fresh(std::env::args_os().nth(1))?;
    let core = Core::open(dir, |_| {})?;
    let space = id(1_000_000);
    let (folder_a, folder_b) = (id(1_000_001), id(1_000_002));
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
        "tabs.state",
        &format!(r#"{{"space":"{space}","window":1}}"#),
    ));

    let measure = |action: &str, payload: &dyn Fn(usize) -> String| {
        let before = written(dir);
        let mut elapsed = std::time::Duration::ZERO;
        for k in 0..100 {
            let input = payload(k);
            let start = Instant::now();
            std::hint::black_box(call(&core, action, &input));
            elapsed += start.elapsed();
        }
        let bytes = written(dir).saturating_sub(before) / 100;
        format!("us={:.1} bytes={bytes}", elapsed.as_secs_f64() * 1e4)
    };
    let switch = measure("tabs.activate", &|k| {
        format!(
            r#"{{"space":"{space}","tab":"{}","window":1}}"#,
            id(k * 3 % 500)
        )
    });
    let title = measure("tabs.update", &|k| {
        format!(
            r#"{{"tab":"{}","title":"Renamed title {k}"}}"#,
            id(k * 7 % 500)
        )
    });
    let before = written(dir);
    let start = Instant::now();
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
    let micros = start.elapsed().as_micros();
    let bytes = written(dir).saturating_sub(before);
    drop(core);

    let start = Instant::now();
    let core = Core::open(dir, |_| {})?;
    let reply = call(
        &core,
        "tabs.list",
        &format!(r#"{{"space":"{space}","fields":["kind"]}}"#),
    );
    let restore = format!(
        "restore500 ms={:.3} tabs={}",
        start.elapsed().as_secs_f64() * 1000.0,
        reply.windows(7).filter(|w| w == br#"{"id":""#).count()
    );
    writeln!(
        io::stdout().lock(),
        "TABBENCH switch {switch} | title {title} | drag50 us={micros} bytes={bytes} | {restore} | log_bytes={}",
        std::fs::metadata(dir.join("tabs.log")).map_or(0, |meta| meta.len())
    )
}
