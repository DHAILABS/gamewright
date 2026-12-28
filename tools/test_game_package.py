import json
from pathlib import Path
import tempfile
import unittest
import zipfile
from game_package import build, manage, selected


class Packages(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.work = Path(temp.name)
        self.dest = self.work / "installed game"
        self.bin = self.work / "game"
        self.bin.write_text("#!/bin/sh\nexit 0\n")
        self.bin.chmod(0o755)

    def pack(self, version, game="demo", name="data/map.txt"):
        spec = self.work / "game.json"
        spec.write_text(json.dumps(dict(format=1, game=game, version=version, files={name: "game"})))
        archive = self.work / (version + ".zip")
        build(spec, self.bin, archive)
        return archive

    def test_rebuild_update_damage_and_rollback(self):
        v1 = self.pack("1")
        first = v1.read_bytes()
        self.bin.touch()
        self.assertEqual(first, self.pack("1").read_bytes())
        one = manage(self.dest, "install", v1)
        self.assertEqual(one, manage(self.dest, "install", v1))
        self.assertEqual(len(list((self.dest / "releases").iterdir())), 1)
        two = manage(self.dest, "install", self.pack("2"))
        self.assertNotEqual(one["build"], two["build"])
        (selected(self.dest) / "data/map.txt").write_text("corrupt")
        with self.assertRaisesRegex(ValueError, "corrupt"):
            manage(self.dest, "verify")
        self.assertEqual(manage(self.dest, "rollback"), one)
        with self.assertRaisesRegex(ValueError, "no previous"):
            manage(self.dest, "rollback")

    def test_bad_archive_and_wrong_project_cannot_replace_current(self):
        good = manage(self.dest, "install", self.pack("1"))
        with self.assertRaisesRegex(ValueError, "different game"):
            manage(self.dest, "install", self.pack("2", "other"))
        v3 = self.pack("3")
        with zipfile.ZipFile(v3) as archive:
            entries = [(n, archive.read(n)) for n in archive.namelist()]
        with zipfile.ZipFile(v3, "w") as archive:
            for name, data in entries:
                archive.writestr(name, b"X"*len(data) if name == "play" else data)
        with self.assertRaisesRegex(ValueError, "corrupt"):
            manage(self.dest, "install", v3)
        self.assertEqual(manage(self.dest, "verify"), good)
        self.assertEqual(len(list((self.dest / "releases").iterdir())), 1)

    def test_reject_ambiguous_paths(self):
        for name in ["../map", "/map", "map//file", "package.json", "play/tool", "save/./file"]:
            with self.subTest(name=name), self.assertRaises(ValueError):
                self.pack("1", name=name)



class WindowsPackages(unittest.TestCase):
    def test_target_and_collisions(self):
        with tempfile.TemporaryDirectory() as root:
            work = Path(root)
            spec = work / "package.json"
            exe = work / "sample.exe"
            out = work / "game.zip"
            exe.write_bytes(b"MZ" + bytes(58) + (64).to_bytes(4,"little") + b"PE\0\0\x64\x86")
            for name in ["notes.txt", "PLAY.EXE", "nul.txt", "data/COM1", "package.JSON"]:
                spec.write_text(json.dumps(dict(format=1, game="demo", version="1", files={name: "sample.exe"})))
                if name != "notes.txt":
                    with self.assertRaises(ValueError):
                        build(spec, exe, out, True)
                    continue
                build(spec, exe, out, True)
                with zipfile.ZipFile(out) as z:
                    self.assertEqual(z.read("play.exe"),exe.read_bytes())
                    self.assertEqual(json.loads(z.read("package.json"))["target"],"windows-x86_64")
                with self.assertRaises(ValueError):
                    manage(work/"linux", "install",out)


if __name__ == "__main__":
    unittest.main()
