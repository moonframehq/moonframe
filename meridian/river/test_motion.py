"""The nested compositor can run on either side of a trace-clock wrap."""
from contextlib import redirect_stdout
from io import StringIO
import unittest

from motion import benchmark


class TraceTiming(unittest.TestCase):
    def test_padded_clock_and_rollover(self):
        pair = ("[ 519984.726][rs] <- seat.op_delta, (0, 62)\n"
                "[ 519984.976][rs] -> wm.render_finish()\n")
        wrap = ("[4294967.000][rs] <- seat.op_delta, (0, 66)\n"
                "[      0.250][rs] -> wm.render_finish()\n")
        full = pair.replace(" 519", "1519")
        out = StringIO()
        with redirect_stdout(out):
            benchmark(pair * 50 + wrap + full * 50, ".op_delta,")
        self.assertIn("n=100 p50/95/99 ms=[0.25, 0.25, 0.25]", out.getvalue())

    def test_short_sample_still_fails(self):
        with self.assertRaisesRegex(RuntimeError, "only 0"):
            benchmark("[ 519984.726][rs] <- seat.op_delta, (0, 62)", ".op_delta,")
