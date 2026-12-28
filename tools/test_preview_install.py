"""Exercise updates in disposable directories with no external services."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zipfile

from sdk import VERSION
import starter_package as starter
import preview_install as setup


class ExportTargets(unittest.TestCase):
    def test_preflight_precedes_inspection_and_build(self):
        with patch.object(starter, "run", return_value=b"rustc 1.99\nhost: unsupported-test-machine\n") as run:
            with self.assertRaisesRegex(ValueError, "unsupported-test-machine.*x86_64-apple-darwin"):
                starter.build(Path("."), "gw")
            run.assert_called_once_with(["rustc", "-vV"], Path("."))

    def test_mac_archives_keep_host_checks(self):
        for arch, target, other in [("x86_64", "x86_64-apple-darwin", "arm64"),
                                    ("arm64", "aarch64-apple-darwin", "x86_64")]:
            with self.subTest(arch=arch), tempfile.TemporaryDirectory() as work, \
                    patch.object(setup.platform, "system", return_value="Darwin"), \
                    patch.object(setup.platform, "machine", return_value=arch), \
                    patch.dict(starter.os.environ, CARGO_BUILD_TARGET=""):
                with patch.object(starter, "run", return_value=f"host: {target}\n".encode()):
                    self.assertEqual(starter.native_target(Path(work)), target)
                archive = Path(work) / "player.zip"
                meta = dict(version=VERSION, starter="gw-sunskipper", target=target)
                files = {"README.md": b"# Sunskipper", "play": b"fixture", "controls.json": b"{}",
                         "dependencies.json": json.dumps(meta).encode()}
                files[setup.MANIFEST] = json.dumps({k: setup.digest(v) for k, v in files.items()}).encode()
                digest = starter.pack(files, "play", archive)
                active = setup.install(Path(work) / "game", archive, digest)
                self.assertEqual(active["target"], target)
                with patch.object(setup.platform, "machine", return_value=other):
                    with self.assertRaisesRegex(ValueError, "wrong host architecture"):
                        setup.install(Path(work) / "wrong", archive, digest)

    def test_cross_target_override_stops_before_build(self):
        local = setup.HOSTS[setup.platform.system(), setup.platform.machine().lower()]
        with patch.object(starter, "run", return_value=f"host: {local}\n".encode()) as run, \
                patch.dict(starter.os.environ, CARGO_BUILD_TARGET="other"):
            with self.assertRaisesRegex(ValueError, "CARGO_BUILD_TARGET"):
                starter.build(Path("."), "gw")
            run.assert_called_once_with(["rustc", "-vV"], Path("."))


class Update(unittest.TestCase):
    def setUp(self):
        t = tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        self.work = Path(t.name)
        self.root = self.work / "game"
        self.target = setup.HOSTS[setup.platform.system(), setup.platform.machine().lower()]
        self.exe = "play.exe" if "windows" in self.target else "play"
        self.old = self.make("1", extra={"old": b"one"})
        self.new = self.make("2", extra={"new": b"two"})
        self.diff = self.work / "delta.zip"
        setup.delta(self.old, self.new, self.diff)
        self.first = self.install(self.old)
        (self.root / "save").write_text("saved")

    def make(self, name, target=None, extra=None, version=None):
        path = self.work / f"{name}.zip"
        meta = dict(version=version or f"0.1.0-alpha.{name}", target=target or self.target)
        files = {self.exe: b"unchanged", "README.md": b"# The Living Kingdom",
                 "dependencies.json": json.dumps(meta).encode(), **(extra or {})}
        with zipfile.ZipFile(path, "w") as z:
            for key, data in files.items():
                z.writestr(key, data)
            z.writestr(setup.MANIFEST, json.dumps({k: setup.digest(v) for k, v in files.items()}))
        return path

    def install(self, path):
        return setup.install(self.root, path, setup.digest(path.read_bytes()))

    def active(self):
        return self.root / "versions" / setup.state(self.root)["current"]

    def test_release_and_rollback(self):
        current = self.make("alpha", version=VERSION)
        self.assertEqual(self.install(current)["version"], VERSION)
        self.assertEqual(setup.rollback(self.root)["current"], self.first["current"])
        for version in ("0.3", "latest", "0.3.0-", "0.3.0.1"):
            with self.subTest(version=version), self.assertRaisesRegex(ValueError, "unsupported release line"):
                self.install(self.make("invalid", version=version))
        self.assertEqual(setup.state(self.root)["current"], self.first["current"])

    def test_update_restore_and_reapply(self):
        with zipfile.ZipFile(self.diff) as z:
            self.assertEqual(set(z.namelist()), {"new", "dependencies.json", "delta.json", "sha256.json"})
        next_build = self.install(self.diff)
        self.assertEqual(next_build["reused"], 2)
        self.assertFalse((self.active() / "old").exists())
        self.assertTrue((self.active() / "new").exists())
        self.assertEqual(self.install(self.new)["previous"], self.first["current"])
        with self.assertRaises(ValueError):
            self.install(self.diff)
        (self.active() / self.exe).write_bytes(b"broken")
        self.assertEqual(setup.rollback(self.root)["current"], self.first["current"])
        self.assertEqual((self.active() / self.exe).read_bytes(), b"unchanged")
        self.assertEqual((self.root / "save").read_text(), "saved")
        with self.assertRaises(ValueError):
            setup.rollback(self.root)

    def test_separate_save_roots(self):
        game = self.make("3", extra={"README.md": b"# The Shattered Kingdom\r\n"})
        with self.assertRaises(ValueError):
            self.install(game)
        with self.assertRaises(ValueError):
            setup.delta(self.old, game, self.diff)
        root = self.work / "shattered"
        setup.install(root, game, setup.digest(game.read_bytes()))
        self.assertEqual(setup.verify(root, setup.state(root)["current"])[0], "shattered-kingdom")
        self.assertEqual(setup.state(self.root)["current"], self.first["current"])

    def test_interruption_before_selection(self):
        with patch.object(setup.os, "replace", side_effect=OSError("interrupted")):
            with self.assertRaises(OSError):
                self.install(self.diff)
        self.assertEqual(setup.state(self.root)["current"], self.first["current"])
        self.assertEqual(self.install(self.diff)["version"], "0.1.0-alpha.2")

    def test_wrong_digest_target_schema_or_path(self):
        with self.assertRaises(ValueError):
            setup.install(self.root, self.new, "0" * 64)
        for path in [self.make("3", "other"), self.make("x"),
                     self.make("4", extra={"../escape": b"bad"}),
                     self.make("5", extra={"README.MD": b"bad"})]:
            with self.assertRaises(ValueError):
                self.install(path)
        self.assertEqual(setup.state(self.root)["current"], self.first["current"])

    def test_incomplete_patch_and_tampered_base(self):
        incomplete = self.work / "incomplete.zip"
        with zipfile.ZipFile(self.diff) as src, zipfile.ZipFile(incomplete, "w") as z:
            for name in src.namelist():
                if name != "dependencies.json":
                    z.writestr(name, src.read(name))
        with self.assertRaises(ValueError):
            self.install(incomplete)
        (self.active() / self.exe).write_bytes(b"corrupt")
        with self.assertRaises(ValueError):
            self.install(self.diff)
        self.assertEqual(setup.state(self.root)["current"], self.first["current"])


if __name__ == "__main__":
    unittest.main()
