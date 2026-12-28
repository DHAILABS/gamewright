import contextlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from qualify_renderer import check_tests, collect
from showcase_metrics import measure, timings


class ShowcaseTiming(unittest.TestCase):
    def test_peak_frame_and_missing_passes(self):
        rows = [dict(frame=i, submit_ms=2, wait_ms=21-i,
                     gpu=dict(scene_ms=i, shadow_ms=0 if i == 1 else None))
                for i in range(1, 21)]
        report = timings(rows, True)
        self.assertEqual(report["wait_ms"], dict(samples=20, median=11, p95=19,
                                                 maximum=20, worst_frame=1))
        self.assertEqual(report["scene_ms"]["worst_frame"], 20)
        self.assertEqual(report["shadow_ms"]["samples"], 1)
        self.assertEqual(report["shadow_ms"]["maximum"], 0)
        self.assertIsNone(report["hud_ms"])

    def test_optional_shadow_and_mirror_passes_do_not_count_absent_frames(self):
        rows = [dict(frame=1, submit_ms=1, wait_ms=2, gpu=dict(scene_ms=1)),
                dict(frame=2, submit_ms=1, wait_ms=2,
                     gpu=dict(scene_ms=1, local_shadows_ms=3, reflection_ms=5, cascades_ms=2))]
        report = timings(rows, True)
        for field, expected in [("local_shadows_ms", 3), ("reflection_ms", 5), ("cascades_ms", 2)]:
            self.assertEqual(report[field]["samples"], 1)
            self.assertEqual(report[field]["median"], expected)
            self.assertEqual(report[field]["worst_frame"], 2)

    def test_cpu_only_requires_disabled_timestamps(self):
        row = dict(frame=3, submit_ms=2, wait_ms=1, gpu=None)
        self.assertIsNone(timings([row], False)["scene_ms"])
        with self.assertRaisesRegex(ValueError, "scene_ms"):
            timings([row], True)

    def test_reject_invalid_samples(self):
        for value in (None, -1, float("inf"), float("nan")):
            with self.subTest(value=value), self.assertRaisesRegex(ValueError, "wait_ms"):
                timings([dict(frame=1, submit_ms=1, wait_ms=value)], False)


class NativeRenderer(unittest.TestCase):
    def test_every_requested_test_must_run(self):
        self.assertEqual(check_tests("test a ... ok\ntest b ... ok\n", ["a", "b"]), ["a", "b"])
        for log in ("running 0 tests", "test a ... ignored", "test a ... ok\ntest a ... ok"):
            with self.subTest(log=log), self.assertRaises(ValueError):
                check_tests(log, ["a"])

    def test_backend_and_frozen_image_failures_preserve_later_results(self):
        report = dict(requested_backend="metal", failures={})
        with contextlib.redirect_stdout(io.StringIO()):
            collect(report, "city", dict, {"backend": "Vulkan"})
            for n in (0, 1):
                collect(report, f"studio-{n}", dict, {"backend": "Metal", "sha256": "unchanged"})
            collect(report, "observatory", dict, {"backend": "Metal"})
        self.assertEqual(set(report["failures"]), {"city", "studio-1"})
        self.assertEqual(report["observatory"]["backend"], "Metal")

    def test_trace_identity_and_absent_counters(self):
        meta = dict(adapter="Example", driver="", backend="Metal", gpu_timing=False)
        rows = [dict(frame=i, ms=5, submit_ms=2, wait_ms=3, gpu=None, peak_rss_kib=None)
                for i in range(2)]
        data = dict(gpu="Example", backend="Metal", driver="", gpu_timing=False)
        with tempfile.TemporaryDirectory() as folder, patch("subprocess.check_output") as binary:
            path = Path(folder)
            (path / "frames.jsonl").write_text("\n".join(map(json.dumps, [meta, *rows])))
            binary.return_value = json.dumps(data)
            result = measure("city", "high", 2, 4, False, path)
            self.assertIsNone(result["growth_kib"])
            self.assertIsNone(result["timings"]["scene_ms"])
            for changes in (dict(backend="Gl"), dict(driver="other"), dict(gpu_timing=True)):
                binary.return_value = json.dumps({**data, **changes})
                with self.subTest(changes=changes), self.assertRaisesRegex(ValueError, "trace"):
                    measure("city", "high", 2, 4, False, path)


if __name__ == "__main__":
    unittest.main()
