import json
from pathlib import Path
import tempfile
import unittest

from frame_report import group, publish


def sample(i, ms):
    return {"frame_ms": ms, "update_ms": 1, "draw_ms": 2, "acquire_ms": 0.1, "present_ms": 4,
            "index": i, "detail": {"counters": {"building_bytes": 2, "token": "never-publish"},
                                    "stages_ms": [["input", 0.1], ["never-publish", 0.4]],
                                    "gpu_main_ms": None}}


def fixture():
    return {"mode": "orbit", "width": 1440, "height": 900,
            "frame_ms": {"p50": 16, "p95": 21, "max": 21, "samples": 3},
            "slowest": sample(2, 21), "over_20ms": 1,
            "hitch_context": [sample(1, 14), sample(2, 21)]}


class TraceTests(unittest.TestCase):
    def test_anonymous_crowd_count_survives_filter(self):
        data = fixture()
        data["hitch_context"][0]["detail"]["counters"]["resident_overlaps"] = 3
        values = group(data)["intervals"][1]["counters"]
        self.assertEqual(values, {"building_bytes": 2, "resident_overlaps": 3})

    def test_pass_timings_are_optional_and_limited_to_known_names(self):
        data = fixture()
        passes = dict(shadow=1.2, cascades=2, local_shadows=3, reflection=4,
                      scene=5, hud=0, post=6, scale=2)
        data["hitch_context"][1]["detail"].update(
            {f"gpu_{name}_ms": ms for name, ms in passes.items()}, gpu_private_ms=9)
        result = group(data)
        self.assertEqual(result["intervals"][2]["passes"], passes)
        self.assertEqual(result["intervals"][1]["passes"], {})

    def test_incomplete_trace_cannot_be_published(self):
        with self.assertRaisesRegex(ValueError, "dropped intervals"):
            group(dict(fixture(), lost_intervals_before=3))

    def test_older_files_keep_missing_intervals_and_delayed_gpu(self):
        data = fixture()
        data["hitch_context"][1]["detail"]["gpu_main_ms"] = 9
        result = group(data)
        self.assertIsNone(result["intervals"][0])
        self.assertEqual(result["intervals"][2]["gpu"], 9)
        self.assertEqual(result["intervals"][2]["between"], 13.9)

    def test_reject_invalid_or_incomplete_timeline(self):
        data = fixture()
        for rows in [[sample(0, 10)], [sample(0, 10)] * 3,
                     [sample(0, 11), sample(1, 16), sample(2, 30)],
                     [sample(0, float("nan")), sample(1, 16), sample(2, 21)]]:
            with self.assertRaises(ValueError):
                group(dict(data, timeline=rows))

    def test_publish_only_selected_numbers(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            path = folder / "raw.jsonl"
            data = fixture()
            data["mode"] = "never-publish"
            data["timeline"] = [sample(0, 16), sample(1, 14), sample(2, 21)]
            path.write_text(json.dumps(data) + "\n" + json.dumps(fixture()))
            with self.assertRaises(ValueError):
                publish(path, "../outside", folder)
            summary = publish(path, "orbit", folder)
            self.assertEqual(summary["samples"], 6)
            self.assertEqual(summary["over"], 2)
            self.assertNotIn("never-publish", (folder / "orbit.json").read_text())
            self.assertEqual(summary["slowest"]["stages"], [["input", 0.1]])
