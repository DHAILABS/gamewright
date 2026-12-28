import unittest

from shattered_hardware import adapter, validate


class Evidence(unittest.TestCase):
    def setUp(self):
        self.gpu = dict(sample="The Shattered Kingdom", backend="Metal", device_type="IntegratedGpu",
                        gpu="Test model", median_ms=8., p95_ms=12., p99_ms=13., max_ms=22.)
        self.window = dict(sample="The Shattered Kingdom", backend="Metal", device_type="IntegratedGpu",
                           adapter="Test model", presented=3)

    def test_device_and_window(self):
        self.assertEqual(validate([self.gpu, self.window], "metal", True), "hardware-reported")
        for field in ({"presented": 0}, {"adapter": "Other"}, {"backend": "Vulkan"}):
            with self.assertRaises(ValueError):
                validate([self.gpu, dict(self.window, **field)], "metal", True)
        with self.assertRaises(ValueError):
            validate([self.gpu], "metal", True)

    def test_fallback_and_legacy_reports(self):
        for name in ("Apple Paravirtual device", "Microsoft Basic Render Driver", "llvmpipe"):
            self.assertEqual(adapter(dict(self.gpu, gpu=name)), "software-or-virtual")
        for kind in ("VirtualGpu", "Cpu", None, "Other"):
            with self.assertRaises(ValueError):
                validate([dict(self.gpu, device_type=kind),
                          dict(self.window, device_type=kind)], "metal", True)
        del self.gpu["device_type"]
        self.assertEqual(validate([self.gpu], "metal", False), "unclassified")

    def test_inconsistent_timing(self):
        for value in (0., 18., float("nan")):
            with self.assertRaises(ValueError):
                validate([dict(self.gpu, p95_ms=value)], "metal", False)


if __name__ == "__main__":
    unittest.main()
