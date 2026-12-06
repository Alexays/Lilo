//! `history_bench build <dir>` records a million synthetic visits; `history_bench query <dir>` opens that history and
//! times 300 searches, with the process's resident memory, then the same searches as messages through the app's entry
//! point. The history and queries match the Swift store's bench.

#![expect(
    clippy::cast_possible_truncation,
    reason = "synthetic data: the casts are of small positive values"
)]

use std::io::{self, Write};
use std::path::Path;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use lilo_core::handler::Core;
use lilo_store::history::History;

const SYLLABLES: [&str; 16] = [
    "ka", "lo", "mi", "ne", "ru", "sa", "to", "vi", "pe", "da", "fu", "go", "hi", "ju", "be", "zo",
];
const PAGES: u64 = 200_000;

fn word(i: usize) -> String {
    [
        SYLLABLES[i & 15],
        SYLLABLES[(i >> 4) & 15],
        SYLLABLES[(i >> 8) & 3],
    ]
    .concat()
}

const fn mix(j: u64, k: u64) -> usize {
    ((j.wrapping_mul(2_654_435_761)
        .wrapping_add(k.wrapping_mul(40503))
        >> 7)
        & 1023) as usize
}

fn page(j: u64) -> (String, String) {
    (
        format!(
            "https://site{}.example.com/{}/{}-{j}",
            j % 5000,
            word(mix(j, 1)),
            word(mix(j, 2))
        ),
        format!(
            "{} {} {}",
            word(mix(j, 3)),
            word(mix(j, 4)),
            word(mix(j, 5))
        ),
    )
}

fn queries() -> Vec<String> {
    (0..300u64)
        .map(|q| {
            let mut query = word(mix(q, 7))[..2 + q as usize % 5].to_owned();
            if q % 3 == 0 {
                query.push(' ');
                query.push_str(&word(mix(q, 8))[..3]);
            }
            query
        })
        .collect()
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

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

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let mut out = io::stdout().lock();
    let dir = Path::new(args.get(2).map_or(".", String::as_str));
    match args.get(1).map(String::as_str) {
        Some("build") => {
            std::fs::create_dir_all(dir)?;
            let mut history = History::open(dir)?;
            let start = Instant::now();
            let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
            for _ in 0..1_000_000 {
                state ^= state >> 12;
                state ^= state << 25;
                state ^= state >> 27;
                let r = state.wrapping_mul(0x2545_F491_4F6C_DD1D);
                let j = if r & 1 == 0 {
                    (r >> 11) % PAGES
                } else {
                    (r >> 11) % 2000
                };
                let (url, title) = page(j);
                history.record_visit(&url, &title, None, now_ms())?;
            }
            drop(history);
            let mut history = History::open(dir)?;
            writeln!(
                out,
                "built in {:.1} s, pages {}",
                start.elapsed().as_secs_f64(),
                history.usage().0
            )?;
        }
        Some("query") => {
            let before = rss_mb();
            let mut history = History::open(dir)?;
            let queries = queries();
            let now = now_ms();
            for query in &queries {
                std::hint::black_box(history.search(query, 24, now));
            }
            let mut hits = 0;
            let mut times: Vec<f64> = queries
                .iter()
                .map(|query| {
                    let start = Instant::now();
                    hits += history.search(query, 24, now).len();
                    start.elapsed().as_secs_f64() * 1000.0
                })
                .collect();
            times.sort_by(f64::total_cmp);
            let rss = rss_mb();
            drop(history);
            let core = Core::open(dir, |_| {})?;
            let messages: Vec<String> = queries
                .iter()
                .map(|query| {
                    format!(r#"{{"action":"search","payload":{{"query":"{query}","limit":24}}}}"#)
                })
                .collect();
            let mut handled: Vec<f64> = messages
                .iter()
                .map(|message| {
                    let start = Instant::now();
                    std::hint::black_box(core.handle(message.as_bytes()));
                    start.elapsed().as_secs_f64() * 1000.0
                })
                .collect();
            handled.sort_by(f64::total_cmp);
            writeln!(
                out,
                "rust p50 {:.3} ms p90 {:.3} ms hits {hits} rss {rss:.1} MB delta {:.1} MB handler p50 {:.3} ms",
                times[times.len() / 2],
                times[times.len() * 9 / 10],
                rss - before,
                handled[handled.len() / 2]
            )?;
        }
        _ => writeln!(out, "usage: history_bench build <dir> | query <dir>")?,
    }
    Ok(())
}
