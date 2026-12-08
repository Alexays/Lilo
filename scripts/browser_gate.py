#!/usr/bin/env python3
"""Compare a browser-gate run with its baseline; every metric is lower-is-better.

    browser_gate.py check RUN_DIR BASELINE   exit 1 when a metric is over its value by more than its tolerance
    browser_gate.py accept RUN_DIR BASELINE  lower each count the run beat (the ratchet; a raise is a hand edit)

RUN_DIR holds startup/ (bench_startup.sh --out of the base and head variants, launched in turn) and
tab-switch.{base,head}.N.txt (make tab-switch-bench's reports, base and head in turn). Machine load moves wall times,
not counts: a wall time is the median over pairs of head / base, a count the median over the head's runs.
"""
import glob
import json
import re
import statistics
import sys

TAB_ROWS = {"live background tab": "tab.live", "hidden past trim": "tab.hidden", "discarded tab": "tab.discarded",
            "launch, 20 tabs": "tab.launch20"}
STARTUP_MARKS = ("windowShown", "chromeVisualReady", "firstContentPainted")


def tab_report(path):
    times, counts = {}, {}
    with open(path, encoding="utf-8") as file:
        for line in file:
            if m := re.match(r"(.+?)\s+n=\s*\d+ swift\s+[\d.]+\s+on screen\s+(-?[\d.]+)", line):
                if m.group(1) in TAB_ROWS:
                    # -1 is a switch that never showed its frame: a failure whatever the base.
                    times[TAB_ROWS[m.group(1)]] = float(m.group(2)) if float(m.group(2)) >= 0 else float("inf")
            elif m := re.match(r"background (\d+) helpers, \d+ tabs: footprint ([\d.]+) MB, cpu ([\d.]+) ms, wakeups (\d+)", line):
                counts.update({"background.helpers": float(m.group(1)), "background.footprint": float(m.group(2)),
                               "background.cpu": float(m.group(3)), "background.wakeups": float(m.group(4))})
            elif m := re.match(r"background after trim: footprint ([\d.]+) MB", line):
                counts["background.trimmed"] = float(m.group(1))
            elif m := re.match(r"after launch, 20 tabs: (\d+) helpers, footprint ([\d.]+) MB", line):
                counts.update({"launch20.helpers": float(m.group(1)), "launch20.footprint": float(m.group(2))})
    return times, counts


def startup_marks(path):
    marks = {}
    with open(path, encoding="utf-8") as file:
        for mark in json.load(file)["marks"]:
            marks.setdefault(mark["event"], mark["totalMilliseconds"])
    return marks


def ratio(head, base):
    return float("inf") if head == float("inf") else head / base


def measure(run_dir):
    pairs, counts = {}, {}
    for head_path in sorted(glob.glob(f"{run_dir}/startup/returning.head.*.json")):
        head, base = startup_marks(head_path), startup_marks(head_path.replace(".head.", ".base."))
        for mark in STARTUP_MARKS:
            if mark in head and mark in base:
                pairs.setdefault(f"startup.{mark}", []).append(ratio(head[mark], base[mark]))
    for head_path in sorted(glob.glob(f"{run_dir}/tab-switch.head.*.txt")):
        (head, head_counts), (base, _) = tab_report(head_path), tab_report(head_path.replace(".head.", ".base."))
        for name in head.keys() & base.keys():
            pairs.setdefault(name, []).append(ratio(head[name], base[name]))
        for name, value in head_counts.items():
            counts.setdefault(name, []).append(value)
    return {name: statistics.median(values) for name, values in (pairs | counts).items()}


def load(path):
    rows = []
    with open(path, encoding="utf-8") as file:
        for line in file:
            if line.strip() and not line.startswith("#"):
                name, value, tolerance, unit = line.rstrip("\n").split("\t")
                rows.append([name, float(value), float(tolerance), unit])
    return rows


def check(rows, metrics):
    failures = 0
    print(f"{'metric':30}{'baseline':>11}{'run':>11}{'limit':>11}")
    for name, value, tolerance, unit in rows:
        run = metrics.get(name)
        limit = value * (1 + tolerance)
        bad = run is None or run > limit
        failures += bad
        shown = "missing" if run is None else f"{run:.3g}" if unit == "x base" else f"{run:.1f}"
        print(f"{name:30}{value:11.1f}{shown:>11}{limit:11.3g} {unit}{'  REGRESSED' if bad else ''}")
    return failures


def accept(path, rows, metrics):
    with open(path, encoding="utf-8") as file:
        header = [line for line in file if line.startswith("#")]
    with open(path, "w", encoding="utf-8") as file:
        file.writelines(header)
        for name, value, tolerance, unit in rows:
            # A ratio holds to its base whatever one run did; only counts ratchet.
            run = value if unit == "x base" else metrics.get(name, value)
            file.write(f"{name}\t{min(value, run):g}\t{tolerance:g}\t{unit}\n")


def main(argv):
    if len(argv) != 4 or argv[1] not in ("check", "accept"):
        print(__doc__.strip(), file=sys.stderr)
        return 2
    rows, metrics = load(argv[3]), measure(argv[2])
    if argv[1] == "accept":
        accept(argv[3], rows, metrics)
        return 0
    return 1 if check(rows, metrics) else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
