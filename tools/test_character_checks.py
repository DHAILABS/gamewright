import json
from pathlib import Path
import tempfile
import unittest

from character_checks import TARGETS, assess, foundations


class Qualification(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.reviews = Path(tmp.name)
        self.checks = {}
        # Synthetic boundary values exercise the checker only. They never enter a run.
        for area, targets in TARGETS.items():
            evidence = {metric: limits[0] for metric, limits in targets.items()}
            evidence["motion_sha256"] = "a" * 64
            captures = {"front.png": "b" * 64, "side.png": "c" * 64}
            self.checks["cast-" + area] = dict(status="passed", evidence=evidence, captures=captures)
            review = dict(captures=captures, motion_sha256=evidence["motion_sha256"],
                          normal_speed="front", slow_motion="side", failure_case="cancel",
                          reuse="second fixture", limitations="one adapter", open_issues=[])
            (self.reviews / f"{area}.json").write_text(json.dumps(review))

    def test_requires_all_eight_and_the_playable_scene(self):
        self.assertEqual(len(TARGETS), 9)
        self.assertEqual(assess(self.checks, self.reviews), {})
        del self.checks["cast-tavern"]
        self.checks["cast-face"]["status"] = "blocked"
        self.assertEqual(set(assess(self.checks, self.reviews)), {"tavern", "face"})
        self.assertEqual(set(assess({}, self.reviews)), set(TARGETS))

    def test_passing_test_cannot_override_bad_measurements(self):
        evidence = self.checks["cast-locomotion"]["evidence"]
        for value in (None, -1, True, float("nan"), float("inf"), 20.01):
            with self.subTest(slide=value):
                evidence["max_slide_mm"] = value
                self.assertIn("locomotion", assess(self.checks, self.reviews))
        self.checks["cast-crowd"]["evidence"].update(p95_frame_ms=32, p99_frame_ms=31)
        self.assertIn("crowd", assess(self.checks, self.reviews))
        self.checks["cast-rendering"]["evidence"]["independent_rigs"] = 4.5
        self.assertIn("rendering", assess(self.checks, self.reviews))

    def test_old_visual_review_and_open_findings_block(self):
        self.checks["cast-secondary"]["captures"]["side.png"] = "d" * 64
        self.checks["cast-face"]["evidence"]["motion_sha256"] = "e" * 64
        (self.reviews / "residents.json").unlink()
        path = self.reviews / "interaction.json"
        path.write_text(json.dumps(dict(json.loads(path.read_text()), open_issues=["clips through hand"])))
        self.assertEqual(set(assess(self.checks, self.reviews)),
                         {"secondary", "face", "residents", "interaction"})

    def test_empty_or_ignored_cargo_filter_fails(self):
        for summary in (b"", b"0 passed; 0 failed; 0 ignored;", b"9 passed; 0 failed; 1 ignored;"):
            with self.assertRaises(ValueError):
                foundations(lambda _: b"test result: ok. " + summary)


if __name__ == "__main__":
    unittest.main()
