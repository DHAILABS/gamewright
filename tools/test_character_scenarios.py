import unittest

from character_scenarios import contacts, coverage, crowd, rendering


class Evidence(unittest.TestCase):
    def test_solo_and_joined_compared_even_when_both_are_frozen(self):
        rows = [
            [r, i, p, 0, int(r == 1 and i < 2)]
            for r, poses in enumerate(((120, 369, 555, 705), (369, 120, 555, 705)))
            for i, p in enumerate(poses)
        ]
        self.assertEqual(rendering(rows)["cross_talk_frames"], 0)
        rows[5][-1] = 0
        self.assertEqual(rendering(rows)["cross_talk_frames"], 1)
        rows[0][3] = 3
        self.assertEqual(rendering(rows)["cross_talk_frames"], 2)
        with self.assertRaises(ValueError):
            rendering(rows[:4])

    def test_lost_contact_is_not_a_new_plant(self):
        annotations = [(0, 1, 3 * i, 3 * i + 2) for i in range(100)]
        motion = [(0, i, [True, True], []) for i in range(300)]
        self.assertEqual(contacts(annotations, motion), 100)
        motion[109][2][1] = False
        with self.assertRaisesRegex(ValueError, "tick 109"):
            contacts(annotations, motion)

    def test_a_projected_but_hidden_rig_does_not_count(self):
        labels = [([i, 10, 20], 10 + i) for i in range(32)]
        data = dict(warmup=1, measured_frames=2, visible_actors=32)
        result = coverage([[], labels, labels[:-1]], data.copy())
        self.assertEqual(result["visible_actors"], 31)
        self.assertEqual(result["frames_with_occluded_actors"], 1)
        with self.assertRaisesRegex(ValueError, "invalid palette"):
            coverage([[], labels, labels[:1] * 32], data.copy())

    def test_crowd_warmup_percentiles_and_frozen_motion(self):
        device = dict(adapter="680M", output=[1280, 720], peak_kib=411, profiled=True)
        rows = [[90, 10, 11]] * 32 + [[12, 10, 8]] * 1710 + [[44, 10, 22]] * 90
        cameras = [
            [(i + 1) * 2, None, None, 32, 0, [[i, 0, 0]] * 32] for i in range(len(rows))
        ]
        cameras[800][3] = 30
        result = crowd(rows, cameras, device)
        self.assertEqual(result["visible_actors"], 30)
        self.assertEqual(result["measured_frames"], 1800)
        self.assertEqual(result["p95_frame_ms"], 12)
        self.assertEqual(result["p99_frame_ms"], 44)
        for camera in cameras:
            camera[5][4] = [2, 0, 0]
        with self.assertRaisesRegex(ValueError, "frozen"):
            crowd(rows, cameras, device)
