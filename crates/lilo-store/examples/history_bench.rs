//! `history_bench gen <pages> <dir>` writes a synthetic history (index and TSV for the SQLite comparison);
//! `history_bench query <dir>` opens the index and times the queries, with the process's resident memory.

#![expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "synthetic data: the casts are of small positive values"
)]

use std::io::{self, Write};
use std::path::Path;
use std::time::Instant;

use lilo_store::history::{self, History, PageInput};

const NOW_MS: i64 = 1_800_000_000_000;
pub const QUERIES: [&str; 8] = [
    "git",
    "ka",
    "kalo",
    "kalomi",
    "kalomi re",
    "tovuda.com",
    "zuzuzu",
    "ne ra",
];

struct Rng(u64);

impl Rng {
    const fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Skewed toward 0: a few words and hosts are everywhere, most are rare, as in a real history.
    fn skewed(&mut self, n: usize) -> usize {
        ((self.unit().powi(3) * n as f64) as usize).min(n - 1)
    }
}

fn words() -> Vec<String> {
    const SYLLABLES: [&str; 20] = [
        "ka", "lo", "mi", "re", "to", "vu", "da", "ne", "si", "po", "ga", "fe", "ri", "mo", "zu",
        "ta", "be", "la", "no", "ki",
    ];
    let mut words = vec!["git".to_owned(), "kalomi".to_owned(), "tovuda".to_owned()];
    let mut rng = Rng(7);
    while words.len() < 6000 {
        let count = 2 + rng.next() % 3;
        words.push(
            (0..count)
                .map(|_| SYLLABLES[(rng.next() % 20) as usize])
                .collect(),
        );
    }
    words
}

fn generate(count: usize) -> Vec<PageInput> {
    let words = words();
    let mut rng = Rng(42);
    (0..count)
        .map(|_| {
            let host = &words[rng.skewed(4000)];
            let path: Vec<&str> = (0..=rng.next() % 4)
                .map(|_| words[rng.skewed(words.len())].as_str())
                .collect();
            let title: Vec<&str> = (0..3 + rng.next() % 6)
                .map(|_| words[rng.skewed(words.len())].as_str())
                .collect();
            PageInput {
                url: format!(
                    "https://www.{host}.com/{}?id={}",
                    path.join("/"),
                    rng.next() % 100_000
                ),
                title: title.join(" "),
                visit_count: 1 + (rng.unit().powi(4) * 300.0) as u32,
                last_visited_ms: NOW_MS - (rng.unit() * 730.0 * 86_400_000.0) as i64,
            }
        })
        .collect()
}

fn rss_kib() -> u64 {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output();
    out.ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let mut out = io::stdout().lock();
    match args.get(1).map(String::as_str) {
        Some("gen") => {
            let count: usize = args[2].parse().expect("page count");
            let dir = Path::new(&args[3]);
            std::fs::create_dir_all(dir)?;
            let pages = generate(count);
            let start = Instant::now();
            history::write(&dir.join("history.idx"), &pages)?;
            writeln!(
                out,
                "write {count} pages: {:.0} ms",
                start.elapsed().as_secs_f64() * 1000.0
            )?;
            let mut tsv = io::BufWriter::new(std::fs::File::create(dir.join("pages.tsv"))?);
            for p in &pages {
                writeln!(
                    tsv,
                    "{}\t{}\t{}\t{}",
                    p.url, p.title, p.visit_count, p.last_visited_ms
                )?;
            }
        }
        Some("query") => {
            let path = Path::new(&args[2]).join("history.idx");
            let before = rss_kib();
            let start = Instant::now();
            let history = History::open(&path)?;
            writeln!(
                out,
                "open: {:.3} ms, {} pages, file {} KiB",
                start.elapsed().as_secs_f64() * 1000.0,
                history.len(),
                std::fs::metadata(&path)?.len() / 1024
            )?;
            for query in QUERIES {
                let mut times: Vec<f64> = (0..50)
                    .map(|_| {
                        let start = Instant::now();
                        let hits = history.search(query, 10, NOW_MS);
                        std::hint::black_box(hits);
                        start.elapsed().as_secs_f64() * 1e6
                    })
                    .collect();
                times.sort_by(f64::total_cmp);
                let first = history
                    .search(query, 10, NOW_MS)
                    .first()
                    .map(|p| p.url.to_owned())
                    .unwrap_or_default();
                writeln!(
                    out,
                    "{query:>12}: p50 {:>8.0} us, p90 {:>8.0} us  top {first}",
                    times[25], times[45]
                )?;
            }
            writeln!(
                out,
                "rss after queries: +{} KiB over the process before open",
                rss_kib().saturating_sub(before)
            )?;
        }
        _ => writeln!(out, "usage: history_bench gen <pages> <dir> | query <dir>")?,
    }
    Ok(())
}
