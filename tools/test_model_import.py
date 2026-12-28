"""Exercise gw import against four files exported by Blender. No window required."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parent
BLENDER = os.environ.get("GW_BLENDER", "blender")
GW = os.environ.get("GW", str(TOOLS.parent / "target/debug" / ("gw.exe" if os.name == "nt" else "gw")))


def run(*args):
    process = subprocess.run(args, capture_output=True, timeout=180)
    if process.returncode:
        raise RuntimeError((process.stdout + process.stderr).decode(errors="replace"))
    return process.stdout


@unittest.skipUnless(shutil.which(BLENDER), "Set GW_BLENDER to run the Blender interchange checks")
class Interchange(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="Tide Vault ")
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name)

    def test_cross_format(self):
        run(BLENDER, "-b", "--factory-startup", "--disable-autoexec", "--python-exit-code", "1",
            "--python", TOOLS / "tide_relic.py", "--", self.folder)
        for fmt in ("blend", "fbx", "dae", "obj"):
            with self.subTest(fmt=fmt):
                model = self.folder / ("Tide wheel." + fmt)
                dest = self.folder / (fmt + ".glb")
                record = json.loads(run(GW, "import", model, dest))
                self.assertEqual(record["format"], fmt)
                self.assertEqual(record["triangles"], 6792)
                self.assertEqual(record["bytes"], dest.stat().st_size)
                self.assertEqual(record["bounds"], json.loads(run(GW, "inspect", dest))["bounds"])
                for corner, expected in zip(record["bounds"], [(-.69424,-.696,-.18724),(.69424,.696,.22107)]):
                    for actual, reference in zip(corner, expected):
                        self.assertAlmostEqual(actual, reference, delta=.0001)
                if fmt in ("blend", "fbx"):
                    self.assertGreaterEqual(record["materials"], 3)

    def test_textured_obj_is_self_contained_and_existing_files_survive(self):
        source = self.folder / "test.OBJ"
        source.write_text("mtllib sample.mtl\no Pennant\nv 0 0 0\nv 1 0 0\nv 0 1 0\n"
                          "vt 0 0\nvt 1 0\nvt 0 1\nusemtl sign\nf 1/1 2/2 3/3\n")
        (self.folder / "sample.mtl").write_text("newmtl sign\nKd 1 1 1\nmap_Kd sign.png\n")
        image = self.folder / "sign.png"
        shutil.copyfile(TOOLS / "world-viewer/src/renderer/brand.png", image)
        out = self.folder / "Sign.glb"
        row = json.loads(run(GW, "import", source, out))
        self.assertEqual(row["textures"], 1)
        original = out.read_bytes()
        image.unlink()
        self.assertEqual(json.loads(run(GW, "inspect", out))["triangles"], 1)
        with self.assertRaisesRegex(RuntimeError, "choose a new"):
            run(GW, "import", source, out)
        self.assertEqual(original, out.read_bytes())
        broken = self.folder / "broken.glb"
        with self.assertRaisesRegex(RuntimeError, "missing image"):
            run(GW, "import", source, broken)
        self.assertFalse(broken.exists())
        self.assertFalse(list(self.folder.glob(".gw-import-*")))


if __name__ == "__main__":
    unittest.main()
