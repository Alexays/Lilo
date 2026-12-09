"""Check and ratchet a browser-gate run against its baseline."""
import io
import json
import os
import tempfile
import unittest
from contextlib import redirect_stdout

from browser_gate import check, load, measure

BASE_TABS = """live background tab n=23 swift    2.31  on screen   10.00  max   12.50 ms (median)
discarded tab n= 7 swift    1.83  on screen   14.00  max   16.00 ms (median)
background 9 helpers, 8 tabs: footprint 999.0 MB, cpu 9.0 ms, wakeups 9, energy 6.38 mJ over 30 s
"""
HEAD_TABS = [
    """live background tab n=23 swift    2.31  on screen    9.00  max   12.50 ms (median)
discarded tab n= 7 swift    1.83  on screen   -1.00  max   -1.00 ms (median)
background 9 helpers, 8 tabs: footprint 170.0 MB, cpu 0.5 ms, wakeups 2, energy 6.38 mJ over 30 s
after launch, 20 tabs: 2 helpers, footprint 30.0 MB
""",
    """live background tab n=23 swift    2.31  on screen   12.00  max   12.50 ms (median)
discarded tab n= 7 swift    1.83  on screen   -1.00  max   -1.00 ms (median)
background 9 helpers, 8 tabs: footprint 172.0 MB, cpu 0.4 ms, wakeups 2, energy 6.38 mJ over 30 s
after launch, 20 tabs: 2 helpers, footprint 30.0 MB
""",
    """live background tab n=23 swift    2.31  on screen    8.00  max   12.50 ms (median)
discarded tab n= 7 swift    1.83  on screen   -1.00  max   -1.00 ms (median)
background 9 helpers, 8 tabs: footprint 171.0 MB, cpu 0.6 ms, wakeups 2, energy 6.38 mJ over 30 s
after launch, 20 tabs: 2 helpers, footprint 30.0 MB
""",
]
# Each pair's base is slowed by a different load; the head stays at half of it.
STARTUP = [(400.0, 200.0), (800.0, 400.0), (1000.0, 520.0)]
LIMITS = ("# header\nstartup.firstContentPainted\t0.05\tx base\ntab.live\t0.25\tx base\n"
          "tab.discarded\t0.25\tx base\nbackground.wakeups\t0\tin 30 s\nbackground.footprint\t0.02\tMB\n")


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
        self.limits = os.path.join(self.dir, "limits.tsv")
        self.write("limits.tsv", LIMITS)

    def write(self, name, text):
        with open(os.path.join(self.dir, name), "w", encoding="utf-8") as file:
            file.write(text)

    def test_wall_times_are_pair_ratios_and_counts_both_medians(self):
        metrics = measure(self.dir)
        self.assertEqual(metrics["startup.firstContentPainted"], (0.5, 1.0))
        self.assertEqual(metrics["tab.live"], (0.9, 1.0))
        self.assertEqual(metrics["background.footprint"], (171.0, 999.0))
        self.assertEqual(metrics["background.wakeups"], (2.0, 9.0))
        self.assertNotIn("launch20.footprint", metrics, "the base has no such row")

    def test_a_frame_only_the_head_missed_and_an_extra_wakeup_fail(self):
        for i in (1, 2, 3):
            self.write(f"tab-switch.base.{i}.txt", BASE_TABS.replace("wakeups 9", "wakeups 1"))
        with redirect_stdout(io.StringIO()) as out:
            failures = check(load(self.limits), measure(self.dir))
        self.assertEqual(failures, 2)
        regressed = [line.split()[0] for line in out.getvalue().splitlines() if "REGRESSED" in line]
        self.assertEqual(regressed, ["tab.discarded", "background.wakeups"])

    def test_a_frame_neither_side_showed_is_no_regression(self):
        for i in (1, 2, 3):
            self.write(f"tab-switch.base.{i}.txt", BASE_TABS.replace("on screen   14.00", "on screen   -1.00"))
        self.assertEqual(measure(self.dir)["tab.discarded"], (1.0, 1.0))

if __name__ == "__main__":
    unittest.main()
