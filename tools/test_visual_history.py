from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase
from visual_history import History


class VisualTests(TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.out = Path(tmp.name) / "target"
        self.history = History(self.out, self.out.parent)

    def test_preserve_originals_and_expose_only_changed_pairs(self):
        before = self.history.archive(b"before")
        after = self.history.archive(b"after")
        self.assertEqual(before, self.history.archive(b"before"))
        self.assertEqual(len(list((self.out / "blobs").iterdir())), 2)
        baseline = {"test": {"captures": {"same.png": before, "x.png": before}},
                    "unselected": {"captures": {"z.png": after}}}
        current = {"test": {"captures": {"same.png": before, "x.png": after}}}
        report = self.history.compare(baseline, current)
        self.assertEqual(report["identical"], 1)
        self.assertEqual(len(report["changes"]), 1)
        self.assertRegex(report["changes"][0]["url"], r"#[a-f0-9]{24}~[a-f0-9]{24}~50$")
        self.assertEqual({p.read_bytes() for p in self.out.rglob("*.png")}, {b"before", b"after"})
        self.assertEqual(self.history.compare(current, current)["changes"], [])

    def test_detect_missing_and_corrupt_blobs(self):
        first = self.history.archive(b"first")
        second = self.history.archive(b"second")
        def report(key):
            return {"scene": {"captures": {"example.png": key}}}
        self.assertEqual(len(self.history.compare({}, report(second))["changes"]), 1)
        (self.out / "blobs" / first).write_bytes(b"bad")
        with self.assertRaisesRegex(ValueError, "checksum"):
            self.history.compare(report(first), report(second))
        self.history.archive(b"first")
        (self.out / "blobs" / first).unlink()
        with self.assertRaisesRegex(ValueError, "missing"):
            self.history.compare(report(first), report(second))

    def test_rgba_differences_and_resize(self):
        from io import BytesIO
        try:
            from PIL import Image
        except ImportError:
            self.skipTest("Pillow unavailable")
        def report(image):
            buffer = BytesIO()
            image.save(buffer, format="PNG")
            return {"sample": {"captures": {"scene.png": self.history.archive(buffer.getvalue())}}}
        img = Image.new("RGBA",(10,8),(0,0,0,255))
        first = report(img)
        img.putpixel((1,4),(1,0,0,255))
        img.putpixel((6,3),(0,0,0,0))
        img.putpixel((4,5),(0,6,0,255))
        detail = self.history.compare(first,report(img))["changes"][0]["difference"]
        self.assertEqual(detail["changed"],3)
        self.assertEqual(detail["above_one"],2)
        self.assertEqual(detail["above_eight"],1)
        self.assertEqual(detail["bounds"],(1,3,7,6))
        self.assertEqual(detail["max_delta"],255)
        self.assertEqual(detail["pixels"],80)
        self.assertTrue(any(self.out.rglob("delta.png")))
        resize = self.history.compare(first, report(img.resize((5,4))))["changes"][0]
        self.assertEqual(resize["difference"]["status"],"resized")
