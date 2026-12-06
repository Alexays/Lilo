//! `bookmarks_bench <dir>` saves 10,010 bookmarks (100 folders of 99, in 10 folders of the bar) through the app's entry
//! point, reopens them and replies the tree, with the process's resident memory, then moves one bookmark back and
//! forth between two folders 200 times. The tree and the steps match the Swift store's bench.

use std::io::{self, Write};
use std::path::Path;
use std::time::Instant;

use lilo_core::handler::Core;
use stitch_sdk::json;

fn rss_mb() -> f64 {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output();
    let kib: f64 = out
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0.0);
    kib * 1024.0 / 1e6
}

fn id(reply: &[u8]) -> String {
    json::parse(reply)
        .ok()
        .and_then(|node| node.get("id")?.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn create(core: &Core, parent: &str, title: &str, url: Option<&str>) -> String {
    let url = url.map_or_else(String::new, |url| format!(r#","url":"{url}""#));
    id(&core.handle(
        format!(
            r#"{{"action":"bookmarks.create","payload":{{"parentId":"{parent}","title":"{title}"{url}}}}}"#
        )
        .as_bytes(),
    ))
}

fn main() -> io::Result<()> {
    let dir = std::env::args().nth(1).unwrap_or_else(|| ".".to_owned());
    let dir = Path::new(&dir);
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir)?;
    let core = Core::open(dir, |_| {})?;
    let start = Instant::now();
    let mut folders = Vec::new();
    let mut k = 0;
    for a in 0..10 {
        let top = create(&core, "1", &format!("Folder {a}"), None);
        for b in 0..10 {
            let sub = create(&core, &top, &format!("Folder {a}.{b}"), None);
            for _ in 0..99 {
                create(
                    &core,
                    &sub,
                    &format!("Bookmark {k} word{}", k % 97),
                    Some(&format!("https://site{}.example.com/page/{k}", k % 500)),
                );
                k += 1;
            }
            folders.push(sub);
        }
    }
    let save = start.elapsed().as_secs_f64() * 1000.0;
    drop(core);

    let before = rss_mb();
    let start = Instant::now();
    let core = Core::open(dir, |_| {})?;
    let tree = core.handle(br#"{"action":"bookmarks.getTree","payload":{}}"#);
    let load = start.elapsed().as_secs_f64() * 1000.0;
    let rss = rss_mb();

    let children = core.handle(
        format!(
            r#"{{"action":"bookmarks.getChildren","payload":{{"id":"{}"}}}}"#,
            folders[0]
        )
        .as_bytes(),
    );
    let moved = json::parse(&children)
        .ok()
        .and_then(|list| list.as_array()?[50].get("id")?.as_str().map(str::to_owned))
        .unwrap_or_default();
    let mut times: Vec<f64> = (0..200)
        .map(|i| {
            let target = &folders[if i % 2 == 0 { 7 } else { 0 }];
            let message = format!(
                r#"{{"action":"bookmarks.move","payload":{{"id":"{moved}","parentId":"{target}","index":0}}}}"#
            );
            let start = Instant::now();
            std::hint::black_box(core.handle(message.as_bytes()));
            start.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    times.sort_by(f64::total_cmp);
    writeln!(
        io::stdout().lock(),
        "rust save {save:.1} ms load {load:.2} ms ({} bytes) rss {rss:.1} MB (+{:.1} MB) move p50 {:.3} ms",
        tree.len(),
        rss - before,
        times[100]
    )
}
