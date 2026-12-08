"""Check and ratchet a browser-gate run against its baseline."""
import io
import json
import os
import tempfile
import unittest
from contextlib import redirect_stdout

from browser_gate import accept, check, load, measure

BASE_TABS = """live background tab n=23 swift    2.31  on screen   10.00  max   12.50 ms (median)
discarded tab n= 7 swift    1.83  on screen   14.00  max   16.00 ms (median)
background 9 helpers, 8 tabs: footprint 999.0 MB, cpu 9.0 ms, wakeups 9, energy 6.38 mJ over 10 s
"""
HEAD_TABS = [
    """live background tab n=23 swift    2.31  on screen    9.00  max   12.50 ms (median)
discarded tab n= 7 swift    1.83  on screen   -1.00  max   -1.00 ms (median)
background 9 helpers, 8 tabs: footprint 170.0 MB, cpu 0.5 ms, wakeups 2, energy 6.38 mJ over 10 s
after launch, 20 tabs: 2 helpers, footprint 30.0 MB
""",
    """live background tab n=23 swift    2.31  on screen   12.00  max   12.50 ms (median)
discarded tab n= 7 swift    1.83  on screen   -1.00  max   -1.00 ms (median)
background 9 helpers, 8 tabs: footprint 172.0 MB, cpu 0.4 ms, wakeups 2, energy 6.38 mJ over 10 s
after launch, 20 tabs: 2 helpers, footprint 30.0 MB
""",
    """live background tab n=23 swift    2.31  on screen    8.00  max   12.50 ms (median)
discarded tab n= 7 swift    1.83  on screen   -1.00  max   -1.00 ms (median)
background 9 helpers, 8 tabs: footprint 171.0 MB, cpu 0.6 ms, wakeups 2, energy 6.38 mJ over 10 s
after launch, 20 tabs: 2 helpers, footprint 30.0 MB
""",
]
# Each pair's base is slowed by a different load; the head stays at half of it.
STARTUP = [(400.0, 200.0), (800.0, 400.0), (1000.0, 520.0)]
BASELINE = ("# header\nstartup.firstContentPainted\t1\t0.05\tx base\ntab.live\t1\t0.25\tx base\n"
            "tab.discarded\t1\t0.25\tx base\nbackground.wakeups\t1\t0\tin 10 s\nlaunch20.footprint\t30.5\t0.02\tMB\n")


class BrowserGateTests(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()
        os.mkdir(os.path.join(self.dir, "startup"))
        for i, head in enumerate(HEAD_TABS, 1):
            self.write(f"tab-switch.base.{i}.txt", BASE_TABS)
            self.write(f"tab-switch.head.{i}.txt", head)
        for i, (base, head) in enumerate(STARTUP, 1):
            for variant, painted in (("base", base), ("head", head)):
                marks = [{"event": "firstContentPainted", "totalMilliseconds": painted},
                         {"event": "firstContentPainted", "totalMilliseconds": 9999.0}]
                self.write(f"startup/returning.{variant}.{i}.json", json.dumps({"marks": marks}))
        self.baseline = os.path.join(self.dir, "baseline.tsv")
        self.write("baseline.tsv", BASELINE)

    def write(self, name, text):
        with open(os.path.join(self.dir, name), "w", encoding="utf-8") as file:
            file.write(text)

    def test_wall_times_are_pair_ratios_and_counts_the_head_median(self):
        metrics = measure(self.dir)
        self.assertEqual(metrics["startup.firstContentPainted"], 0.5)
        self.assertEqual(metrics["tab.live"], 0.9)
        self.assertEqual(metrics["background.footprint"], 171.0)
        self.assertEqual(metrics["background.wakeups"], 2.0)
        self.assertEqual(metrics["launch20.footprint"], 30.0)

    def test_a_frame_that_never_showed_and_an_extra_wakeup_fail(self):
        with redirect_stdout(io.StringIO()) as out:
            failures = check(load(self.baseline), measure(self.dir))
        self.assertEqual(failures, 2)
        regressed = [line.split()[0] for line in out.getvalue().splitlines() if "REGRESSED" in line]
        self.assertEqual(regressed, ["tab.discarded", "background.wakeups"])

    def test_accept_lowers_only_the_counts_the_run_beat(self):
        accept(self.baseline, load(self.baseline), measure(self.dir))
        values = {name: value for name, value, _, _ in load(self.baseline)}
        self.assertEqual(values, {"startup.firstContentPainted": 1, "tab.live": 1, "tab.discarded": 1,
                                  "background.wakeups": 1, "launch20.footprint": 30})
        with open(self.baseline, encoding="utf-8") as file:
            self.assertTrue(file.readline().startswith("# header"))


if __name__ == "__main__":
    unittest.main()
