import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


class FrameBudget(unittest.TestCase):
    def test_optional_gpu_passes_keep_individual_sample_counts(self):
        tool = Path(__file__).with_name("frame-budget.py")
        with tempfile.TemporaryDirectory() as d:
            report = Path(d) / "frames.jsonl"
            row = dict(width=1280, height=800, mode="town", frame_ms=dict(p50=11, p95=15),
                       gpu_post_ms=dict(p95=2.3, samples=10), gpu_cascades_ms=None,
                       gpu_local_shadows_ms=dict(p95=3.2, samples=4))
            report.write_text(json.dumps(row))
            result = subprocess.check_output([sys.executable, str(tool), str(report)], text=True)
            self.assertIn("post 2.30 ms (10)", result)
            self.assertIn("local_shadows 3.20 ms (4)", result)
            self.assertNotIn("cascades", result)

    def test_memory_budget_requires_real_observations(self):
        tool = Path(__file__).with_name("frame-budget.py")
        with tempfile.TemporaryDirectory() as d:
            report = Path(d) / "frames.json"
            for rss, code in [(1024, 0), (1025, 1), (None, 2)]:
                row = dict(width=1280, height=800, mode="town", peak_rss_kib=rss,
                           frame_ms=dict(p50=11, p95=15))
                report.write_text(json.dumps(row))
                result = subprocess.run([sys.executable, str(tool), str(report), "--max-rss-mib", "1"],
                                        capture_output=True)
                self.assertEqual(result.returncode, code, result.stderr)
