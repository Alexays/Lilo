"""Check and ratchet a browser-gate run against its baseline."""
import io
import os
import tempfile
import unittest
from contextlib import redirect_stdout

from browser_gate import accept, check, load, measure

STARTUP = """
== onboarding (5 launches per variant, median ms)
firstContentPainted                              900.0

== returning (5 launches per variant, median ms)
mark                                           default
windowShown                                      200.0
firstContentPainted                              500.0
"""
TABS = """live background tab n=23 swift    2.31  on screen    9.00  max   12.50 ms (median)
discarded tab n= 7 swift    1.83  on screen   -1.00  max   -1.00 ms (median)
background 9 helpers, 8 tabs: footprint 170.0 MB, cpu 0.5 ms, wakeups 2, energy 6.38 mJ over 10 s
after launch, 20 tabs: 2 helpers, footprint 30.0 MB
"""
BASELINE = "# header\nstartup.firstContentPainted\t510\t0.05\tms\ntab.live\t10\t0.25\tms\ntab.discarded\t14\t0.25\tms\nbackground.wakeups\t1\t0\tin 10 s\nlaunch20.footprint\t30\t0.02\tMB\n"


class BrowserGateTests(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()
        for name, text in (("startup.txt", STARTUP), ("tab-switch.txt", TABS)):
            with open(os.path.join(self.dir, name), "w", encoding="utf-8") as file:
                file.write(text)
        self.baseline = os.path.join(self.dir, "baseline.tsv")
        with open(self.baseline, "w", encoding="utf-8") as file:
            file.write(BASELINE)

    def test_the_returning_launch_and_each_row_are_measured(self):
        metrics = measure(self.dir)
        self.assertEqual(metrics["startup.firstContentPainted"], 500.0)
        self.assertEqual(metrics["tab.live"], 9.0)
        self.assertEqual(metrics["background.wakeups"], 2.0)
        self.assertEqual(metrics["launch20.footprint"], 30.0)

    def test_a_frame_that_never_showed_and_an_extra_wakeup_fail(self):
        with redirect_stdout(io.StringIO()) as out:
            failures = check(load(self.baseline), measure(self.dir))
        self.assertEqual(failures, 2)
        regressed = [line.split()[0] for line in out.getvalue().splitlines() if "REGRESSED" in line]
        self.assertEqual(regressed, ["tab.discarded", "background.wakeups"])

    def test_accept_lowers_only_what_the_run_beat(self):
        accept(self.baseline, load(self.baseline), measure(self.dir))
        values = {name: value for name, value, _, _ in load(self.baseline)}
        self.assertEqual(values, {"startup.firstContentPainted": 500, "tab.live": 9, "tab.discarded": 14,
                                  "background.wakeups": 1, "launch20.footprint": 30})
        with open(self.baseline, encoding="utf-8") as file:
            self.assertTrue(file.readline().startswith("# header"))


if __name__ == "__main__":
    unittest.main()
