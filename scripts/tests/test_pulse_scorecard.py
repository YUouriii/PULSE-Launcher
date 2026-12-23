"""Synthetic scorecard parsing tests. Run from the checkout with unittest."""

import importlib.util
from pathlib import Path
import sys
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / "pulse-scorecard.py"
SPEC = importlib.util.spec_from_file_location("pulse_scorecard", SCRIPT)
scorecard = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = scorecard
SPEC.loader.exec_module(scorecard)


class SendprepTests(unittest.TestCase):
    def test_gained_per_frame_is_weighted_average_of_windows(self):
        log = "\n".join((
            "[stderr] 2026-12-23T02:04:00.000000Z  INFO larp_gpu::host::sendprep: "
            "send as prepared (LARP_SEND_AS_PREPARED=1) last 5 s: frames=100 calls=200 "
            "split_calls=2 small_calls=50 busy_calls=100 groups_per_frame=0.5 "
            "sent_early_per_frame=0.25 ms_gained_per_frame=0.5",
            "[stderr] 2026-12-23T02:04:05.000000Z  INFO larp_gpu::host::sendprep: "
            "send as prepared (LARP_SEND_AS_PREPARED=1) last 5 s: frames=300 calls=600 "
            "split_calls=6 small_calls=150 busy_calls=300 groups_per_frame=0.5 "
            "sent_early_per_frame=0.75 ms_gained_per_frame=1.0",
            "[stderr] 2026-12-23T02:04:02.000000Z  INFO larp_gpu::host: "
            "30.0 fps, 33.3 ms/frame, 100 draws/frame",
        ))
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "launcher.log"
            path.write_text(log, encoding="utf-8")
            sessions = scorecard.parse([path], split_gap=300)
        self.assertEqual(len(sessions), 1)
        summary = sessions[0].summary()["sendprep"]
        self.assertEqual(summary["samples"], 2)
        self.assertEqual(sessions[0].sendprep["frames"], 400)
        self.assertEqual(summary["gained_ms_per_frame"], 0.88)


if __name__ == "__main__":
    unittest.main()
