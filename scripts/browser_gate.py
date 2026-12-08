#!/usr/bin/env python3
"""Compare a browser-gate run's head with its base, measured in the same window; every metric is lower-is-better.

    browser_gate.py check RUN_DIR LIMITS   exit 1 when the head is over the base by more than a metric's tolerance

RUN_DIR holds startup/ (bench_startup.sh --out of the base and head variants, launched in turn) and
tab-switch.{base,head}.N.txt (make tab-switch-bench's reports, base and head in turn). Machine load moves both sides
alike: a wall time is the median over pairs of head / base, a count the head's median against the base's.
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
                    # -1 is a switch that never showed its frame.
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
    # A frame neither side showed is no regression; one only the head missed is.
    return 1.0 if head == base == float("inf") else float("inf") if head == float("inf") else head / base


def measure(run_dir):
    """Each metric's head and base: a wall time as the median pair ratio over 1, a count as the two medians."""
    pairs, counts = {}, {}
    for head_path in sorted(glob.glob(f"{run_dir}/startup/returning.head.*.json")):
        head, base = startup_marks(head_path), startup_marks(head_path.replace(".head.", ".base."))
        for mark in STARTUP_MARKS:
            if mark in head and mark in base:
                pairs.setdefault(f"startup.{mark}", []).append(ratio(head[mark], base[mark]))
    for head_path in sorted(glob.glob(f"{run_dir}/tab-switch.head.*.txt")):
        (head, head_counts), (base, base_counts) = tab_report(head_path), tab_report(head_path.replace(".head.", ".base."))
        for name in head.keys() & base.keys():
            pairs.setdefault(name, []).append(ratio(head[name], base[name]))
        for name in head_counts.keys() & base_counts.keys():
            counts.setdefault(name, ([], []))
            counts[name][0].append(head_counts[name])
            counts[name][1].append(base_counts[name])
    measured = {name: (statistics.median(values), 1.0) for name, values in pairs.items()}
    measured.update({name: (statistics.median(head), statistics.median(base)) for name, (head, base) in counts.items()})
    return measured


def load(path):
    rows = []
    with open(path, encoding="utf-8") as file:
        for line in file:
            if line.strip() and not line.startswith("#"):
                name, tolerance, unit = line.rstrip("\n").split("\t")
                rows.append([name, float(tolerance), unit])
    return rows


def check(rows, measured):
    failures = 0
    print(f"{'metric':30}{'base':>11}{'head':>11}{'limit':>11}")
    for name, tolerance, unit in rows:
        head, base = measured.get(name, (None, None))
        limit = None if base is None else base * (1 + tolerance)
        bad = head is None or head > limit
        failures += bad
        shown = [f"{value:.3g}" if value is not None else "missing" for value in (base, head, limit)]
        print(f"{name:30}{shown[0]:>11}{shown[1]:>11}{shown[2]:>11} {unit}{'  REGRESSED' if bad else ''}")
    return failures


def main(argv):
    if len(argv) != 4 or argv[1] != "check":
        print(__doc__.strip(), file=sys.stderr)
        return 2
    return 1 if check(load(argv[3]), measure(argv[2])) else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
