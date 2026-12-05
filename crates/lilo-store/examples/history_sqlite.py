# The same history in SQLite FTS5 with Lilo's schema and queries, for comparison with history_bench.
# Usage: python3 -I history_sqlite.py <dir written by history_bench gen>
import os, resource, sqlite3, sys, time

QUERIES = ["git", "ka", "kalo", "kalomi", "kalomi re", "tovuda.com", "zuzuzu", "ne ra"]
NOW_MS = 1_800_000_000_000
directory = sys.argv[1]
path = os.path.join(directory, "history.sqlite")
if not os.path.exists(path):
    db = sqlite3.connect(path)
    db.executescript("""
        CREATE TABLE history (id INTEGER PRIMARY KEY, url TEXT UNIQUE, title TEXT, visitCount INTEGER, lastVisitedAt REAL);
        CREATE INDEX idx_history_visitCount_lastVisitedAt ON history(visitCount, lastVisitedAt);
        CREATE VIRTUAL TABLE historyFts USING fts5(url, title, content='history', content_rowid='rowid');
    """)
    start = time.perf_counter()
    with open(os.path.join(directory, "pages.tsv")) as tsv:
        rows = (line.rstrip("\n").split("\t") for line in tsv)
        db.executemany("INSERT OR IGNORE INTO history (url, title, visitCount, lastVisitedAt) VALUES (?, ?, ?, ?)",
                       ((u, t, int(v), (int(l) / 1000) / 86400 + 2440587.5) for u, t, v, l in rows))
    db.execute("INSERT INTO historyFts(historyFts) VALUES ('rebuild')")
    db.commit()
    db.close()
    print(f"write: {(time.perf_counter() - start) * 1000:.0f} ms")

before = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
start = time.perf_counter()
db = sqlite3.connect(path)
db.execute("SELECT count(*) FROM history").fetchone()
print(f"open: {(time.perf_counter() - start) * 1000:.3f} ms, file {os.path.getsize(path) // 1024} KiB")
now_jd = (NOW_MS / 1000) / 86400 + 2440587.5
sql = """SELECT history.url FROM history JOIN historyFts ON historyFts.rowid = history.rowid WHERE historyFts MATCH ?
         ORDER BY history.visitCount / (1.0 + (? - history.lastVisitedAt) / 7) DESC LIMIT 10"""
for query in QUERIES:
    match = " ".join('"' + term.replace('"', '""') + '"*' for term in query.split())
    times = []
    for _ in range(50):
        start = time.perf_counter()
        db.execute(sql, (match, now_jd)).fetchall()
        times.append((time.perf_counter() - start) * 1e6)
    times.sort()
    top = (db.execute(sql, (match, now_jd)).fetchone() or [""])[0]
    print(f"{query:>12}: p50 {times[25]:>8.0f} us, p90 {times[45]:>8.0f} us  top {top}")
print(f"max rss growth: +{(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss - before) // 1024} KiB")
