#!/usr/bin/env python3
"""Compare a browser-gate run with its baseline; every metric is lower-is-better.

    browser_gate.py check RUN_DIR BASELINE   exit 1 when a metric is over its value by more than its tolerance
    browser_gate.py accept RUN_DIR BASELINE  lower each value the run beat (the ratchet; a raise is a hand edit)
    browser_gate.py quiet                    exit 1 when the Mac is too busy for its numbers to compare

RUN_DIR holds startup.txt (bench_startup.sh's output) and tab-switch.txt (make tab-switch-bench's report).
"""
import os
import re
import sys

TAB_ROWS = {"live background tab": "tab.live", "hidden past trim": "tab.hidden", "discarded tab": "tab.discarded",
            "launch, 20 tabs": "tab.launch20"}


def measure(run_dir):
    metrics = {}
    section = None
    with open(f"{run_dir}/startup.txt", encoding="utf-8") as file:
        for line in file:
            if line.startswith("== "):
                section = line.split()[1]
            elif section == "returning" and (parts := line.split()) and parts[0] in ("windowShown", "chromeVisualReady", "firstContentPainted"):
                metrics[f"startup.{parts[0]}"] = float(parts[1])
    with open(f"{run_dir}/tab-switch.txt", encoding="utf-8") as file:
        for line in file:
            if m := re.match(r"(.+?)\s+n=\s*\d+ swift\s+[\d.]+\s+on screen\s+(-?[\d.]+)", line):
                if m.group(1) in TAB_ROWS:
                    # -1 is a switch that never showed its frame: a failure whatever the baseline.
                    metrics[TAB_ROWS[m.group(1)]] = float(m.group(2)) if float(m.group(2)) >= 0 else float("inf")
            elif m := re.match(r"background (\d+) helpers, \d+ tabs: footprint ([\d.]+) MB, cpu ([\d.]+) ms, wakeups (\d+)", line):
                metrics.update({"background.helpers": float(m.group(1)), "background.footprint": float(m.group(2)),
                                "background.cpu": float(m.group(3)), "background.wakeups": float(m.group(4))})
            elif m := re.match(r"background after trim: footprint ([\d.]+) MB", line):
                metrics["background.trimmed"] = float(m.group(1))
            elif m := re.match(r"after launch, 20 tabs: (\d+) helpers, footprint ([\d.]+) MB", line):
                metrics.update({"launch20.helpers": float(m.group(1)), "launch20.footprint": float(m.group(2))})
    return metrics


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
        shown = "missing" if run is None else f"{run:.1f}"
        print(f"{name:30}{value:11.1f}{shown:>11}{limit:11.1f} {unit}{'  REGRESSED' if bad else ''}")
    return failures


def accept(path, rows, metrics):
    with open(path, encoding="utf-8") as file:
        header = [line for line in file if line.startswith("#")]
    with open(path, "w", encoding="utf-8") as file:
        file.writelines(header)
        for name, value, tolerance, unit in rows:
            run = metrics.get(name, value)
            file.write(f"{name}\t{min(value, run):g}\t{tolerance:g}\t{unit}\n")


def main(argv):
    if argv[1:] == ["quiet"]:
        # Builds elsewhere on the Mac move startup by a fifth and wakeups by double: such a run measures them, not Lilo.
        load, cores = os.getloadavg()[0], os.cpu_count() or 1
        if load > cores / 8:
            print(f"browser-gate: load average {load:.1f} on {cores} cores; run it on a quiet Mac", file=sys.stderr)
            return 1
        return 0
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
