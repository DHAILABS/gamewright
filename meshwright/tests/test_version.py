"""The engine's version: one source, in the package, its metadata and every report."""

import json
import re
import subprocess
import sys
from importlib.metadata import version as dist_version
from pathlib import Path

import meshwright
from meshwright._version import __version__

ROOT = Path(__file__).resolve().parents[1]


def _normal(v: str) -> str:
    """Python's normal form of a dotted numeric version: leading zeros dropped."""
    return ".".join(str(int(p)) for p in v.split("."))


def test_version_is_a_dated_tag_text():
    assert re.fullmatch(r"\d{4}\.\d{2}\.\d{2}\.\d+", __version__)
    assert meshwright.__version__ == __version__


def test_package_metadata_matches():
    assert dist_version("meshwright") == _normal(__version__)
    text = (ROOT / "pyproject.toml").read_text()
    assert f'version = "{_normal(__version__)}"' in text


def test_changes_has_an_entry_for_this_version():
    changes = (ROOT / "docs" / "CHANGES.md").read_text()
    assert f"## v{__version__}" in changes


def test_report_carries_engine(tmp_path):
    script = tmp_path / "cube.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build():\n"
        "    return mw.asset('cube', mw.box(0.2, 0.2, 0.2, color='#888888'))\n"
    )
    out = tmp_path / "out"
    subprocess.run(
        [sys.executable, "-m", "meshwright._worker", "--script", str(script), "--out", str(out), "--render", "none"],
        check=False, capture_output=True, text=True, timeout=120,
    )
    report = json.loads((out / "report.json").read_text())
    assert report["engine"] == __version__
